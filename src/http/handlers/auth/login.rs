use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::session::Session;
use laravel::validation::ValidRequest;

use crate::http::handlers::invalid;
use crate::http::middleware::SUSPENDED_MESSAGE;
use crate::models::User;
use crate::support::hashing::verify_password;

pub const FAILED: &str = "These credentials do not match our records.";

#[laravel::auth::page(login)]
pub async fn create(session: Session) -> Response {
    inertia::render(
        "auth/login",
        props! {
            canResetPassword => true,
            canRegister => true,
            // Passkeys aren't ported yet (docs/rust-port.md); PHP sends true.
            canUsePasskeys => false,
            status => session.get::<String>("status"),
        },
    )
    .into_response()
}

#[laravel::input]
#[validate(anyone)]
pub struct Login {
    #[validate(required)]
    #[transform(lowercase)]
    email: String,
    #[validate(required)]
    password: Password,
    #[serde(default)]
    remember: bool,
}

/// The `login` rate limiter: five attempts a minute for each email and IP address.
pub fn throttle_key(email: &str, ip: &str) -> String {
    format!("login:{}|{ip}", email.to_lowercase())
}

/// Fortify's login pipeline: throttle, check the password (bcrypt or the PHP panel's argon2),
/// refuse suspended accounts, and hand two-factor users to the challenge.
pub async fn store(auth: Auth<User>, session: Session, login: ValidRequest<Login>) -> laravel::Result<Response> {
    let key = throttle_key(&login.email, &login.request().ip().to_string());
    rate_limit::attempt(&key, Limit::per_minute(5)).await??;

    let user = User::first_where(User::email.eq(&login.email)).await?;
    let Some(user) = user else {
        return Err(invalid("email", FAILED));
    };
    if !verify_password(login.password.as_str(), user.password.as_str()).await {
        return Err(invalid("email", FAILED));
    }
    if user.is_suspended() {
        return Err(invalid("email", SUSPENDED_MESSAGE));
    }

    if user.has_enabled_two_factor() {
        session.put("login.id", user.id);
        session.put("login.remember", login.remember);
        return Ok(redirect!(super::two_factor::challenge).into_response());
    }

    auth.login(&user).remember(login.remember).await?;

    Ok(Redirect::intended(crate::http::handlers::home::index, ()).into_response())
}

pub async fn destroy(auth: Auth<User>) -> laravel::Result<Redirect> {
    auth.logout().await?;

    Ok(Redirect::to("/"))
}
