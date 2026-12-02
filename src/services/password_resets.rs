//! Password reset tokens in the PHP panel's `password_reset_tokens` table, as Laravel's
//! `DatabaseTokenRepository` keeps them: one row per email, the token bcrypt-hashed, valid for
//! 60 minutes, and a new link at most every 60 seconds. Links mailed by either panel work in both.

use hmac::{Hmac, Mac};
use laravel::db::{self, col, values};
use laravel::mail;
use sha2::Sha256;

use crate::models::User;
use crate::support::{hashing, random};

const TABLE: &str = "password_reset_tokens";
const EXPIRE_SECONDS: i64 = 60 * 60;
const THROTTLE_SECONDS: i64 = 60;

pub const SENT: &str = "We have emailed your password reset link.";
pub const RESET: &str = "Your password has been reset.";
pub const THROTTLED: &str = "Please wait before retrying.";
pub const INVALID_TOKEN: &str = "This password reset token is invalid.";
pub const INVALID_USER: &str = "We can't find a user with that email address.";

/// Why a reset link wasn't sent or a password wasn't reset, as the broker's status message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    InvalidUser,
    InvalidToken,
    Throttled,
}

impl Failure {
    pub const fn message(self) -> &'static str {
        match self {
            Self::InvalidUser => INVALID_USER,
            Self::InvalidToken => INVALID_TOKEN,
            Self::Throttled => THROTTLED,
        }
    }
}

fn now() -> i64 {
    laravel::now().timestamp().as_second()
}

/// The stored row's creation time, for either a `created_at` timestamp or a datetime string.
async fn created_at(email: &str) -> laravel::Result<Option<(String, i64)>> {
    let row: Option<(String, laravel::time::Timestamp)> = db::default_connection()?
        .table(TABLE)
        .filter(col("email").eq(email))
        .select(["token", "created_at"])
        .first()
        .await?;

    Ok(row.map(|(token, created)| (token, created.as_second())))
}

/// A token like Laravel's: an HMAC of random bytes under the app key.
fn new_token() -> laravel::Result<String> {
    let key = laravel::config().app.key.clone().unwrap_or_default();
    let key = match key.strip_prefix("base64:") {
        Some(encoded) => base64::Engine::decode(&base64::engine::general_purpose::STANDARD, encoded)
            .map_err(|error| laravel::Error::msg(error.to_string()))?,
        None => key.into_bytes(),
    };
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).map_err(|error| laravel::Error::msg(error.to_string()))?;
    mac.update(random::alphanumeric(40).as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}

/// Creates a token for the user, replacing any earlier one, unless one was made in the last minute.
pub async fn create_token(user: &User) -> laravel::Result<Result<String, Failure>> {
    if let Some((_, created)) = created_at(&user.email).await?
        && created + THROTTLE_SECONDS > now()
    {
        return Ok(Err(Failure::Throttled));
    }

    delete_tokens(&user.email).await?;
    let token = new_token()?;
    let hashed = laravel::hash::make(&token).await?;
    db::default_connection()?
        .table(TABLE)
        .insert(values! { email: &user.email, token: hashed.as_str(), created_at: laravel::now().timestamp() })
        .await?;

    Ok(Ok(token))
}

/// Whether the token is the user's current, unexpired token.
pub async fn token_is_valid(user: &User, token: &str) -> laravel::Result<bool> {
    let Some((hashed, created)) = created_at(&user.email).await? else {
        return Ok(false);
    };

    Ok(created + EXPIRE_SECONDS > now() && hashing::verify_password(token, &hashed).await)
}

pub async fn delete_tokens(email: &str) -> laravel::Result<()> {
    db::default_connection()?
        .table(TABLE)
        .filter(col("email").eq(email))
        .delete()
        .await?;
    Ok(())
}

/// The link mailed to the user.
pub fn reset_url(token: &str, email: &str) -> String {
    let encode =
        |value: &str| percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC).to_string();
    format!(
        "{}/reset-password/{}?email={}",
        laravel::config().app.url,
        encode(token),
        encode(email)
    )
}

/// Fortify's "forgot password": mails a reset link to the account with this email.
pub async fn send_reset_link(email: &str) -> laravel::Result<Result<(), Failure>> {
    let Some(user) = User::first_where(User::email.eq(email)).await? else {
        return Ok(Err(Failure::InvalidUser));
    };
    let token = match create_token(&user).await? {
        Ok(token) => token,
        Err(failure) => return Ok(Err(failure)),
    };

    let url = reset_url(&token, &user.email);
    mail::to(&user)
        .send(laravel::auth::ResetPasswordEmail { url, token })
        .await?;

    Ok(Ok(()))
}

/// Checks the email and token, and returns the user whose password may be reset; the caller
/// stores the password and calls [`complete_reset`].
pub async fn user_for_reset(email: &str, token: &str) -> laravel::Result<Result<User, Failure>> {
    let Some(user) = User::first_where(User::email.eq(email)).await? else {
        return Ok(Err(Failure::InvalidUser));
    };
    if !token_is_valid(&user, token).await? {
        return Ok(Err(Failure::InvalidToken));
    }

    Ok(Ok(user))
}

/// What the PHP panel's `ResetUserPassword` does after saving the password: the token is used up,
/// passkeys are removed, and every session, remember cookie and cached API key is revoked.
pub async fn complete_reset(user: &User) -> laravel::Result<()> {
    delete_tokens(&user.email).await?;
    let id = user.id;
    db::query!("delete from passkeys where user_id = {id}")
        .statement()
        .await?;
    crate::services::user_sessions::revoke_all(user.id, None).await?;

    Ok(())
}
