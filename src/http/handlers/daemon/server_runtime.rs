//! `POST /api/daemon/servers/{server}/runtime` (the PHP panel's `Daemon\ServerRuntimeController`):
//! runtime status, install failures, backup results and transfer progress.

use laravel::prelude::*;
use laravel::validation::ValidRequest;
use serde_json::json;

use super::{MISSING_SECRET, daemon_secret, message};
use crate::models::Server;
use crate::services::server_runtime_update::{self, RuntimeUpdate};
use crate::services::server_transfer::Progress;

/// A runtime callback (`UpdateServerRuntimeRequest`), validated before the secret is checked.
#[laravel::input]
#[validate(anyone)]
pub struct ServerRuntime {
    #[validate(required, uuid)]
    pub uuid: String,
    #[validate(required, max_length(50))]
    pub version: String,
    #[validate(required, min_value(1))]
    pub protocol_version: i64,
    #[validate(one_of(
        "installing",
        "install_failed",
        "offline",
        "restarting",
        "running",
        "starting",
        "stopping",
        "transferring"
    ))]
    pub status: Option<String>,
    #[validate(max_length(65535))]
    pub last_error: Option<String>,
    pub backup_id: Option<i64>,
    #[validate(one_of("completed", "failed"))]
    pub backup_status: Option<String>,
    #[validate(min_value(0))]
    pub backup_size_bytes: Option<i64>,
    #[validate(max_length(65535))]
    pub backup_error: Option<String>,
    pub transfer_id: Option<i64>,
    #[validate(one_of("archiving", "transferring", "extracting", "completing", "completed", "failed"))]
    pub transfer_status: Option<String>,
    #[validate(min_value(0), max_value(100))]
    pub transfer_progress: Option<i64>,
    #[validate(min_value(0))]
    pub transfer_archive_size: Option<i64>,
    #[validate(min_length(64), max_length(64), regex(r"\A[0-9a-fA-F]{64}\z"))]
    pub transfer_archive_sha256: Option<String>,
    #[validate(max_length(65535))]
    pub transfer_error: Option<String>,
    #[validate(min_value(0))]
    pub transfer_bytes_done: Option<i64>,
    #[validate(min_value(0))]
    pub transfer_bytes_total: Option<i64>,
    #[validate(min_value(0))]
    pub transfer_bytes_per_second: Option<i64>,
}

pub async fn store(server: Server, input: ValidRequest<ServerRuntime>) -> laravel::Result<Response> {
    let Some(secret) = daemon_secret(input.request()) else {
        return Ok(message(StatusCode::UNAUTHORIZED, MISSING_SECRET));
    };
    let (input, _) = input.into_parts();
    let update = RuntimeUpdate {
        uuid: input.uuid,
        protocol_version: input.protocol_version,
        status: input.status,
        last_error: input.last_error,
        backup_id: input.backup_id,
        backup_status: input.backup_status,
        backup_size_bytes: input.backup_size_bytes,
        backup_error: input.backup_error,
        transfer_id: input.transfer_id,
        transfer: Progress {
            status: input.transfer_status,
            progress: input.transfer_progress,
            archive_size: input.transfer_archive_size,
            archive_sha256: input.transfer_archive_sha256,
            error: input.transfer_error,
            bytes_done: input.transfer_bytes_done,
            bytes_total: input.transfer_bytes_total,
            bytes_per_second: input.transfer_bytes_per_second,
        },
    };

    let recorded = Box::pin(server_runtime_update::record(&secret, server, &update)).await?;
    Ok(match recorded {
        Ok(server) => Json(json!({
            "ok": true,
            "server": {
                "id": server.id,
                "last_error": server.last_error,
                "status": server.status,
            },
        }))
        .into_response(),
        Err(error) => message(StatusCode::UNPROCESSABLE_ENTITY, &error),
    })
}
