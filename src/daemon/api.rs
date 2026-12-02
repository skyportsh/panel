//! Daemon calls made by the daemon API's callbacks and by the public API: server transfer actions,
//! server configuration pushes, server deletion and power signals (the PHP panel's
//! `ServerTransferService`, `ServerRemoteUpdateService` and `ServerPowerService`).

use laravel::http::Method;
use laravel::http::client::Response;
use laravel::time::ToSpan;
use serde_json::{Value, json};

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

/// Pushes a server's configuration (`server_configuration::payload`) to a daemon, which creates
/// or updates the server there.
pub async fn sync_server(daemon: &DaemonClient, server: Value, timeout_seconds: i64) -> Result<Response, DaemonError> {
    let request = daemon
        .request(Method::POST, "/api/daemon/servers/sync")?
        .timeout(timeout_seconds.seconds())
        .json(daemon.with_identity(json!({ "server": server })));

    DaemonClient::send(request).await
}

/// Deletes a server with its containers and files from a daemon.
pub async fn delete_server(daemon: &DaemonClient, server_id: i64) -> Result<Response, DaemonError> {
    let request = daemon
        .request(Method::DELETE, &format!("/api/daemon/servers/{server_id}"))?
        .timeout(15.seconds())
        .json(daemon.with_identity(json!({ "purge_volume": true })));

    DaemonClient::send(request).await
}

/// Whether a deletion removed the server's files: older skyportd releases ignore `purge_volume`.
pub fn volume_was_purged(response: &Response) -> bool {
    response
        .json::<Value>()
        .is_ok_and(|body| body.get("volume_purged") == Some(&Value::Bool(true)))
}

/// Sends a power signal (`start`, `stop`, `restart`, `kill` or `reinstall`) to the server's daemon
/// (PHP's `ServerPowerService::dispatch`).
pub async fn power(server: &crate::models::Server, signal: &str) -> Result<(), DaemonError> {
    let daemon = DaemonClient::for_server(server).await?;
    daemon
        .post(
            &format!("/api/daemon/servers/{}/power", server.id),
            json!({ "signal": signal }),
        )
        .await?;

    Ok(())
}
