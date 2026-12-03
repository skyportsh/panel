//! Daemon calls of the server transfer flow (the PHP panel's `ServerTransferService`). Server
//! configuration pushes, deletions and power signals live in [`super::server`] and [`super::admin`].

use laravel::http::Method;
use laravel::http::client::Response;
use laravel::time::ToSpan;
use serde_json::Value;

use super::{DaemonClient, DaemonError};

/// Posts a transfer action (`archive`, `prepare`, `push` or `cancel`) for a server to a daemon.
pub async fn transfer_action(
    daemon: &DaemonClient,
    server_id: i64,
    fields: Value,
    timeout_seconds: i64,
) -> Result<Response, DaemonError> {
    let request = daemon
        .request(Method::POST, &format!("/api/daemon/servers/{server_id}/transfer"))?
        .timeout(timeout_seconds.seconds())
        .json(daemon.with_identity(fields));

    DaemonClient::send(request).await
}
