//! The admin side of servers (PHP's `ServerManagementService` and the admin half of
//! `ServerAllocationService`): creating, editing and deleting servers, and the allocations they
//! hold. Every change is pushed to skyportd afterwards; `synced` says whether it took.

use laravel::db::{self, col};
use laravel::model::{Relation, create, update};
use serde_json::{Map, Value};

use crate::daemon;
use crate::models::{Allocation, Interconnect, Node, Server, ServerTransfer, ServerUser};
use crate::services::{database_provisioner, node_capacity, server_configuration, server_events, server_power};

pub struct Suspension {
    pub changed: bool,
    pub synced: bool,
    pub stop_failed: bool,
}

/// Save each transition once. A retry still pushes the configuration and requests a stop
/// because a previous attempt may have committed while skyportd was unreachable.
pub async fn set_suspended(id: i64, actor: i64, suspend: bool) -> laravel::Result<Suspension> {
    let (server, changed) = db::transaction(async |_tx| {
        let mut server = lock_server(id).await?;
        let changed = server.is_suspended() != suspend;
        if changed {
            update!(server {
                suspended_at: suspend.then(|| laravel::now().timestamp())
            })
            .await?;
            let kind = if suspend {
                server_events::KIND_SUSPENDED
            } else {
                server_events::KIND_UNSUSPENDED
            };
            server_events::record(id, kind, None, Some(actor)).await?;
        }
        Ok((server, changed))
    })
    .await?;

    let synced = daemon::server::push(&server, None).await?;
    let stop_failed = suspend
        && match server_power::dispatch(&server, "kill").await {
            Ok(Ok(_)) => false,
            Ok(Err(_)) => true,
            Err(error) => {
                tracing::warn!(server_id = id, %error, "could not stop a suspended server");
                true
            }
        };
    Ok(Suspension {
        changed,
        synced,
        stop_failed,
    })
}

/// The fields an admin sets on a server.
#[derive(Debug, Clone)]
pub struct ServerFields {
    pub name: String,
    pub user_id: i64,
    pub node_id: i64,
    pub cargo_id: i64,
    pub allocation_id: i64,
    pub memory_mib: i64,
    pub cpu_limit: i64,
    pub disk_mib: i64,
    /// `None` when not submitted, which keeps the stored limit on update.
    pub backup_limit: Option<i64>,
    pub allocation_limit: Option<i64>,
    pub database_limit: Option<i64>,
    /// `None` when not submitted, which keeps the stored setting on update.
    pub skip_install_script: Option<bool>,
    /// `--cpuset-cpus` form; `Some("")` clears it, `None` keeps the stored value on update.
    pub cpu_pinning: Option<String>,
    /// Block IO weight (10-1000); `None` keeps the stored weight on update.
    pub io_weight: Option<i64>,
}

/// Whether `value` is a CPU list Docker's `--cpuset-cpus` takes, such as `0-3,6`.
pub fn is_valid_cpuset(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty()
        && value.len() <= 255
        && value.split(',').all(|part| {
            let mut bounds = part.splitn(2, '-');
            let low = bounds.next().and_then(|cpu| cpu.parse::<u16>().ok());
            match (low, bounds.next()) {
                (Some(_), None) => true,
                (Some(low), Some(high)) => high.parse::<u16>().is_ok_and(|high| high >= low),
                _ => false,
            }
        })
}

fn cpu_pinning_value(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// Locks the allocation and checks that it can be the server's primary on `node_id`
/// (`ensureAllocationIsAvailable`); `422` with the reason otherwise.
async fn ensure_allocation_is_available(
    allocation_id: i64,
    node_id: i64,
    server_id: Option<i64>,
) -> laravel::Result<Allocation> {
    db::default_connection()?
        .table("allocations")
        .filter(col("id").eq(allocation_id))
        .select(["id"])
        .lock_for_update()
        .get::<(i64,)>()
        .await?;
    let allocation = Allocation::find_or_fail(allocation_id).await?;

    let held_as_primary = Server::query()
        .filter(Server::allocation_id.eq(allocation.id))
        .filter(server_id.map(|id| Server::id.ne(id)))
        .exists()
        .await?;
    let reason = if allocation.node_id != node_id {
        Some("The selected allocation does not belong to the selected node.")
    } else if held_as_primary || allocation.server_id.is_some_and(|holder| Some(holder) != server_id) {
        Some("The selected allocation is already assigned to another server.")
    } else if reserved_by_transfer(allocation.id, server_id).await? {
        Some("The selected allocation is reserved for an in-progress server transfer.")
    } else {
        None
    };
    if let Some(reason) = reason {
        laravel::abort!(422, reason);
    }

    Ok(allocation)
}

/// Whether an active transfer of another server has reserved the allocation as its target.
pub async fn reserved_by_transfer(allocation_id: i64, except_server_id: Option<i64>) -> laravel::Result<bool> {
    ServerTransfer::query()
        .filter(ServerTransfer::target_allocation_id.eq(allocation_id))
        .filter(ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES))
        .filter(except_server_id.map(|id| ServerTransfer::server_id.ne(id)))
        .exists()
        .await
}

/// Creates the server on its primary allocation (`installing`) and pushes it to the node, which
/// must be online. Returns the server and whether skyportd saved it.
pub async fn create(
    fields: ServerFields,
    docker_image: Option<String>,
    variables: Map<String, Value>,
) -> laravel::Result<(Server, bool)> {
    let server = db::transaction(async |_tx| {
        let allocation = ensure_allocation_is_available(fields.allocation_id, fields.node_id, None).await?;
        let node = Node::find_or_fail(fields.node_id).await?;
        if !server_configuration::node_online(&node) {
            laravel::abort!(
                422,
                "The selected node is not online. Servers can only be created on nodes that are currently connected."
            );
        }
        node_capacity::ensure_fits(&node, None, fields.memory_mib, fields.disk_mib).await?;

        let server = create!(Server {
            name: fields.name.clone(),
            user_id: fields.user_id,
            node_id: fields.node_id,
            cargo_id: fields.cargo_id,
            allocation_id: Some(fields.allocation_id),
            memory_mib: fields.memory_mib,
            cpu_limit: fields.cpu_limit,
            disk_mib: fields.disk_mib,
            backup_limit: fields.backup_limit.unwrap_or(0),
            allocation_limit: fields.allocation_limit,
            database_limit: fields.database_limit.unwrap_or(0),
            docker_image: docker_image.clone(),
            variables: Some(Value::Object(variables.clone())),
            skip_install_script: fields.skip_install_script.unwrap_or(false),
            cpu_pinning: cpu_pinning_value(fields.cpu_pinning.as_deref()),
            io_weight: fields.io_weight.unwrap_or(500),
            status: "installing",
        })
        .await?;
        let mut allocation = allocation;
        update!(allocation {
            server_id: Some(server.id)
        })
        .await?;

        Ok(server)
    })
    .await?;

    let synced = daemon::admin::push_server(&server, None).await?;

    Ok((server, synced))
}

/// What [`update`] did.
#[derive(Debug, Clone)]
pub struct Updated {
    pub server: Server,
    pub synced: bool,
    pub revoked_subusers: u64,
}

/// Updates the server under a row lock. A new owner detaches the old owner's interconnects
/// (deleting ones left without servers) and removes the subusers; a new primary allocation
/// releases the old one. The new state is pushed to the node the server ran on.
pub async fn update(server: &Server, fields: ServerFields) -> laravel::Result<Updated> {
    let target = server.clone();

    let revoked_subusers = db::transaction(async |_tx| {
        db::default_connection()?
            .table("servers")
            .filter(col("id").eq(server.id))
            .select(["id"])
            .lock_for_update()
            .get::<(i64,)>()
            .await?;
        let mut locked = Server::find_or_fail(server.id).await?;
        let previous_user_id = locked.user_id;
        let previous_allocation_id = locked.allocation_id;

        let mut allocation =
            ensure_allocation_is_available(fields.allocation_id, fields.node_id, Some(locked.id)).await?;
        if fields.memory_mib > locked.memory_mib || fields.disk_mib > locked.disk_mib {
            let node = Node::find_or_fail(locked.node_id).await?;
            let used = node_capacity::allocated(&node, Some(locked.id)).await?;
            let mut limits = node_capacity::Limits::of(&node);
            // A server already on a node in maintenance may still be resized.
            limits.maintenance_mode = false;
            if let Some(reason) = node_capacity::refusal(&limits, used, fields.memory_mib, fields.disk_mib) {
                return Err(laravel::abort_with(422, &reason));
            }
        }

        update!(locked {
            name: fields.name.clone(),
            user_id: fields.user_id,
            node_id: fields.node_id,
            cargo_id: fields.cargo_id,
            allocation_id: Some(fields.allocation_id),
            memory_mib: fields.memory_mib,
            cpu_limit: fields.cpu_limit,
            disk_mib: fields.disk_mib,
            allocation_limit: fields.allocation_limit,
        })
        .await?;
        if let Some(limit) = fields.backup_limit {
            update!(locked { backup_limit: limit }).await?;
        }
        if let Some(limit) = fields.database_limit {
            update!(locked { database_limit: limit }).await?;
        }
        if let Some(pinning) = &fields.cpu_pinning {
            update!(locked {
                cpu_pinning: cpu_pinning_value(Some(pinning))
            })
            .await?;
        }
        if let Some(weight) = fields.io_weight {
            update!(locked { io_weight: weight }).await?;
        }
        if let Some(skip) = fields.skip_install_script {
            update!(locked {
                skip_install_script: skip
            })
            .await?;
        }

        let mut revoked = 0;
        if previous_user_id != fields.user_id {
            let connection = db::default_connection()?;
            let attached: Vec<i64> = connection
                .table("interconnect_server")
                .filter(col("server_id").eq(locked.id))
                .select(["interconnect_id"])
                .get::<(i64,)>()
                .await?
                .into_iter()
                .map(|(id,)| id)
                .collect();
            connection
                .table("interconnect_server")
                .filter(col("server_id").eq(locked.id))
                .delete()
                .await?;
            if !attached.is_empty() {
                let still_used: Vec<i64> = connection
                    .table("interconnect_server")
                    .filter(col("interconnect_id").is_in(&attached))
                    .select(["interconnect_id"])
                    .get::<(i64,)>()
                    .await?
                    .into_iter()
                    .map(|(id,)| id)
                    .collect();
                let empty: Vec<i64> = attached.into_iter().filter(|id| !still_used.contains(id)).collect();
                Interconnect::query()
                    .filter(Interconnect::id.is_in(&empty))
                    .delete()
                    .await?;
            }

            revoked = ServerUser::query()
                .filter(ServerUser::server_id.eq(locked.id))
                .count()
                .await?;
            ServerUser::query()
                .filter(ServerUser::server_id.eq(locked.id))
                .delete()
                .await?;
        }

        if let Some(previous) = previous_allocation_id
            && previous != fields.allocation_id
        {
            Allocation::query()
                .filter(Allocation::id.eq(previous))
                .filter(Allocation::server_id.eq(locked.id))
                .update()
                .server_id(None::<i64>)
                .await?;
        }
        if allocation.server_id != Some(locked.id) {
            update!(allocation {
                server_id: Some(locked.id)
            })
            .await?;
        }

        Ok(revoked)
    })
    .await?;

    let server = Server::find_or_fail(server.id).await?;
    let synced = daemon::admin::push_server(&target, Some(&server)).await?;

    Ok(Updated {
        server,
        synced,
        revoked_subusers,
    })
}

/// Saves the startup overrides and, when submitted, merges `variables` into the stored values
/// (keeping only those that differ from the cargo's defaults). Returns whether skyportd saved it.
pub async fn update_startup(
    server: &Server,
    startup_command_override: Option<String>,
    docker_image_override: Option<String>,
    variables: Option<Map<String, Value>>,
) -> laravel::Result<bool> {
    let target = server.clone();
    let mut updated = server.clone();
    update!(updated {
        startup_command_override: startup_command_override.filter(|value| !value.is_empty()),
        docker_image_override: docker_image_override.filter(|value| !value.is_empty()),
    })
    .await?;

    if let Some(submitted) = variables {
        let cargo = crate::models::Cargo::find_or_fail(server.cargo_id).await?;
        let mut merged = match &server.variables {
            Some(Value::Object(values)) => values.clone(),
            _ => Map::new(),
        };
        merged.extend(submitted);
        let overrides = crate::services::server_variables::overrides(&cargo, &merged);
        update!(updated {
            variables: Some(Value::Object(overrides))
        })
        .await?;
    }

    let updated = Server::find_or_fail(server.id).await?;
    daemon::admin::push_server(&target, Some(&updated)).await
}

/// What deleting servers left undone.
#[derive(Debug, Clone, Copy, Default)]
pub struct Deleted {
    pub remote_failures: usize,
    pub database_cleanup_failures: usize,
}

/// Removes the server from its node (and any active transfer target node), drops its databases on
/// their hosts, releases its allocations and deletes it, whether or not the remote steps worked.
pub async fn delete(server: &Server) -> laravel::Result<Deleted> {
    let active_transfers = ServerTransfer::query()
        .filter(ServerTransfer::server_id.eq(server.id))
        .filter(ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES))
        .get()
        .await?;
    for transfer in &active_transfers {
        let _ = crate::services::server_transfer::cancel(transfer).await;
        if transfer.target_node_id != server.node_id
            && let Some(target_node) = Node::find(transfer.target_node_id).await?
        {
            let _ = daemon::admin::delete_server_from_node(&target_node, server.id).await;
        }
    }

    let deleted_remotely = daemon::admin::delete_server(server).await;
    let database_cleanup_failures = database_provisioner::drop_all_for_servers(&[server.id]).await?;

    let id = server.id;
    db::transaction(async |_tx| {
        Allocation::query()
            .filter(Allocation::server_id.eq(id))
            .update()
            .server_id(None::<i64>)
            .await?;
        Server::query().filter(Server::id.eq(id)).delete().await?;
        Ok(())
    })
    .await?;

    Ok(Deleted {
        remote_failures: usize::from(!deleted_remotely),
        database_cleanup_failures,
    })
}

/// Deletes each server in turn, as [`delete`].
pub async fn bulk_delete(ids: &[i64]) -> laravel::Result<Deleted> {
    let servers = Server::query()
        .filter(Server::id.is_in(ids))
        .order_by(Server::id.asc())
        .get()
        .await?;

    let mut totals = Deleted::default();
    for server in &servers {
        let deleted = delete(server).await?;
        totals.remote_failures += deleted.remote_failures;
        totals.database_cleanup_failures += deleted.database_cleanup_failures;
    }

    Ok(totals)
}

// ---------------------------------------------------------------- allocations

async fn lock_server(id: i64) -> laravel::Result<Server> {
    db::default_connection()?
        .table("servers")
        .filter(col("id").eq(id))
        .select(["id"])
        .lock_for_update()
        .get::<(i64,)>()
        .await?;

    Server::find_or_fail(id).await
}

async fn lock_allocation(id: i64) -> laravel::Result<Option<Allocation>> {
    db::default_connection()?
        .table("allocations")
        .filter(col("id").eq(id))
        .select(["id"])
        .lock_for_update()
        .get::<(i64,)>()
        .await?;

    Allocation::find(id).await
}

async fn held_as_primary_by_another(allocation_id: i64, server_id: i64) -> laravel::Result<bool> {
    Server::query()
        .filter(Server::allocation_id.eq(allocation_id))
        .filter(Server::id.ne(server_id))
        .exists()
        .await
}

/// Pushes the server as stored, unless it has lost its primary allocation.
async fn sync(server_id: i64) -> laravel::Result<bool> {
    match Server::find(server_id).await? {
        Some(server) if server.allocation_id.is_some() => daemon::admin::push_server(&server, None).await,
        _ => Ok(false),
    }
}

/// Gives the server an extra allocation: `allocation_id`, or else the node's free allocation
/// with the lowest port. Returns whether skyportd saved it.
pub async fn assign_allocation(server: &Server, allocation_id: Option<i64>) -> laravel::Result<bool> {
    Ok(assign(server, allocation_id).await?.1)
}

/// [`assign_allocation`], also returning the allocation it gave the server (PHP's
/// `ServerAllocationService::assign`).
pub async fn assign(server: &Server, allocation_id: Option<i64>) -> laravel::Result<(Allocation, bool)> {
    let assigned = db::transaction(async |_tx| {
        let locked = lock_server(server.id).await?;

        if let Some(allocation_id) = allocation_id {
            let Some(mut candidate) = lock_allocation(allocation_id).await? else {
                laravel::abort!(422, "The selected allocation could not be found.");
            };
            if candidate.node_id != locked.node_id {
                laravel::abort!(422, "The selected allocation does not belong to the server node.");
            }
            if candidate.server_id == Some(locked.id) || locked.allocation_id == Some(candidate.id) {
                laravel::abort!(422, "This allocation is already assigned to this server.");
            }
            let primary_elsewhere = Server::query()
                .filter(Server::allocation_id.eq(candidate.id))
                .exists()
                .await?;
            if candidate.server_id.is_some() || primary_elsewhere {
                laravel::abort!(422, "This allocation is already assigned to another server.");
            }
            if reserved_by_transfer(candidate.id, None).await? {
                laravel::abort!(422, "This allocation is reserved for an in-progress server transfer.");
            }
            update!(candidate {
                server_id: Some(locked.id)
            })
            .await?;

            return Ok(Some(candidate));
        }

        let free = Allocation::query()
            .filter(Allocation::node_id.eq(locked.node_id))
            .filter(Allocation::server_id.is_null())
            .filter(!Allocation::server.exists())
            .order_by(Allocation::port.asc())
            .order_by(Allocation::id.asc())
            .get()
            .await?;
        for mut allocation in free {
            if reserved_by_transfer(allocation.id, None).await? {
                continue;
            }
            update!(allocation {
                server_id: Some(locked.id)
            })
            .await?;
            return Ok(Some(allocation));
        }

        Ok(None)
    })
    .await?;

    let Some(assigned) = assigned else {
        return Err(crate::http::handlers::invalid(
            "allocation",
            "No available allocations on this node. Add more allocations to the node first.",
        ));
    };

    Ok((assigned, sync(server.id).await?))
}

/// The outcome of [`set_primary_allocation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimaryChange {
    Unchanged,
    Changed { synced: bool },
}

/// Makes one of the server's allocations its primary; the old primary stays assigned to it.
pub async fn set_primary_allocation(server: &Server, allocation_id: i64) -> laravel::Result<PrimaryChange> {
    let target = server.clone();

    let unchanged = db::transaction(async |_tx| {
        let mut locked = lock_server(server.id).await?;
        let mut allocation = match lock_allocation(allocation_id).await? {
            Some(allocation)
                if allocation.node_id == locked.node_id
                    && (allocation.server_id == Some(locked.id) || locked.allocation_id == Some(allocation.id)) =>
            {
                allocation
            }
            _ => laravel::abort!(422, "This allocation does not belong to this server."),
        };
        if held_as_primary_by_another(allocation_id, locked.id).await? {
            laravel::abort!(422, "This allocation is assigned to another server.");
        }

        if locked.allocation_id == Some(allocation_id) {
            if allocation.server_id != Some(locked.id) {
                update!(allocation {
                    server_id: Some(locked.id)
                })
                .await?;
            }
            return Ok(true);
        }

        if let Some(old_primary) = locked.allocation_id
            && !held_as_primary_by_another(old_primary, locked.id).await?
        {
            Allocation::query()
                .filter(Allocation::id.eq(old_primary))
                .filter(Allocation::server_id.is_null() | Allocation::server_id.eq(locked.id))
                .update()
                .server_id(Some(locked.id))
                .await?;
        }

        update!(locked {
            allocation_id: Some(allocation_id)
        })
        .await?;
        if allocation.server_id != Some(locked.id) {
            update!(allocation {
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

    let server = Server::find_or_fail(server.id).await?;
    let synced = daemon::admin::push_server(&target, Some(&server)).await?;

    Ok(PrimaryChange::Changed { synced })
}

/// Takes an extra allocation away from the server; never its primary.
pub async fn release_allocation(server: &Server, allocation_id: i64) -> laravel::Result<bool> {
    db::transaction(async |_tx| {
        let locked = lock_server(server.id).await?;
        let Some(mut allocation) = lock_allocation(allocation_id).await? else {
            laravel::abort!(404);
        };
        if allocation.server_id != Some(locked.id) {
            laravel::abort!(422, "This allocation does not belong to this server.");
        }
        if locked.allocation_id == Some(allocation.id) {
            laravel::abort!(422, "The primary allocation cannot be deleted.");
        }
        if held_as_primary_by_another(allocation.id, locked.id).await? {
            laravel::abort!(422, "This allocation is assigned to another server.");
        }
        update!(allocation { server_id: None }).await?;

        Ok(())
    })
    .await?;

    sync(server.id).await
}

#[cfg(test)]
mod cpuset_tests {
    #[test]
    fn cpu_lists_are_validated() {
        for valid in ["0", "0-3", "0,2,4-7", " 1 "] {
            assert!(super::is_valid_cpuset(valid), "{valid}");
        }
        for invalid in ["", "a", "1-", "-1", "3-1", "0,,1", "0;rm", "1-2-3", "99999"] {
            assert!(!super::is_valid_cpuset(invalid), "{invalid}");
        }
    }
}
