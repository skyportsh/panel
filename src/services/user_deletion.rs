//! Deleting accounts, as the PHP panel's `UserDeletionService` does: servers are unassigned and
//! removed, API key caches flushed, password reset tokens revoked, then the user deleted.

use laravel::db;

use crate::models::{ApiKey, Server, User};
use crate::services::api_keys;

/// Refuses to delete a user who still owns servers: removing them needs the daemon client
/// (`ServerRemoteUpdateService`, `ServerDatabaseCleanupService`), which areas A and B port. Until
/// then a server owner's account must be deleted from the PHP panel.
pub async fn ensure_deletable(user: &User) -> laravel::Result<()> {
    let owned = Server::query().filter(Server::user_id.eq(user.id)).count().await?;
    if owned > 0 {
        laravel::abort!(
            409,
            "Accounts that own servers can't be deleted yet; remove the servers first."
        );
    }
    Ok(())
}

/// Deletes a user who owns no servers, with everything that must not outlive the account.
pub async fn delete(user: &User) -> laravel::Result<()> {
    ensure_deletable(user).await?;

    let owned: Vec<ApiKey> = ApiKey::query().filter(ApiKey::user_id.eq(user.id)).get().await?;
    let roots: Vec<i64> = owned.iter().map(|key| key.id).collect();
    let descendants = api_keys::descendant_keys(&roots).await?;

    let (id, email) = (user.id, user.email.trim().to_lowercase());
    db::transaction(async |tx| {
        db::query!(tx, "delete from password_reset_tokens where lower(email) = {email}")
            .statement()
            .await?;
        db::query!(tx, "delete from users where id = {id}").statement().await?;
        Ok(())
    })
    .await?;

    for key in owned.iter().chain(&descendants) {
        api_keys::flush_cache_for_key(key).await?;
    }

    Ok(())
}
