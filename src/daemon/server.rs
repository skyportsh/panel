//! Server lifecycle calls on skyportd for the client pages: pushing a server's configuration
//! (`ServerRemoteUpdateService::push`) and power signals (`ServerPowerService`).

use laravel::http::Method;
use laravel::time::ToSpan;
use serde_json::json;

use super::{DaemonClient, DaemonError};
use crate::models::Server;
use crate::services::server_configuration;

/// Sends the configuration of `configuration` (usually `target` itself) to the node `target`
/// runs on. Returns whether skyportd accepted it; an unenrolled node, a server without a primary
/// allocation and any daemon failure count as `false`, as in PHP.
pub async fn push(target: &Server, configuration: Option<&Server>) -> laravel::Result<bool> {
    let daemon = match DaemonClient::for_server(target).await {
        Ok(daemon) => daemon,
        Err(DaemonError::Other(error)) => return Err(error),
        Err(_) => return Ok(false),
    };
    let Some(payload) = server_configuration::payload(configuration.unwrap_or(target)).await? else {
        return Ok(false);
    };
    let Ok(request) = daemon.request(Method::POST, "/api/daemon/servers/sync") else {
        return Ok(false);
    };
    let request = request
        .timeout(5.seconds())
        .json(daemon.with_identity(json!({ "server": payload })));

    Ok(DaemonClient::send(request).await.is_ok())
}

/// Sends a power signal to the server's daemon.
pub async fn power(server: &Server, signal: &str) -> Result<(), DaemonError> {
    let daemon = DaemonClient::for_server(server).await?;
    daemon
        .post(
            &format!("/api/daemon/servers/{}/power", server.id),
            json!({ "signal": signal }),
        )
        .await?;

    Ok(())
}
