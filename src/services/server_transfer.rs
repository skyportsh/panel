//! Moving a server between nodes (the PHP panel's `ServerTransferService` and its
//! `CleanupTransferSource` job), protocol version 3:
//!
//! 1. `initiate` records the transfer and asks the source daemon to `archive` the server.
//! 2. The source daemon reports progress to `POST /api/daemon/servers/{server}/runtime`
//!    ([`handle_progress`]). Once it reports `transferring` with the archive checksum, the panel
//!    asks the target daemon to `prepare` and the source daemon to `push` the archive to it.
//! 3. The `completed` callback moves the server to the target node and allocation, pushes its
//!    configuration to the target daemon, and queues the deletion from the source node.
//!
//! Every decision is taken under row locks, so replayed or racing callbacks can't move a
//! cancelled or finished transfer, and stale progress never moves a transfer backwards.
//!
//! Each transaction's body is an `async fn` of its own, boxed inside the transaction and the
//! transaction boxed in turn, and the steps of the orchestration are boxed too: inlined, these
//! futures made a runtime callback need more than a 2 MiB thread stack in unoptimized builds
//! (`orchestration_failures_fit_a_default_thread_stack` in `tests/daemon_api_test.rs`).

use laravel::db;
use laravel::model::{create, update};
use laravel::queue::{Attempt, Queueable, job};
use laravel::time::ToSpan;
use serde_json::json;

use crate::daemon::{self, DaemonClient, DaemonError, api as daemon_api};
use crate::models::{Allocation, Node, NodeCredential, Server, ServerTransfer};
use crate::services::server_configuration::{self, MISSING_PRIMARY_ALLOCATION, node_online};
use crate::services::{panel_version, server_management};

/// `source_cleanup_outcome` once the server's copy was deleted from the node it left.
pub const CLEANUP_REMOVED: &str = "removed";
/// `source_cleanup_outcome` when the server runs on the source node again, so nothing was deleted.
pub const CLEANUP_KEPT: &str = "kept";

const CANCELLED_BY_ADMIN: &str = "Transfer was cancelled by an administrator.";

/// Progress reported by a daemon (the runtime callback's `transfer_*` fields).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    pub status: Option<String>,
    pub progress: Option<i64>,
    pub archive_size: Option<i64>,
    pub archive_sha256: Option<String>,
    pub error: Option<String>,
    pub bytes_done: Option<i64>,
    pub bytes_total: Option<i64>,
    pub bytes_per_second: Option<i64>,
}

/// The position of an active status in the pipeline, or `None` for a final one.
pub fn phase_rank(status: Option<&str>) -> Option<usize> {
    let status = status?;
    ServerTransfer::ACTIVE_STATUSES
        .iter()
        .position(|active| *active == status)
}

/// Whether another server holds the allocation, as its primary allocation or assigned to it.
pub async fn allocation_assigned_to_another_server(
    allocation: &Allocation,
    except_server_id: Option<i64>,
) -> laravel::Result<bool> {
    let mut primary_elsewhere = Server::query().filter(Server::allocation_id.eq(allocation.id));
    if let Some(except) = except_server_id {
        primary_elsewhere = primary_elsewhere.filter(Server::id.ne(except));
    }
    if primary_elsewhere.exists().await? {
        return Ok(true);
    }

    Ok(allocation
        .server_id
        .is_some_and(|server_id| Some(server_id) != except_server_id))
}

/// Why the allocation can't be a transfer target on `node_id`, if it can't
/// (PHP's `Allocation::unavailabilityReason`).
pub async fn allocation_unavailability(
    allocation: &Allocation,
    node_id: i64,
    except_server_id: Option<i64>,
) -> laravel::Result<Option<&'static str>> {
    if allocation.node_id != node_id {
        return Ok(Some("The selected allocation does not belong to the selected node."));
    }
    if allocation_assigned_to_another_server(allocation, except_server_id).await? {
        return Ok(Some("The selected allocation is already assigned to another server."));
    }
    if server_management::reserved_by_transfer(allocation.id, except_server_id).await? {
        return Ok(Some(
            "The selected allocation is reserved for an in-progress server transfer.",
        ));
    }

    Ok(None)
}

async fn has_callback_token(node: &Node) -> laravel::Result<bool> {
    Ok(NodeCredential::first_where(NodeCredential::node_id.eq(node.id))
        .await?
        .and_then(|credential| credential.daemon_callback_token)
        .is_some_and(|token| !token.is_empty()))
}

/// Starts moving `server` to an allocation on another node. Refusals are `422` errors with the
/// PHP panel's messages.
pub async fn initiate(
    server: &Server,
    target_node_id: i64,
    target_allocation_id: i64,
) -> laravel::Result<ServerTransfer> {
    let server_id = server.id;
    async fn create_transfer(
        server_id: i64,
        target_node_id: i64,
        target_allocation_id: i64,
    ) -> laravel::Result<ServerTransfer> {
        let mut locked_server = Server::query()
            .filter(Server::id.eq(server_id))
            .lock_for_update()
            .first_or_fail()
            .await?;

        if locked_server.status == "installing" {
            laravel::abort!(422, "Cannot transfer a server while it is installing.");
        }
        if locked_server.status == "transferring" {
            laravel::abort!(422, "This server is already being transferred.");
        }
        let active = ServerTransfer::query()
            .filter(
                ServerTransfer::server_id.eq(server_id) & ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES),
            )
            .exists()
            .await?;
        if active {
            laravel::abort!(422, "This server already has an active transfer.");
        }
        if target_node_id == locked_server.node_id {
            laravel::abort!(422, "The target node must be different from the current node.");
        }

        let target_node = Node::find_or_fail(target_node_id).await?;
        if !node_online(&target_node) {
            laravel::abort!(422, "The target node is not online.");
        }
        crate::services::node_capacity::ensure_fits(
            &target_node,
            None,
            locked_server.memory_mib,
            locked_server.disk_mib,
        )
        .await?;
        if target_node.daemon_uuid.as_deref().is_none_or(str::is_empty) || !has_callback_token(&target_node).await? {
            laravel::abort!(422, "The target node is not configured for daemon communication.");
        }

        let previous_copy_pending = ServerTransfer::query()
            .filter(
                ServerTransfer::server_id.eq(server_id)
                    & ServerTransfer::source_node_id.eq(target_node_id)
                    & ServerTransfer::status.eq("completed")
                    & ServerTransfer::source_cleaned_at.is_null(),
            )
            .exists()
            .await?;
        if previous_copy_pending {
            laravel::abort!(
                422,
                "The previous copy of this server is still being removed from the target node. Try again once that cleanup has finished."
            );
        }

        let target_allocation = Allocation::query()
            .filter(Allocation::id.eq(target_allocation_id))
            .lock_for_update()
            .first_or_fail()
            .await?;
        if let Some(reason) = allocation_unavailability(&target_allocation, target_node_id, None).await? {
            laravel::abort!(422, "{reason}");
        }

        let transfer = create!(ServerTransfer {
            server_id: locked_server.id,
            source_node_id: locked_server.node_id,
            target_node_id: target_node_id,
            target_allocation_id: target_allocation_id,
            status: "archiving",
            progress: 0_i64,
        })
        .await?;
        update!(locked_server { status: "transferring" }).await?;

        Ok(transfer)
    }

    let transfer = Box::pin(db::transaction(async |_| {
        Box::pin(create_transfer(server_id, target_node_id, target_allocation_id)).await
    }))
    .await?;

    if !is_still_active(transfer.id).await? {
        return fresh_or(transfer).await;
    }

    if Box::pin(notify_source_daemon(server_id, &transfer)).await? && !is_still_active(transfer.id).await? {
        notify_cancel(&transfer, NodeRole::Source).await?;
    }

    fresh_or(transfer).await
}

/// Cancels an active transfer; `false` when it already ended.
pub async fn cancel(transfer: &ServerTransfer) -> laravel::Result<bool> {
    let transfer_id = transfer.id;
    async fn cancel_locked(transfer_id: i64) -> laravel::Result<bool> {
        let Some(mut locked) = lock_transfer(transfer_id).await? else {
            return Ok(false);
        };
        if !locked.is_active() {
            return Ok(false);
        }
        let server = lock_server(locked.server_id).await?;
        update!(locked {
            status: "cancelled",
            error: CANCELLED_BY_ADMIN,
        })
        .await?;
        restore_transferring_server_offline(server).await?;

        Ok(true)
    }

    let cancelled = Box::pin(db::transaction(async |_| Box::pin(cancel_locked(transfer_id)).await)).await?;

    if cancelled {
        let transfer = fresh_or(transfer.clone()).await?;
        cancel_nodes(&transfer, &[NodeRole::Source, NodeRole::Target]).await?;
    }

    Ok(cancelled)
}

/// Applies a progress callback from the source daemon.
pub async fn handle_progress(transfer: &ServerTransfer, progress: &Progress) -> laravel::Result<()> {
    if progress.status.as_deref() == Some("completed") {
        return Box::pin(finalize(transfer, progress)).await;
    }

    let transfer_id = transfer.id;
    async fn record_progress(transfer_id: i64, progress: &Progress) -> laravel::Result<Option<bool>> {
        let Some(mut locked) = lock_transfer(transfer_id).await? else {
            return Ok(None);
        };
        if !locked.is_active() || is_stale(&locked, progress) {
            return Ok(None);
        }

        let should_orchestrate =
            progress.status.as_deref() == Some("transferring") && locked.target_prepared_at.is_none();
        apply_progress(&mut locked, progress).await?;

        if progress.status.as_deref() == Some("failed") {
            let server = lock_server(locked.server_id).await?;
            restore_transferring_server_offline(server).await?;
        }

        Ok(Some(should_orchestrate))
    }

    let orchestrate = Box::pin(db::transaction(async |_| {
        Box::pin(record_progress(transfer_id, progress)).await
    }))
    .await?;

    if orchestrate == Some(true) {
        Box::pin(initiate_transfer_to_target(transfer_id)).await?;
    }

    Ok(())
}

/// Deletes a transferred server from the node it left. `true` once nothing is left to do,
/// `false` to retry later. A transfer back to the source node can't start meanwhile (see
/// [`initiate`]).
pub async fn cleanup_source(transfer_id: i64) -> laravel::Result<bool> {
    #[derive(PartialEq)]
    enum Decision {
        Done,
        Wait,
        Purge,
    }

    async fn decide(transfer_id: i64) -> laravel::Result<Decision> {
        let Some(mut locked) = lock_transfer(transfer_id).await? else {
            return Ok(Decision::Done);
        };
        if locked.status != "completed" || locked.source_cleaned_at.is_some() {
            return Ok(Decision::Done);
        }

        let server = lock_server(locked.server_id).await?;
        if server.is_some_and(|server| server.node_id == locked.source_node_id) {
            update!(locked {
                source_cleaned_at: laravel::now().timestamp(),
                source_cleanup_outcome: CLEANUP_KEPT,
                source_cleanup_error: None::<String>,
            })
            .await?;
            return Ok(Decision::Done);
        }

        let returning = ServerTransfer::query()
            .filter(
                ServerTransfer::server_id.eq(locked.server_id)
                    & ServerTransfer::id.gt(locked.id)
                    & ServerTransfer::target_node_id.eq(locked.source_node_id)
                    & ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES),
            )
            .exists()
            .await?;

        Ok(if returning { Decision::Wait } else { Decision::Purge })
    }

    let decision = Box::pin(db::transaction(async |_| Box::pin(decide(transfer_id)).await)).await?;

    if decision != Decision::Purge {
        return Ok(decision == Decision::Done);
    }

    let Some(mut transfer) = ServerTransfer::find(transfer_id).await? else {
        return Ok(true);
    };
    let source_node = Node::find_or_fail(transfer.source_node_id).await?;

    match purge_from_source_node(&source_node, transfer.server_id).await? {
        None => {
            update!(transfer {
                source_cleaned_at: laravel::now().timestamp(),
                source_cleanup_outcome: CLEANUP_REMOVED,
                source_cleanup_error: None::<String>,
            })
            .await?;
            Ok(true)
        }
        Some(error) => {
            update!(transfer {
                source_cleanup_attempts += 1,
                source_cleanup_error: error,
            })
            .await?;
            Ok(false)
        }
    }
}

/// Queues the source cleanup again for completed transfers away from `node` that still wait for
/// it, once the node reports back (at most every five minutes per transfer, for 30 days).
pub async fn retry_pending_cleanups(node: &Node) -> laravel::Result<()> {
    let now = laravel::now();
    let ids = ServerTransfer::query()
        .filter(
            ServerTransfer::source_node_id.eq(node.id)
                & ServerTransfer::status.eq("completed")
                & ServerTransfer::source_cleaned_at.is_null()
                & ServerTransfer::updated_at.le((now.clone() - 5.minutes()).timestamp())
                & ServerTransfer::created_at.ge((now - 30.days()).timestamp()),
        )
        .order_by(ServerTransfer::id)
        .pluck(ServerTransfer::id)
        .await?;

    for transfer_id in ids {
        CleanupTransferSource { transfer_id }.dispatch().await?;
    }

    Ok(())
}

/// Deletes a transferred server and its files from the node it left, retrying with backoff while
/// that node is unreachable. Heartbeats queue it again once the node is back.
#[derive(Queueable)]
pub struct CleanupTransferSource {
    pub transfer_id: i64,
}

/// The waits between cleanup attempts.
const CLEANUP_BACKOFF_SECONDS: [i64; 7] = [15, 30, 60, 120, 300, 600, 1200];
const CLEANUP_TRIES: u32 = 8;

#[job(tries = 8)]
impl CleanupTransferSource {
    async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        if cleanup_source(self.transfer_id).await? {
            return Ok(());
        }

        let number = attempt.number().max(1);
        if number < CLEANUP_TRIES {
            let index = (number as usize).min(CLEANUP_BACKOFF_SECONDS.len()) - 1;
            attempt.release(CLEANUP_BACKOFF_SECONDS[index].seconds());
        }

        Ok(())
    }
}

// ------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeRole {
    Source,
    Target,
}

async fn lock_transfer(id: i64) -> laravel::Result<Option<ServerTransfer>> {
    ServerTransfer::query()
        .filter(ServerTransfer::id.eq(id))
        .lock_for_update()
        .first()
        .await
}

async fn lock_server(id: i64) -> laravel::Result<Option<Server>> {
    Server::query()
        .filter(Server::id.eq(id))
        .lock_for_update()
        .first()
        .await
}

async fn fresh_or(transfer: ServerTransfer) -> laravel::Result<ServerTransfer> {
    Ok(transfer.fresh().await?.unwrap_or(transfer))
}

async fn is_still_active(transfer_id: i64) -> laravel::Result<bool> {
    Ok(ServerTransfer::find(transfer_id)
        .await?
        .is_some_and(|transfer| transfer.is_active()))
}

async fn restore_transferring_server_offline(server: Option<Server>) -> laravel::Result<()> {
    if let Some(mut server) = server.filter(Server::is_transferring) {
        update!(server { status: "offline" }).await?;
    }
    Ok(())
}

async fn fail_locked(locked: &mut ServerTransfer, server: Option<Server>, error: &str) -> laravel::Result<()> {
    update!(locked {
        status: "failed",
        error: error,
    })
    .await?;
    restore_transferring_server_offline(server).await
}

async fn fail_active(transfer_id: i64, error: &str) -> laravel::Result<()> {
    async fn fail_locked_transfer(transfer_id: i64, error: &str) -> laravel::Result<()> {
        let Some(mut locked) = lock_transfer(transfer_id).await? else {
            return Ok(());
        };
        if !locked.is_active() {
            return Ok(());
        }
        let server = lock_server(locked.server_id).await?;
        fail_locked(&mut locked, server, error).await
    }

    Box::pin(db::transaction(async |_| {
        Box::pin(fail_locked_transfer(transfer_id, error)).await
    }))
    .await
}

/// A late callback that would move the transfer back to an earlier phase or a lower percentage.
fn is_stale(transfer: &ServerTransfer, progress: &Progress) -> bool {
    let (Some(incoming), Some(current)) = (
        phase_rank(progress.status.as_deref()),
        phase_rank(Some(&transfer.status)),
    ) else {
        return false;
    };
    if incoming != current {
        return incoming < current;
    }

    progress
        .progress
        .is_some_and(|percent| percent < transfer.progress.unwrap_or(0))
}

async fn apply_progress(transfer: &mut ServerTransfer, progress: &Progress) -> laravel::Result<()> {
    let mut changes = transfer.update();
    let mut changed = false;
    if let Some(status) = &progress.status {
        changes = changes.status(status.as_str());
        changed = true;
    }
    if let Some(percent) = progress.progress
        && progress.status.as_deref() != Some("failed")
    {
        changes = changes.progress(percent.clamp(0, 100));
        changed = true;
    }
    if let Some(done) = progress.bytes_done {
        changes = changes.bytes_done(done.max(0));
        changed = true;
    }
    if let Some(total) = progress.bytes_total {
        changes = changes.bytes_total(total.max(0));
        changed = true;
    }
    if let Some(rate) = progress.bytes_per_second {
        changes = changes.bytes_per_second(rate.max(0));
        changed = true;
    }
    if let Some(size) = progress.archive_size {
        changes = changes.archive_size_bytes(size);
        changed = true;
    }
    if let Some(sha256) = &progress.archive_sha256 {
        changes = changes.archive_sha256(sha256.to_lowercase());
        changed = true;
    }
    if let Some(error) = &progress.error {
        changes = changes.error(error.as_str());
        changed = true;
    }
    if changed {
        changes.await?;
    }
    Ok(())
}

async fn finalize(transfer: &ServerTransfer, progress: &Progress) -> laravel::Result<()> {
    enum Outcome {
        Ignored,
        Moved(Box<Server>),
        FailedAfterPrepare,
        Failed,
    }

    let transfer_id = transfer.id;
    async fn complete_locked(transfer_id: i64, progress: &Progress) -> laravel::Result<Outcome> {
        let Some(mut locked) = lock_transfer(transfer_id).await? else {
            return Ok(Outcome::Ignored);
        };
        if !locked.is_active() {
            return Ok(Outcome::Ignored);
        }

        let server = lock_server(locked.server_id).await?;
        let target_allocation = Allocation::query()
            .filter(Allocation::id.eq(locked.target_allocation_id))
            .lock_for_update()
            .first()
            .await?;
        let prepared = locked.target_prepared_at.is_some();
        let failed = if prepared {
            Outcome::FailedAfterPrepare
        } else {
            Outcome::Failed
        };

        let (Some(mut server), Some(mut target_allocation)) = (server, target_allocation) else {
            let server = lock_server(locked.server_id).await?;
            fail_locked(&mut locked, server, "Target allocation no longer exists.").await?;
            return Ok(failed);
        };
        let reason = if target_allocation.node_id != locked.target_node_id {
            Some("Target allocation does not belong to the target node.")
        } else if server.node_id != locked.source_node_id {
            Some("Server is no longer on the source node.")
        } else if allocation_assigned_to_another_server(&target_allocation, Some(server.id)).await? {
            Some("Target allocation is already assigned to another server.")
        } else {
            None
        };
        if let Some(reason) = reason {
            fail_locked(&mut locked, Some(server), reason).await?;
            return Ok(failed);
        }

        apply_progress(&mut locked, progress).await?;
        let bytes_total = locked.bytes_total;
        let mut finished = locked
            .update()
            .status("completed")
            .progress(100_i64)
            .bytes_per_second(None::<i64>)
            .error(None::<String>);
        if let Some(total) = bytes_total {
            finished = finished.bytes_done(total);
        }
        finished.await?;

        update!(server {
            node_id: locked.target_node_id,
            allocation_id: locked.target_allocation_id,
            status: "offline",
        })
        .await?;
        update!(target_allocation { server_id: server.id }).await?;
        Allocation::query()
            .filter(Allocation::server_id.eq(server.id) & Allocation::id.ne(locked.target_allocation_id))
            .update()
            .server_id(None::<i64>)
            .await?;

        Ok(Outcome::Moved(Box::new(server)))
    }

    let outcome = Box::pin(db::transaction(async |_| {
        Box::pin(complete_locked(transfer_id, progress)).await
    }))
    .await?;

    match outcome {
        Outcome::Ignored | Outcome::Failed => Ok(()),
        Outcome::FailedAfterPrepare => notify_cancel(transfer, NodeRole::Target).await,
        Outcome::Moved(server) => {
            push_to_target_daemon(&server).await?;
            CleanupTransferSource { transfer_id }.dispatch().await?;
            Ok(())
        }
    }
}

/// What [`initiate_transfer_to_target`] locked in and the daemons it talks to.
struct Plan {
    transfer: ServerTransfer,
    server: Server,
    source: DaemonClient,
    target: DaemonClient,
    target_node: Node,
    target_allocation: Allocation,
}

async fn initiate_transfer_to_target(transfer_id: i64) -> laravel::Result<()> {
    async fn prepare_plan(transfer_id: i64) -> laravel::Result<Result<Plan, bool>> {
        let Some(mut locked) = lock_transfer(transfer_id).await? else {
            return Ok(Err(false));
        };
        if !locked.is_active() || locked.target_prepared_at.is_some() {
            return Ok(Err(false));
        }

        let server = lock_server(locked.server_id).await?;
        let target_node = Node::find(locked.target_node_id).await?;
        let source_node = Node::find(locked.source_node_id).await?;
        let target_allocation = Allocation::query()
            .filter(Allocation::id.eq(locked.target_allocation_id))
            .lock_for_update()
            .first()
            .await?;

        let Some(server) = server.filter(|server| server.node_id == locked.source_node_id) else {
            let server = lock_server(locked.server_id).await?;
            fail_locked(&mut locked, server, "Server is no longer on the source node.").await?;
            return Ok(Err(true));
        };
        if server.status != "transferring" {
            fail_locked(&mut locked, Some(server), "Server is no longer in transferring state.").await?;
            return Ok(Err(true));
        }
        let source = match &source_node {
            Some(node) => DaemonClient::for_node(node).await.ok(),
            None => None,
        };
        let Some(source) = source else {
            fail_locked(
                &mut locked,
                Some(server),
                "Source node is not configured for daemon communication.",
            )
            .await?;
            return Ok(Err(true));
        };
        let Some(target_node) = target_node.filter(node_online) else {
            fail_locked(&mut locked, Some(server), "The target node is not online.").await?;
            return Ok(Err(true));
        };
        let Ok(target) = DaemonClient::for_node(&target_node).await else {
            fail_locked(
                &mut locked,
                Some(server),
                "Target node is not configured for daemon communication.",
            )
            .await?;
            return Ok(Err(true));
        };
        let Some(target_allocation) = target_allocation else {
            fail_locked(
                &mut locked,
                Some(server),
                "Target allocation is no longer valid for the target node.",
            )
            .await?;
            return Ok(Err(true));
        };
        if let Some(reason) = allocation_unavailability(&target_allocation, target_node.id, Some(server.id)).await? {
            fail_locked(&mut locked, Some(server), reason).await?;
            return Ok(Err(true));
        }
        let checksum_valid = locked.archive_sha256.as_deref().is_some_and(|sha256| {
            sha256.len() == 64 && sha256.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        });
        if !checksum_valid {
            fail_locked(
                &mut locked,
                Some(server),
                "Transfer archive checksum is missing or invalid.",
            )
            .await?;
            return Ok(Err(true));
        }

        update!(locked {
            target_prepared_at: laravel::now().timestamp(),
        })
        .await?;

        Ok(Ok(Plan {
            transfer: locked,
            server,
            source,
            target,
            target_node,
            target_allocation,
        }))
    }

    let plan = Box::pin(db::transaction(async |_| Box::pin(prepare_plan(transfer_id)).await)).await?;

    let plan = match plan {
        Ok(plan) => plan,
        Err(cleanup_source) => {
            if cleanup_source && let Some(transfer) = ServerTransfer::find(transfer_id).await? {
                Box::pin(notify_cancel(&transfer, NodeRole::Source)).await?;
            }
            return Ok(());
        }
    };

    Box::pin(prepare_target_and_push(transfer_id, plan)).await
}

/// The daemon calls of [`initiate_transfer_to_target`], once the transfer is marked prepared.
async fn prepare_target_and_push(transfer_id: i64, plan: Plan) -> laravel::Result<()> {
    let mut target_server = plan.server.clone();
    target_server.node_id = plan.target_node.id;
    target_server.allocation_id = Some(plan.target_allocation.id);
    target_server.status = "offline".to_owned();
    let Some(server_payload) = Box::pin(server_configuration::payload(&target_server)).await? else {
        return Box::pin(abort_orchestration(&plan.transfer, MISSING_PRIMARY_ALLOCATION)).await;
    };
    let transfer_token = hex::encode(rand::random::<[u8; 32]>());

    if !is_still_active(transfer_id).await? {
        return Ok(());
    }

    let prepared = daemon_api::transfer_action(
        &plan.target,
        plan.server.id,
        json!({
            "action": "prepare",
            "transfer_id": plan.transfer.id,
            "transfer_token": transfer_token,
            "token_ttl_seconds": 3600,
            "expected_size": plan.transfer.archive_size_bytes.unwrap_or(0),
            "archive_sha256": plan.transfer.archive_sha256,
            "server": server_payload,
        }),
        15,
    )
    .await;
    if let Err(error) = prepared {
        let message = rejection_message(
            &error,
            "Target daemon rejected transfer preparation.",
            "Could not reach the target daemon to prepare the transfer.",
        );
        return Box::pin(abort_orchestration(&plan.transfer, &message)).await;
    }

    if !is_still_active(transfer_id).await? {
        return cancel_nodes(&plan.transfer, &[NodeRole::Target, NodeRole::Source]).await;
    }

    let receive_url = match plan
        .target
        .url(&format!("/api/daemon/servers/{}/transfer/receive", plan.server.id))
    {
        Ok(url) => url,
        Err(_) => {
            return Box::pin(abort_orchestration(
                &plan.transfer,
                "Could not instruct the source daemon to push the transfer archive.",
            ))
            .await;
        }
    };
    let pushed = daemon_api::transfer_action(
        &plan.source,
        plan.server.id,
        json!({
            "action": "push",
            "transfer_id": plan.transfer.id,
            "target_url": receive_url,
            "transfer_token": transfer_token,
            "target_protocol_version": panel_version::protocol(),
        }),
        15,
    )
    .await;
    if let Err(error) = pushed {
        let message = rejection_message(
            &error,
            "Source daemon rejected the transfer push.",
            "Could not instruct the source daemon to push the transfer archive.",
        );
        return Box::pin(abort_orchestration(&plan.transfer, &message)).await;
    }

    if !is_still_active(transfer_id).await? {
        cancel_nodes(&plan.transfer, &[NodeRole::Source, NodeRole::Target]).await?;
    }

    Ok(())
}

/// The daemon's message when it answered with an error, `rejected` when it answered without
/// one, and `unreachable` when it didn't answer (PHP's `extractDaemonErrorMessage` and catch).
fn rejection_message(error: &DaemonError, rejected: &str, unreachable: &str) -> String {
    match error {
        DaemonError::Rejected(_) => error.message_or(rejected),
        DaemonError::NotConfigured => rejected.to_owned(),
        _ => unreachable.to_owned(),
    }
}

async fn abort_orchestration(transfer: &ServerTransfer, error: &str) -> laravel::Result<()> {
    fail_active(transfer.id, error).await?;
    cancel_nodes(transfer, &[NodeRole::Source, NodeRole::Target]).await
}

/// Asks the source daemon to archive the server; fails the transfer when it can't.
async fn notify_source_daemon(server_id: i64, transfer: &ServerTransfer) -> laravel::Result<bool> {
    let Some(server) = Server::find(server_id).await? else {
        fail_active(transfer.id, "Source node no longer exists.").await?;
        return Ok(false);
    };
    let Some(source_node) = Node::find(server.node_id).await? else {
        fail_active(transfer.id, "Source node no longer exists.").await?;
        return Ok(false);
    };

    let result = match DaemonClient::for_node(&source_node).await {
        Ok(daemon) => {
            daemon_api::transfer_action(
                &daemon,
                server.id,
                json!({ "action": "archive", "transfer_id": transfer.id }),
                10,
            )
            .await
        }
        Err(error) => Err(error),
    };

    match result {
        Ok(_) => Ok(true),
        Err(error) => {
            let message = rejection_message(
                &error,
                "Could not reach the source daemon.",
                "Could not reach the source daemon.",
            );
            fail_active(transfer.id, &message).await?;
            Ok(false)
        }
    }
}

/// Tells one side of a transfer to cancel it; best effort.
async fn notify_cancel(transfer: &ServerTransfer, role: NodeRole) -> laravel::Result<()> {
    let node_id = match role {
        NodeRole::Source => transfer.source_node_id,
        NodeRole::Target => transfer.target_node_id,
    };
    let Some(node) = Node::find(node_id).await? else {
        return Ok(());
    };
    if let Ok(daemon) = DaemonClient::for_node(&node).await {
        let _ = daemon_api::transfer_action(
            &daemon,
            transfer.server_id,
            json!({ "action": "cancel", "transfer_id": transfer.id }),
            10,
        )
        .await;
    }

    Ok(())
}

async fn cancel_nodes(transfer: &ServerTransfer, roles: &[NodeRole]) -> laravel::Result<()> {
    for role in roles {
        notify_cancel(transfer, *role).await?;
    }
    Ok(())
}

/// Pushes the moved server's configuration to its new daemon; best effort.
async fn push_to_target_daemon(server: &Server) -> laravel::Result<()> {
    let _ = daemon::server::push(server, None).await;

    Ok(())
}

/// `None` once the source node holds nothing of the server, otherwise why the purge failed.
async fn purge_from_source_node(source_node: &Node, server_id: i64) -> laravel::Result<Option<String>> {
    match daemon::admin::delete_server_from_node(source_node, server_id).await {
        Ok(response) if daemon::admin::volume_was_purged(&response) => Ok(None),
        Ok(_) => Ok(Some(
            "The source node runs an older skyportd that keeps server files on deletion. Update skyportd there; the cleanup is retried automatically."
                .to_owned(),
        )),
        Err(DaemonError::NotConfigured | DaemonError::InvalidUrl(_)) => Ok(Some(
            "The source node is not configured for daemon communication.".to_owned(),
        )),
        Err(error @ DaemonError::Rejected(_)) => {
            let status = error.response().map(|response| response.status().as_u16()).unwrap_or(0);
            Ok(Some(error.message_or(&format!("The source node returned HTTP {status}."))))
        }
        Err(DaemonError::Other(error)) => Err(error),
        Err(_) => Ok(Some("Could not reach the source node.".to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_rank_in_pipeline_order() {
        assert_eq!(phase_rank(Some("archiving")), Some(0));
        assert_eq!(phase_rank(Some("completing")), Some(3));
        assert_eq!(phase_rank(Some("completed")), None);
        assert_eq!(phase_rank(None), None);
    }
}
