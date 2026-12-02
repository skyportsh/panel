//! `POST /api/daemon/heartbeat` (the PHP panel's `Daemon\HeartbeatController`).

use laravel::prelude::*;
use laravel::validation::ValidRequest;
use serde_json::{Value, json};

use super::{MISSING_SECRET, daemon_secret, message};
use crate::services::node_heartbeat::{self, Heartbeat};
use crate::support::time::iso8601_opt;

/// The host facts a heartbeat may carry (`HeartbeatDaemonRequest`'s `system.*` rules). Unknown
/// keys are ignored.
#[laravel::input]
#[derive(serde::Serialize)]
pub struct SystemInfo {
    #[validate(max_length(128))]
    pub os: Option<String>,
    #[validate(max_length(128))]
    pub kernel_version: Option<String>,
    #[validate(max_length(64))]
    pub arch: Option<String>,
    #[validate(min_value(1), max_value(65535))]
    pub cpu_threads: Option<i64>,
    #[validate(min_value(1), max_value(104_857_600))]
    pub memory_mb: Option<i64>,
    #[validate(max_length(128))]
    pub docker_version: Option<String>,
    #[validate(max_length(64))]
    pub cgroup_driver: Option<String>,
    #[validate(max_length(32))]
    pub cgroup_version: Option<String>,
    #[validate(max_length(64))]
    pub storage_driver: Option<String>,
    #[validate(min_value(0), max_value(1_000_000))]
    pub containers_running: Option<i64>,
    #[validate(min_value(0), max_value(1_000_000))]
    pub containers_stopped: Option<i64>,
    #[validate(min_value(0), max_value(1_000_000))]
    pub containers_total: Option<i64>,
}

/// A heartbeat (`HeartbeatDaemonRequest`), validated before the secret is checked, as in PHP.
#[laravel::input]
#[validate(anyone)]
pub struct DaemonHeartbeat {
    #[validate(required, uuid)]
    pub uuid: String,
    #[validate(required, max_length(50))]
    pub version: String,
    #[validate(required, min_value(1))]
    pub protocol_version: i64,
    pub system: Option<SystemInfo>,
}

pub async fn store(input: ValidRequest<DaemonHeartbeat>) -> laravel::Result<Response> {
    let Some(secret) = daemon_secret(input.request()) else {
        return Ok(message(StatusCode::UNAUTHORIZED, MISSING_SECRET));
    };
    let system = input.system.as_ref().map(serde_json::to_value).transpose()?;
    let heartbeat = Heartbeat {
        uuid: &input.uuid,
        version: &input.version,
        protocol_version: input.protocol_version,
        system: system.as_ref().filter(|system: &&Value| !system.is_null()),
    };

    Ok(match node_heartbeat::record(&secret, &heartbeat).await? {
        Ok(recorded) => Json(json!({
            "ok": true,
            "configuration": recorded.configuration,
            "last_seen_at": iso8601_opt(recorded.node.last_seen_at.as_ref()),
            "server_ids": recorded.server_ids,
        }))
        .into_response(),
        Err(error) => message(StatusCode::UNPROCESSABLE_ENTITY, &error),
    })
}
