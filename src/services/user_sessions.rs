//! Revoking a user's sessions when a credential or the account's identity changes. Mirrors the PHP
//! panel's `UserSessionService`.

use laravel::config::session::Driver;
use laravel::db::{self, col};

use crate::models::User;
use crate::services::api_keys;
use crate::support::random;

/// Revokes every stored session, "remember me" cookie, cached API key verification, and pending
/// password reset token for the user, optionally keeping the session `except_session_id`. Returns
/// the sessions deleted.
///
/// Call it whenever a password, email or other identity detail changes so a stolen session,
/// recaller cookie, cached key, or unconsumed reset token can't outlive the change. With a
/// non-database session driver the framework's password fingerprint still signs other devices out
/// after a password change.
pub async fn revoke_all(user_id: i64, except_session_id: Option<&str>) -> laravel::Result<u64> {
    let deleted = delete_sessions(user_id, except_session_id).await?;
    rotate_remember_token(user_id).await?;
    api_keys::flush_cache_for_user(user_id).await?;
    if let Some(user) = User::find(user_id).await? {
        purge_password_reset_tokens(&user.email).await?;
    }

    Ok(deleted)
}

/// Revokes everything [`revoke_all`] does and also purges any pending password reset tokens for
/// `previous_email` when an account's email address has just changed.
pub async fn revoke_all_for_email_change(
    user_id: i64,
    except_session_id: Option<&str>,
    previous_email: &str,
) -> laravel::Result<u64> {
    let deleted = revoke_all(user_id, except_session_id).await?;
    purge_password_reset_tokens(previous_email).await?;

    Ok(deleted)
}

/// Deletes any pending password reset tokens for `email` (case-insensitively).
pub async fn purge_password_reset_tokens(email: &str) -> laravel::Result<()> {
    let email = email.trim().to_lowercase();
    if email.is_empty() {
        return Ok(());
    }

    db::query!("delete from password_reset_tokens where lower(email) = {email}")
        .statement()
        .await?;

    Ok(())
}

/// Deletes the user's database sessions, except the given one.
pub async fn delete_sessions(user_id: i64, except_session_id: Option<&str>) -> laravel::Result<u64> {
    let config = &laravel::config().session;
    if config.driver != Driver::Database {
        return Ok(0);
    }

    let connection = match &config.connection {
        Some(name) => db::connection(name)?,
        None => db::default_connection()?,
    };
    let mut filter = col("user_id").eq(user_id);
    if let Some(except) = except_session_id {
        filter &= col("id").ne(except);
    }

    connection.table(config.table.as_str()).filter(filter).delete().await
}

/// Replaces `users.remember_token`, which invalidates every outstanding "remember me" cookie.
pub async fn rotate_remember_token(user_id: i64) -> laravel::Result<()> {
    let token = random::alphanumeric(60);
    db::query!("update users set remember_token = {token} where id = {user_id}")
        .update()
        .await?;

    Ok(())
}
