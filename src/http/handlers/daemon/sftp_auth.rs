//! `POST /api/daemon/sftp/auth` (the PHP panel's `Daemon\SftpAuthController`): skyportd's SFTP
//! server asks whether `email.server_id` may log in with a password, or with a public key the user
//! added to their account.
//!
//! Hardening carried over from the PHP panel:
//! - only the node's daemon secret authenticates; the old callback-token auth is gone (d241d7b);
//! - a node can only ask about servers on itself, and every failure answers the same body after
//!   a password hash check, so a node can't use the panel as a password oracle (e791a6e);
//! - failures are limited per node and peer IP (`request.ip()`), per email, per
//!   node and username, and per user.

use std::sync::OnceLock;

use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use serde_json::json;

use super::{MISSING_SECRET, daemon_secret, message};
use crate::models::{Server, ServerUser, User, UserSshKey};
use crate::services::{node_configuration, ssh_keys};
use crate::support::hashing::verify_password;

const MAX_FAILED_ATTEMPTS: u32 = 5;
const MAX_FAILED_ATTEMPTS_PER_SOURCE: u32 = 20;
const DENIED: &str = "Invalid credentials.";
const TOO_MANY: &str = "Too many authentication attempts. Please try again later.";
const PERMISSION_FILE_SFTP: &str = "file.sftp";

/// skyportd's login check.
#[laravel::input]
#[validate(anyone)]
pub struct SftpLogin {
    #[validate(required, max_length(512))]
    pub username: String,
    /// Required for password logins; key logins send `public_key` instead.
    #[validate(required_unless(kind, "public_key"), max_length(1024))]
    pub password: Option<String>,
    /// `password` (the default) or `public_key`.
    #[validate(one_of("password", "public_key"))]
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// The key the client proved it holds, in OpenSSH form.
    #[validate(max_length(16384))]
    pub public_key: Option<String>,
    #[validate(ip)]
    pub remote_ip: Option<String>,
}

/// Splits `email.server_id` at the last dot; the email is trimmed and lowercased.
pub fn parse_username(username: &str) -> Option<(String, i64)> {
    let (email, server_id) = username.rsplit_once('.')?;
    let email = email.trim().to_lowercase();
    if email.is_empty() || server_id.is_empty() || !server_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    Some((email, server_id.parse().ok()?))
}

/// The ASCII form of a throttle key part. PHP transliterates with `Str::transliterate`; Rust drops
/// what isn't ASCII, so zero-width and other invisible characters can't split a bucket either.
fn ascii(value: &str) -> String {
    value
        .chars()
        .filter(char::is_ascii)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub fn source_key(node_id: i64, source_ip: &str) -> String {
    format!("sftp-auth|node:{node_id}|ip:{source_ip}")
}

pub fn node_username_key(node_id: i64, email: &str, server_id: i64) -> String {
    format!("sftp-auth|node:{node_id}|username:{}.{server_id}", ascii(email))
}

pub fn email_key(email: &str) -> String {
    format!("sftp-auth|email:{}", ascii(&email.trim().to_lowercase()))
}

pub fn user_key(user_id: i64) -> String {
    format!("sftp-auth|user:{user_id}")
}

/// The limit of failed attempts a minute for a key.
pub const fn account_limit() -> Limit {
    Limit::per_minute(MAX_FAILED_ATTEMPTS)
}

pub const fn source_limit() -> Limit {
    Limit::per_minute(MAX_FAILED_ATTEMPTS_PER_SOURCE)
}

fn denied() -> Response {
    message(StatusCode::FORBIDDEN, DENIED)
}

/// The `429` for a key that has used up its attempts, if it has.
async fn throttled(key: &str, limit: Limit) -> laravel::Result<Option<Response>> {
    match rate_limit::check(key, limit).await? {
        Ok(_) => Ok(None),
        Err(error) => {
            let retry_after = error.retry_after().as_secs().max(1);
            let mut response = message(StatusCode::TOO_MANY_REQUESTS, TOO_MANY);
            response.headers_mut().insert(
                "retry-after",
                retry_after.to_string().parse().expect("a number is a header value"),
            );
            Ok(Some(response))
        }
    }
}

/// Spends the time of a password check, so an early failure takes as long as a wrong password.
async fn burn_password_check(password: &str) {
    static TIMING_HASH: OnceLock<String> = OnceLock::new();

    let hash = match TIMING_HASH.get() {
        Some(hash) => hash.clone(),
        None => {
            let Ok(hash) = laravel::hash::make(laravel::str::random(40)).await else {
                return;
            };
            TIMING_HASH.get_or_init(|| hash.as_str().to_owned()).clone()
        }
    };
    laravel::hash::check(password, hash).await;
}

/// The permissions skyportd enforces: everything for owners and admins, otherwise the subuser's
/// granular `file.*` permissions (never legacy umbrella keys).
fn permissions(user: &User, server: &Server, server_user: Option<&ServerUser>) -> Vec<String> {
    if user.is_admin || server.user_id == user.id {
        return vec!["*".to_owned()];
    }

    server_user
        .map(ServerUser::expanded_permissions)
        .unwrap_or_default()
        .into_iter()
        .filter(|permission| permission.starts_with("file."))
        .collect()
}

pub async fn store(request: Request) -> laravel::Result<Response> {
    let Some(secret) = daemon_secret(&request) else {
        return Ok(message(StatusCode::UNAUTHORIZED, MISSING_SECRET));
    };
    let Some(credential) = node_configuration::credential_for_secret(&secret).await? else {
        return Ok(message(StatusCode::UNAUTHORIZED, "Invalid daemon secret."));
    };

    let source_ip = request.ip().to_string();
    let login: SftpLogin = request.validate().await?;
    // A key login has nothing to burn time on; a missing password is a failed login.
    let password = login.password.clone().unwrap_or_default();
    let public_key = match (login.kind.as_deref(), login.public_key.as_deref()) {
        (Some("public_key"), Some(key)) => match ssh_keys::parse(key) {
            Ok(key) => Some(key.fingerprint),
            Err(_) => return Ok(denied()),
        },
        (Some("public_key"), None) => return Ok(denied()),
        _ => None,
    };
    let node_id = credential.node_id;
    let source_key = source_key(node_id, &source_ip);

    if let Some(response) = throttled(&source_key, source_limit()).await? {
        return Ok(response);
    }

    let Some((email, server_id)) = parse_username(&login.username) else {
        rate_limit::hit(&source_key, source_limit()).await?;
        burn_password_check(&password).await;
        return Ok(denied());
    };

    let email_key = email_key(&email);
    let node_username_key = node_username_key(node_id, &email, server_id);
    for key in [&email_key, &node_username_key] {
        if let Some(response) = throttled(key, account_limit()).await? {
            return Ok(response);
        }
    }

    let user = User::first_where(User::email.eq(&email))
        .await?
        .filter(|user| user.email.to_lowercase() == email);
    let user_key = user.as_ref().map(|user| user_key(user.id));
    if let Some(key) = &user_key
        && let Some(response) = throttled(key, account_limit()).await?
    {
        return Ok(response);
    }

    // The source key counts only failures; PHP counts every attempt and takes a success back.
    // Public keys can't be guessed, and SSH clients offer every key they hold in turn, so key
    // attempts only count against the source.
    if public_key.is_none() {
        rate_limit::hit(&email_key, account_limit()).await?;
        rate_limit::hit(&node_username_key, account_limit()).await?;
        if let Some(key) = &user_key {
            rate_limit::hit(key, account_limit()).await?;
        }
    }

    let server = Server::query()
        .filter(Server::id.eq(server_id) & Server::node_id.eq(node_id))
        .first()
        .await?;
    let server_user = match (&server, &user) {
        (Some(server), Some(user)) => {
            ServerUser::query()
                .filter(ServerUser::server_id.eq(server.id) & ServerUser::user_id.eq(user.id))
                .first()
                .await?
        }
        _ => None,
    };

    let (Some(server), Some(user)) = (server, user) else {
        rate_limit::hit(&source_key, source_limit()).await?;
        burn_password_check(&password).await;
        return Ok(denied());
    };
    let has_access = !user.is_suspended()
        && !server.is_transferring()
        && (user.is_admin || !server.is_suspended())
        && (user.is_admin
            || server.user_id == user.id
            || server_user
                .as_ref()
                .is_some_and(|server_user| server_user.has_permission(PERMISSION_FILE_SFTP)));
    if !has_access {
        rate_limit::hit(&source_key, source_limit()).await?;
        burn_password_check(&password).await;
        return Ok(denied());
    }

    let authenticated = match &public_key {
        Some(fingerprint) => {
            UserSshKey::query()
                .filter(UserSshKey::user_id.eq(user.id) & UserSshKey::fingerprint.eq(fingerprint))
                .exists()
                .await?
        }
        None => !password.is_empty() && verify_password(&password, user.password.as_str()).await,
    };
    if !authenticated {
        rate_limit::hit(&source_key, source_limit()).await?;
        return Ok(denied());
    }

    rate_limit::clear(&email_key).await?;
    rate_limit::clear(&node_username_key).await?;
    if let Some(key) = &user_key {
        rate_limit::clear(key).await?;
    }

    Ok(Json(json!({
        "server_id": server.id,
        "user_id": user.id,
        "permissions": permissions(&user, &server, server_user.as_ref()),
    }))
    .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames_split_at_the_last_dot() {
        assert_eq!(
            parse_username(" Player@Example.com .42"),
            Some(("player@example.com".to_owned(), 42))
        );
        assert_eq!(parse_username("a.b@c.d.7"), Some(("a.b@c.d".to_owned(), 7)));
        assert_eq!(parse_username("nodot"), None);
        assert_eq!(parse_username(".7"), None);
        assert_eq!(parse_username("a@b.c."), None);
        assert_eq!(parse_username("a@b.c.-1"), None);
        assert_eq!(parse_username("a@b.c.1x"), None);
        assert_eq!(parse_username("a@b.c.99999999999999999999"), None);
    }

    #[test]
    fn keys_ignore_case_and_invisible_characters() {
        assert_eq!(
            email_key(" P\u{200B}layer@Example.com "),
            "sftp-auth|email:player@example.com"
        );
        assert_eq!(
            node_username_key(3, "player@example.com", 9),
            "sftp-auth|node:3|username:player@example.com.9"
        );
        assert_eq!(source_key(3, "203.0.113.9"), "sftp-auth|node:3|ip:203.0.113.9");
        assert_eq!(user_key(5), "sftp-auth|user:5");
    }
}
