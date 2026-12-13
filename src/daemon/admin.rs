//! Daemon calls the admin area makes (the PHP panel's `ServerRemoteUpdateService` and
//! `NodeRemoteUpdateService`), built on [`DaemonClient`].

use laravel::http::Method;
use laravel::http::client::Response;
use laravel::time::ToSpan;
use serde_json::{Value, json};

use super::{DaemonClient, DaemonError};
use crate::models::{Node, Server};
use crate::services::server_configuration;

/// How long the daemon may take to delete a server with its containers and files.
const DELETE_TIMEOUT_SECONDS: i64 = 15;

/// Asks `node` to delete server `server_id` with its containers and files
/// (`DELETE /api/daemon/servers/{id}` with `purge_volume`), as PHP's `deleteFromNode`.
pub async fn delete_server_from_node(node: &Node, server_id: i64) -> Result<Response, DaemonError> {
    let daemon = DaemonClient::for_node(node).await?;
    let request = daemon
        .request(Method::DELETE, &format!("/api/daemon/servers/{server_id}"))?
        .timeout(DELETE_TIMEOUT_SECONDS.seconds())
        .json(daemon.with_identity(json!({ "purge_volume": true })));

    DaemonClient::send(request).await
}

/// Removes `server` from its node, as PHP's `ServerRemoteUpdateService::delete`: whether the node
/// confirmed it. Older daemons ignore `purge_volume` and keep the files, which is logged.
pub async fn delete_server(server: &Server) -> bool {
    let Ok(Some(node)) = Node::find(server.node_id).await else {
        return false;
    };
    let Ok(response) = delete_server_from_node(&node, server.id).await else {
        return false;
    };

    if !volume_was_purged(&response) {
        tracing::warn!(
            server_id = server.id,
            node_id = server.node_id,
            "skyportd kept the files of a deleted server; update skyportd on this node to remove them."
        );
    }

    true
}

/// Whether the daemon says it removed the server's files (`volume_purged: true`).
pub fn volume_was_purged(response: &Response) -> bool {
    response
        .json::<Value>()
        .ok()
        .and_then(|body| body.get("volume_purged").and_then(Value::as_bool))
        == Some(true)
}

/// How long the daemon may take to apply a node configuration.
const CONFIGURATION_TIMEOUT_SECONDS: i64 = 5;

/// Sends `configuration` (the node's new settings, see
/// [`configuration_payload`](crate::services::node_configuration::configuration_payload)) to the
/// daemon of `target` (the node as it was, so the old address), as PHP's
/// `NodeRemoteUpdateService::push`: whether the daemon accepted it. A node that hasn't enrolled,
/// or whose address is invalid, isn't called.
pub async fn push_node_configuration(target: &Node, configuration: Value) -> bool {
    let Ok(daemon) = DaemonClient::for_node(target).await else {
        return false;
    };
    let Ok(request) = daemon.request(Method::POST, "/api/daemon/configuration/sync") else {
        return false;
    };
    let request = request
        .timeout(CONFIGURATION_TIMEOUT_SECONDS.seconds())
        .json(daemon.with_identity(configuration));

    DaemonClient::send(request).await.is_ok()
}

/// How long the daemon may take to save a server's configuration.
const SYNC_TIMEOUT_SECONDS: i64 = 5;

/// How long the daemon may take to answer a power signal or send an install log.
const POWER_TIMEOUT_SECONDS: i64 = 10;

/// Sends the configuration of `configuration` (usually `target` itself) to the node `target`
/// runs on, as PHP's `ServerRemoteUpdateService::push`: whether skyportd accepted it. An
/// unenrolled node, a server without a primary allocation and any daemon failure are `false`.
pub async fn push_server(target: &Server, configuration: Option<&Server>) -> laravel::Result<bool> {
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
        .timeout(SYNC_TIMEOUT_SECONDS.seconds())
        .json(daemon.with_identity(json!({ "server": payload })));

    Ok(DaemonClient::send(request).await.is_ok())
}

/// Asks the server's daemon to reinstall it, as PHP's `ServerPowerService::dispatch($server,
/// 'reinstall')`. When `keep_files` is true, existing server files are preserved and only the
/// cargo install script runs again. The error is the message the admin sees.
pub async fn reinstall_server(server: &Server, keep_files: bool) -> laravel::Result<Result<(), String>> {
    if server.is_transferring() {
        return Ok(Err(
            "This server is being transferred to another node. Power actions are unavailable until the transfer completes."
                .to_owned(),
        ));
    }

    let daemon = match DaemonClient::for_server(server).await {
        Ok(daemon) => daemon,
        Err(DaemonError::NotConfigured) => {
            return Ok(Err("Power controls are not available for this server yet.".to_owned()));
        }
        Err(DaemonError::InvalidUrl(message)) => return Ok(Err(message.to_owned())),
        Err(DaemonError::Other(error)) => return Err(error),
        Err(_) => return Ok(Err("Failed to contact the daemon for this server.".to_owned())),
    };
    let path = format!("/api/daemon/servers/{}/power", server.id);
    let request = match daemon.request(Method::POST, &path) {
        Ok(request) => request,
        Err(DaemonError::InvalidUrl(message)) => return Ok(Err(message.to_owned())),
        Err(_) => return Ok(Err("Failed to contact the daemon for this server.".to_owned())),
    };
    let payload = if keep_files {
        json!({ "signal": "reinstall", "keep_files": true })
    } else {
        json!({ "signal": "reinstall" })
    };
    let request = request
        .timeout(POWER_TIMEOUT_SECONDS.seconds())
        .json(daemon.with_identity(payload));

    Ok(match DaemonClient::send(request).await {
        Ok(_) => Ok(()),
        Err(error @ DaemonError::Rejected(_)) => Err(error.message_or("The daemon rejected the power action.")),
        Err(DaemonError::Other(error)) => return Err(error),
        Err(_) => Err("Failed to contact the daemon for this server.".to_owned()),
    })
}

/// The server's install log from its daemon (`GET /api/daemon/servers/{id}/install-log` as
/// `text/plain`), or `None` when the daemon can't be reached or has none, as PHP's
/// `downloadInstallLog`.
pub async fn install_log(server: &Server) -> Option<String> {
    let daemon = DaemonClient::for_server(server).await.ok()?;
    let request = daemon
        .request(Method::GET, &format!("/api/daemon/servers/{}/install-log", server.id))
        .ok()?
        .header("Accept", "text/plain")
        .timeout(POWER_TIMEOUT_SECONDS.seconds())
        .query(daemon.with_identity(Value::Null));

    let response = DaemonClient::send(request).await.ok()?;

    Some(response.text().into_owned())
}
