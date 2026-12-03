//! The Application API's overview and permission matrix (the PHP panel's
//! `Api\V1\Application\OverviewController`).

use laravel::prelude::*;
use serde_json::{Value, json};

use super::resource;
use crate::http::handlers::admin::nodes::connection_status;
use crate::models::{ApiKey, Cargo, Location, Node, Server, User};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::{api_permission_registry, panel_version};
use crate::support::time::iso8601_opt;

/// `GET /api/v1/application/overview`: versions, record counts, allocated resources and each
/// node's status.
pub async fn show(_auth: ApiAuth) -> laravel::Result<Response> {
    let nodes: Vec<Value> = Node::query()
        .order_by(Node::id.asc())
        .get()
        .await?
        .iter()
        .map(|node| {
            json!({
                "id": node.id,
                "name": node.name,
                "fqdn": node.fqdn,
                "status": node.status,
                "online": connection_status(node) == "online",
                "last_seen_at": iso8601_opt(node.last_seen_at.as_ref()),
            })
        })
        .collect();
    let nodes_online = nodes.iter().filter(|node| node["online"] == true).count();
    let memory: Vec<i64> = Server::query().pluck(Server::memory_mib).await?;
    let disk: Vec<i64> = Server::query().pluck(Server::disk_mib).await?;

    Ok(resource(
        "overview",
        json!({
            "version": panel_version::current(),
            "protocol_version": panel_version::protocol(),
            "commit": panel_version::commit(),
            "counts": {
                "users": User::query().count().await?,
                "admins": User::query().filter(User::is_admin.eq(true)).count().await?,
                "nodes": nodes.len(),
                "nodes_online": nodes_online,
                "locations": Location::query().count().await?,
                "cargos": Cargo::query().count().await?,
                "servers": Server::query().count().await?,
                "api_keys": ApiKey::query().count().await?,
            },
            "allocated_resources": {
                "memory_mib": memory.iter().sum::<i64>(),
                "disk_mib": disk.iter().sum::<i64>(),
            },
            "nodes": nodes,
        }),
        StatusCode::OK,
        None,
    ))
}

/// `GET /api/v1/application/permissions`: the Application and Client permission matrices.
pub async fn permissions(_auth: ApiAuth) -> Response {
    let matrix = |kind: &str| {
        json!({
            "groups": api_permission_registry::groups_for_type(kind),
            "available": api_permission_registry::available_permissions_for_type(kind),
            "wildcards": api_permission_registry::wildcard_tokens_for_type(kind),
        })
    };

    resource(
        "permission_matrix",
        json!({
            "application": matrix(ApiKey::TYPE_APPLICATION),
            "client": matrix(ApiKey::TYPE_CLIENT),
        }),
        StatusCode::OK,
        None,
    )
}
