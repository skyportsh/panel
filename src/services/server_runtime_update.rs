//! Server state callbacks from skyportd (the PHP panel's `ServerRuntimeUpdateService`): runtime
//! status and install failures, backup results and transfer progress, all through
//! `POST /api/daemon/servers/{server}/runtime`.

use laravel::model::update;

use crate::models::{Backup, Node, Server, ServerTransfer};
use crate::services::server_transfer::{self, Progress};
use crate::services::{node_configuration, panel_version, server_events};
use crate::support::hashing::hash_equals;

/// A runtime callback.
#[derive(Debug, Clone, Default)]
pub struct RuntimeUpdate {
    pub uuid: String,
    pub protocol_version: i64,
    pub status: Option<String>,
    pub last_error: Option<String>,
    pub backup_id: Option<i64>,
    pub backup_status: Option<String>,
    pub backup_size_bytes: Option<i64>,
    pub backup_error: Option<String>,
    pub transfer_id: Option<i64>,
    pub transfer: Progress,
}

/// Applies a callback from the daemon holding `daemon_secret` about `server`, and returns the
/// server as it is now. The inner error is the message skyportd gets with a `422`.
pub async fn record(
    daemon_secret: &str,
    mut server: Server,
    update: &RuntimeUpdate,
) -> laravel::Result<Result<Server, String>> {
    let Some(credential) = node_configuration::credential_for_secret(daemon_secret).await? else {
        return Ok(Err("The daemon secret is invalid.".to_owned()));
    };
    let Some(node) = Node::find(credential.node_id).await? else {
        return Ok(Err("The daemon secret is invalid.".to_owned()));
    };
    if let Err(message) = panel_version::ensure_compatible(update.protocol_version) {
        return Ok(Err(message));
    }
    if node
        .daemon_uuid
        .as_deref()
        .is_some_and(|uuid| !uuid.is_empty() && !hash_equals(uuid, &update.uuid))
    {
        return Ok(Err("The daemon identity does not match this node.".to_owned()));
    }
    if server.node_id != node.id {
        return Ok(Err("The server does not belong to this node.".to_owned()));
    }

    if let Some(transfer_id) = update.transfer_id {
        let transfer = ServerTransfer::query()
            .filter(ServerTransfer::id.eq(transfer_id) & ServerTransfer::server_id.eq(server.id))
            .first()
            .await?;
        if let Some(transfer) = transfer {
            Box::pin(server_transfer::handle_progress(&transfer, &update.transfer)).await?;
        }
        if update.status.is_none() {
            return Ok(Ok(fresh(server).await?));
        }
    }

    if let (Some(backup_id), Some(backup_status)) = (update.backup_id, update.backup_status.as_deref()) {
        let backup = Backup::query()
            .filter(Backup::id.eq(backup_id) & Backup::server_id.eq(server.id))
            .first()
            .await?;
        if let Some(mut backup) = backup {
            let completed_at = if backup_status == "completed" {
                Some(laravel::now().timestamp())
            } else {
                backup.completed_at
            };
            let size_bytes = update.backup_size_bytes.unwrap_or(backup.size_bytes);
            // A finished S3 upload no longer needs its multipart ID; a failed one is aborted in
            // case the node couldn't, so its parts don't linger in the bucket.
            let finished = matches!(backup_status, "completed" | "failed");
            if finished && backup_status == "failed" && backup.disk == "s3" {
                abort_s3_upload(&backup).await;
            }
            let upload_id = if finished { None } else { backup.upload_id.clone() };
            update!(backup {
                status: backup_status,
                size_bytes: size_bytes,
                error: update.backup_error.clone(),
                completed_at: completed_at,
                upload_id: upload_id,
            })
            .await?;
        }
        if update.status.is_none() {
            return Ok(Ok(fresh(server).await?));
        }
    }

    // PHP writes the status as sent, which is NULL when a callback carries neither a transfer, a
    // backup nor a status; the column is NOT NULL, so such a callback leaves it unchanged.
    match &update.status {
        Some(status) if !server.is_transferring() => {
            let previous = server.status.clone();
            let previous_error = server.last_error.clone();
            update!(server {
                last_error: update.last_error.clone(),
                status: status.as_str(),
            })
            .await?;
            for (kind, message) in server_events::for_status_change(
                &previous,
                previous_error.as_deref(),
                status,
                update.last_error.as_deref(),
            ) {
                server_events::record(server.id, kind, message, None).await?;
            }
        }
        _ => {
            update!(server {
                last_error: update.last_error.clone(),
            })
            .await?;
        }
    }

    Ok(Ok(fresh(server).await?))
}

async fn fresh(server: Server) -> laravel::Result<Server> {
    Ok(server.fresh().await?.unwrap_or(server))
}

/// Aborts a backup's unfinished S3 multipart upload; failures are only logged.
async fn abort_s3_upload(backup: &Backup) {
    let Some(upload_id) = backup.upload_id.as_deref() else {
        return;
    };
    let Ok(settings) = crate::services::app_settings::current().await else {
        return;
    };
    let Some(config) = settings.s3_config() else {
        return;
    };
    let key = settings.s3_object_key(backup.server_id, &backup.uuid.to_string());
    if let Err(error) = config.abort_multipart_upload(&key, upload_id).await {
        tracing::warn!(backup = %backup.uuid, %error, "could not abort a failed S3 backup upload");
    }
}
