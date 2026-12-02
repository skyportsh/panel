//! Deleting accounts, as the PHP panel's `UserDeletionService`: each owned server is removed from
//! its node (and its databases dropped), allocations are freed, API key caches flushed, password
//! reset tokens revoked, then the users deleted.

use std::collections::BTreeSet;

use laravel::db::{self, col};

use crate::daemon;
use crate::models::{Allocation, ApiKey, Server, User};
use crate::services::{api_keys, database_provisioner};

/// How often the deletion retries when a server is assigned to a user while it runs.
const MAX_ATTEMPTS: usize = 3;

/// What a deletion did, as `UserDeletionService::deleteByIds` reports it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeletionResult {
    pub deleted_users: usize,
    pub deleted_servers: usize,
    /// Servers (or their databases) that couldn't be removed from their node or host.
    pub remote_failures: usize,
}

/// What the locked transaction committed.
struct Committed {
    deleted_users: usize,
    deleted_servers: usize,
    unnotified_servers: usize,
    api_keys: Vec<ApiKey>,
}

/// Deletes one user. See [`delete_by_ids`].
pub async fn delete(user: &User) -> laravel::Result<DeletionResult> {
    delete_by_ids(&[user.id]).await
}

/// Deletes the users with these IDs (unknown IDs are skipped). Their servers are removed from
/// their nodes first; a node that can't be reached counts as a remote failure but doesn't stop the
/// deletion. A server assigned to one of the users meanwhile is caught by retrying, and after the
/// last attempt is deleted anyway and counted as a failure.
pub async fn delete_by_ids(ids: &[i64]) -> laravel::Result<DeletionResult> {
    let ids: Vec<i64> = ids.iter().copied().collect::<BTreeSet<_>>().into_iter().collect();
    if ids.is_empty() {
        return Ok(DeletionResult::default());
    }

    let mut notified: BTreeSet<i64> = BTreeSet::new();
    let mut remote_failures = 0;

    for attempt in 1..=MAX_ATTEMPTS {
        let servers = Server::query()
            .filter(Server::user_id.is_in(&ids))
            .order_by(Server::id.asc())
            .get()
            .await?;
        for server in servers {
            if !notified.insert(server.id) {
                continue;
            }
            if !daemon::admin::delete_server(&server).await {
                remote_failures += 1;
                tracing::warn!(
                    server_id = server.id,
                    user_id = server.user_id,
                    node_id = server.node_id,
                    "Failed to notify skyportd to remove server during user deletion."
                );
            }
            remote_failures += database_provisioner::drop_all_for_servers(&[server.id]).await?;
        }

        let final_attempt = attempt == MAX_ATTEMPTS;
        let committed = commit(&ids, &notified, final_attempt).await?;
        let Some(committed) = committed else {
            continue;
        };

        for key in &committed.api_keys {
            api_keys::flush_cache_for_key(key).await?;
        }
        if committed.unnotified_servers > 0 {
            tracing::warn!(
                servers = committed.unnotified_servers,
                "Server was assigned during user deletion after retry limit and could not be removed from skyportd."
            );
        }

        return Ok(DeletionResult {
            deleted_users: committed.deleted_users,
            deleted_servers: committed.deleted_servers,
            remote_failures: remote_failures + committed.unnotified_servers,
        });
    }

    Ok(DeletionResult {
        remote_failures,
        ..DeletionResult::default()
    })
}

/// Locks the users and their servers, and deletes them unless a server the daemon wasn't told
/// about appeared (then `None`, to retry), except on the final attempt.
async fn commit(ids: &[i64], notified: &BTreeSet<i64>, final_attempt: bool) -> laravel::Result<Option<Committed>> {
    db::transaction(async |_tx| {
        let connection = db::default_connection()?;
        let locked_users: Vec<(i64, String)> = connection
            .table("users")
            .filter(col("id").is_in(ids))
            .order_by(col("id").asc())
            .select(["id", "email"])
            .lock_for_update()
            .get()
            .await?;
        if locked_users.is_empty() {
            return Ok(Some(Committed {
                deleted_users: 0,
                deleted_servers: 0,
                unnotified_servers: 0,
                api_keys: Vec::new(),
            }));
        }
        let user_ids: Vec<i64> = locked_users.iter().map(|(id, _)| *id).collect();

        let server_ids: Vec<i64> = connection
            .table("servers")
            .filter(col("user_id").is_in(&user_ids))
            .order_by(col("id").asc())
            .select(["id"])
            .lock_for_update()
            .get::<(i64,)>()
            .await?
            .into_iter()
            .map(|(id,)| id)
            .collect();
        let unnotified_servers = server_ids.iter().filter(|id| !notified.contains(id)).count();
        if unnotified_servers > 0 && !final_attempt {
            return Ok(None);
        }

        if !server_ids.is_empty() {
            Allocation::query()
                .filter(Allocation::server_id.is_in(&server_ids))
                .update()
                .server_id(None::<i64>)
                .await?;
            Server::query().filter(Server::id.is_in(&server_ids)).delete().await?;
        }

        let owned: Vec<ApiKey> = ApiKey::query().filter(ApiKey::user_id.is_in(&user_ids)).get().await?;
        let roots: Vec<i64> = owned.iter().map(|key| key.id).collect();
        let mut keys = api_keys::descendant_keys(&roots).await?;
        keys.splice(0..0, owned);

        let emails: BTreeSet<String> = locked_users
            .iter()
            .map(|(_, email)| email.trim().to_lowercase())
            .filter(|email| !email.is_empty())
            .collect();
        let emails: Vec<String> = emails.into_iter().collect();
        if !emails.is_empty() {
            db::query!("delete from password_reset_tokens where lower(email) in ({...emails})")
                .statement()
                .await?;
        }

        let deleted = User::query().filter(User::id.is_in(&user_ids)).delete().await?;

        Ok(Some(Committed {
            deleted_users: usize::try_from(deleted).unwrap_or(usize::MAX),
            deleted_servers: server_ids.len(),
            unnotified_servers,
            api_keys: keys,
        }))
    })
    .await
}
