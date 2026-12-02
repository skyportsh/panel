//! The server and allocation resources of the API (the PHP panel's `ClientServerResource` and
//! `AllocationResource`), with the relations a request includes (`?include=node,cargo,allocations`)
//! loaded in one query each for a whole page of servers.

use std::collections::HashMap;

use laravel::time::ToSpan;
use serde_json::{Value, json};

use crate::models::{Allocation, Cargo, Node, Server};
use crate::support::time::iso8601_opt;
use crate::support::{cargo_runtime_image, server_power_state};

/// The relations a server resource may include.
pub const SERVER_INCLUDES: [&str; 4] = ["node", "cargo", "allocation", "allocations"];

/// `AllocationResource::transform`. `is_primary` is added when known. An allocation counts as
/// assigned when it has a `server_id`.
pub fn allocation_attributes(allocation: &Allocation, is_primary: Option<bool>) -> Value {
    let mut attributes = json!({
        "id": allocation.id,
        "node_id": allocation.node_id,
        "server_id": allocation.server_id,
        "bind_ip": allocation.bind_ip,
        "port": allocation.port,
        "ip_alias": allocation.ip_alias,
        "is_assigned": allocation.server_id.is_some(),
        "created_at": iso8601_opt(allocation.created_at.as_ref()),
        "updated_at": iso8601_opt(allocation.updated_at.as_ref()),
    });
    if let Some(is_primary) = is_primary {
        attributes["is_primary"] = json!(is_primary);
    }
    attributes
}

/// `Node::isOnline`: a node that finished configuration and was seen in the last two minutes.
pub fn node_is_online(node: &Node) -> bool {
    if node.status == "draft" || node.status == "configured" {
        return false;
    }
    let cutoff = (laravel::now() - 2.minutes()).timestamp();

    node.last_seen_at.is_some_and(|seen| seen > cutoff)
}

/// The relations of a page of servers: the primary allocation always, the rest when included.
#[derive(Default)]
pub struct ServerRelations {
    primary: HashMap<i64, Allocation>,
    nodes: Option<HashMap<i64, Node>>,
    cargos: Option<HashMap<i64, Cargo>>,
    allocations: Option<HashMap<i64, Vec<Allocation>>>,
}

impl ServerRelations {
    /// Loads the relations of `servers` that `includes` names, plus each primary allocation.
    pub async fn load(servers: &[Server], includes: &[&str]) -> laravel::Result<Self> {
        let mut relations = Self::default();
        if servers.is_empty() {
            return Ok(relations);
        }

        let primary_ids: Vec<i64> = servers.iter().filter_map(|server| server.allocation_id).collect();
        if !primary_ids.is_empty() {
            relations.primary = Allocation::query()
                .filter(Allocation::id.is_in(primary_ids))
                .get()
                .await?
                .into_iter()
                .map(|allocation| (allocation.id, allocation))
                .collect();
        }
        if includes.contains(&"node") {
            let ids: Vec<i64> = servers.iter().map(|server| server.node_id).collect();
            relations.nodes = Some(
                Node::query()
                    .filter(Node::id.is_in(ids))
                    .get()
                    .await?
                    .into_iter()
                    .map(|node| (node.id, node))
                    .collect(),
            );
        }
        if includes.contains(&"cargo") {
            let ids: Vec<i64> = servers.iter().map(|server| server.cargo_id).collect();
            relations.cargos = Some(
                Cargo::query()
                    .filter(Cargo::id.is_in(ids))
                    .get()
                    .await?
                    .into_iter()
                    .map(|cargo| (cargo.id, cargo))
                    .collect(),
            );
        }
        if includes.contains(&"allocations") {
            let ids: Vec<i64> = servers.iter().map(|server| server.id).collect();
            let mut grouped: HashMap<i64, Vec<Allocation>> = HashMap::new();
            for allocation in Allocation::query()
                .filter(Allocation::server_id.is_in(ids))
                .order_by(Allocation::id.asc())
                .get()
                .await?
            {
                if let Some(server_id) = allocation.server_id {
                    grouped.entry(server_id).or_default().push(allocation);
                }
            }
            relations.allocations = Some(grouped);
        }

        Ok(relations)
    }
}

/// `ClientServerResource::transform`: `is_owner` compares with `viewer_user_id`, and
/// `permissions` (the request's effective server permissions) is added when given.
pub fn client_server_attributes(
    server: &Server,
    viewer_user_id: Option<i64>,
    permissions: Option<&[String]>,
    relations: &ServerRelations,
) -> Value {
    let mut attributes = json!({
        "id": server.id,
        "name": server.name,
        "status": server.status,
        "is_owner": viewer_user_id == Some(server.user_id),
        "limits": {
            "memory_mib": server.memory_mib,
            "cpu_limit": server.cpu_limit,
            "disk_mib": server.disk_mib,
        },
        "feature_limits": {
            "backup_limit": server.backup_limit,
            "allocation_limit": server.allocation_limit,
            "database_limit": server.database_limit,
        },
        "allowed_power_actions": server_power_state::map_for(&server.status),
        "docker_image": server.docker_image,
        "last_error": server.last_error,
        "created_at": iso8601_opt(server.created_at.as_ref()),
        "updated_at": iso8601_opt(server.updated_at.as_ref()),
    });

    if let Some(permissions) = permissions {
        attributes["permissions"] = json!(permissions);
    }
    if let Some(allocation) = server.allocation_id.and_then(|id| relations.primary.get(&id)) {
        attributes["allocation"] = allocation_attributes(allocation, Some(true));
    }
    if let Some(node) = relations.nodes.as_ref().and_then(|nodes| nodes.get(&server.node_id)) {
        attributes["node"] = json!({
            "id": node.id,
            "name": node.name,
            "fqdn": node.fqdn,
            "sftp_port": node.sftp_port,
            "online": node_is_online(node),
        });
    }
    if let Some(cargo) = relations
        .cargos
        .as_ref()
        .and_then(|cargos| cargos.get(&server.cargo_id))
    {
        attributes["cargo"] = json!({
            "id": cargo.id,
            "name": cargo.name,
            "slug": cargo.slug,
            "effective_docker_image": cargo_runtime_image::resolve(
                cargo.docker_images.as_ref(),
                server.docker_image.as_deref(),
            ),
        });
    }
    if let Some(allocations) = &relations.allocations {
        let list: Vec<Value> = allocations
            .get(&server.id)
            .map(|allocations| {
                allocations
                    .iter()
                    .map(|allocation| {
                        allocation_attributes(allocation, Some(server.allocation_id == Some(allocation.id)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        attributes["allocations"] = json!(list);
    }

    attributes
}
