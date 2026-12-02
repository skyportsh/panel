//! Extra allocations a server's users claim and release, and its primary allocation (the client
//! half of PHP's `ServerAllocationService`; the admin `assign` stays with area A).

use laravel::db;
use rand::seq::SliceRandom;

use crate::daemon;
use crate::http::handlers::invalid;
use crate::models::{Allocation, Server, ServerTransfer};
use crate::services::app_settings;

pub const NOT_THIS_SERVERS: &str = "This allocation does not belong to this server.";
pub const ASSIGNED_ELSEWHERE: &str = "This allocation is assigned to another server.";

/// How a primary allocation change went.
pub enum PrimaryChange {
    Unchanged,
    Updated { synced: bool },
}

async fn locked_server(id: i64) -> laravel::Result<Server> {
    Server::query()
        .filter(Server::id.eq(id))
        .lock_for_update()
        .first()
        .await?
        .ok_or_else(|| laravel::abort(404))
}

/// Whether another server than `server_id` uses `allocation_id` as its primary.
async fn primary_of_another(allocation_id: i64, server_id: i64) -> laravel::Result<bool> {
    Server::query()
        .filter(Server::allocation_id.eq(allocation_id) & Server::id.ne(server_id))
        .exists()
        .await
}

/// Legacy servers may predate `allocations.server_id`: record that the server holds its primary
/// allocation, unless another server claims it.
async fn backfill_primary_ownership(server: &Server) -> laravel::Result<()> {
    let Some(primary) = server.allocation_id else {
        return Ok(());
    };
    if primary_of_another(primary, server.id).await? {
        return Ok(());
    }
    Allocation::query()
        .filter(Allocation::id.eq(primary) & Allocation::server_id.is_null())
        .update()
        .server_id(Some(server.id))
        .await?;

    Ok(())
}

/// A random free allocation on the server's node, now held by the server: not held, not anyone's
/// primary, and not the target of an active transfer.
async fn claim_next_available(server: &Server) -> laravel::Result<Option<Allocation>> {
    let candidates = Allocation::query()
        .filter(Allocation::node_id.eq(server.node_id) & Allocation::server_id.is_null())
        .lock_for_update()
        .get()
        .await?;
    let ids: Vec<i64> = candidates.iter().map(|allocation| allocation.id).collect();
    if ids.is_empty() {
        return Ok(None);
    }
    let primaries: Vec<Option<i64>> = Server::query()
        .filter(Server::allocation_id.is_in(ids.clone()))
        .get()
        .await?
        .into_iter()
        .map(|server| server.allocation_id)
        .collect();
    let reserved: Vec<i64> = ServerTransfer::query()
        .filter(
            ServerTransfer::target_allocation_id.is_in(ids)
                & ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES),
        )
        .get()
        .await?
        .into_iter()
        .map(|transfer| transfer.target_allocation_id)
        .collect();
    let free: Vec<Allocation> = candidates
        .into_iter()
        .filter(|allocation| !primaries.contains(&Some(allocation.id)) && !reserved.contains(&allocation.id))
        .collect();

    let Some(mut chosen) = free.choose(&mut rand::thread_rng()).cloned() else {
        return Ok(None);
    };
    laravel::model::update!(chosen {
        server_id: Some(server.id)
    })
    .await?;

    Ok(Some(chosen))
}

/// Pushes the server's fresh configuration; `false` when it has no primary allocation left.
async fn sync(server: &Server) -> laravel::Result<bool> {
    let Some(fresh) = Server::find(server.id).await? else {
        return Ok(false);
    };
    if fresh.allocation_id.is_none() {
        return Ok(false);
    }

    daemon::server::push(&fresh, None).await
}

/// Claims an extra allocation for the server, within the server's (or the global) limit.
pub async fn claim(server: &Server) -> laravel::Result<Allocation> {
    let settings = app_settings::current().await?;
    if !settings.allocations_enabled() {
        return Err(laravel::abort_with(403, "Extra allocations are not enabled."));
    }

    let claimed = db::transaction(async |_tx| {
        let locked = locked_server(server.id).await?;
        backfill_primary_ownership(&locked).await?;

        let mut extras = Allocation::server_id.eq(locked.id);
        if let Some(primary) = locked.allocation_id {
            extras &= Allocation::id.ne(primary);
        }
        let extra_count = i64::try_from(Allocation::query().filter(extras).count().await?).unwrap_or(i64::MAX);
        let limit = locked.allocation_limit.unwrap_or_else(|| settings.allocations_limit());
        if extra_count >= limit {
            return Err(laravel::abort_with(
                422,
                "You have reached the maximum number of extra allocations.",
            ));
        }

        claim_next_available(&locked).await
    })
    .await?;

    let Some(allocation) = claimed else {
        return Err(invalid(
            "allocation",
            "No available allocations on this node. Ask an administrator to add more.",
        ));
    };
    sync(server).await?;

    Ok(allocation)
}

/// Makes `allocation_id`, which the server must hold, its primary allocation.
pub async fn set_primary(server: &Server, allocation_id: i64) -> laravel::Result<PrimaryChange> {
    let unchanged = db::transaction(async |_tx| {
        let locked = locked_server(server.id).await?;
        let held = match locked.allocation_id {
            Some(primary) => Allocation::server_id.eq(locked.id) | Allocation::id.eq(primary),
            None => Allocation::server_id.eq(locked.id),
        };
        let Some(mut allocation) = Allocation::query()
            .filter(Allocation::id.eq(allocation_id) & Allocation::node_id.eq(locked.node_id) & held)
            .lock_for_update()
            .first()
            .await?
        else {
            return Err(laravel::abort_with(422, NOT_THIS_SERVERS));
        };
        if primary_of_another(allocation_id, locked.id).await? {
            return Err(laravel::abort_with(422, ASSIGNED_ELSEWHERE));
        }

        if locked.allocation_id == Some(allocation_id) {
            if allocation.server_id != Some(locked.id) {
                laravel::model::update!(allocation {
                    server_id: Some(locked.id)
                })
                .await?;
            }
            return Ok(true);
        }

        if let Some(old) = locked.allocation_id
            && !primary_of_another(old, locked.id).await?
        {
            Allocation::query()
                .filter(
                    Allocation::id.eq(old) & (Allocation::server_id.is_null() | Allocation::server_id.eq(locked.id)),
                )
                .update()
                .server_id(Some(locked.id))
                .await?;
        }
        let mut locked = locked;
        laravel::model::update!(locked {
            allocation_id: Some(allocation_id)
        })
        .await?;
        if allocation.server_id != Some(locked.id) {
            laravel::model::update!(allocation {
                server_id: Some(locked.id)
            })
            .await?;
        }

        Ok(false)
    })
    .await?;

    if unchanged {
        return Ok(PrimaryChange::Unchanged);
    }
    let fresh = Server::find_or_fail(server.id).await?;

    Ok(PrimaryChange::Updated {
        synced: daemon::server::push(&fresh, None).await?,
    })
}

/// Gives an extra allocation (never the primary) back to the node.
pub async fn release(server: &Server, allocation_id: i64) -> laravel::Result<bool> {
    db::transaction(async |_tx| {
        let locked = locked_server(server.id).await?;
        let mut allocation = Allocation::query()
            .filter(Allocation::id.eq(allocation_id))
            .lock_for_update()
            .first()
            .await?
            .ok_or_else(|| laravel::abort(404))?;
        if allocation.server_id != Some(locked.id) {
            return Err(laravel::abort_with(422, NOT_THIS_SERVERS));
        }
        if locked.allocation_id == Some(allocation.id) {
            return Err(laravel::abort_with(422, "The primary allocation cannot be deleted."));
        }
        if primary_of_another(allocation.id, locked.id).await? {
            return Err(laravel::abort_with(422, ASSIGNED_ELSEWHERE));
        }
        laravel::model::update!(allocation { server_id: None::<i64> }).await?;

        Ok(())
    })
    .await?;

    sync(server).await
}
