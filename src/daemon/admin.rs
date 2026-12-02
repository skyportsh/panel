//! Daemon calls the admin area makes (the PHP panel's `ServerRemoteUpdateService` and
//! `NodeRemoteUpdateService`), built on [`DaemonClient`].

use laravel::http::Method;
use laravel::http::client::Response;
use laravel::time::ToSpan;
use serde_json::{Value, json};

use super::{DaemonClient, DaemonError};
use crate::models::{Node, Server};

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
