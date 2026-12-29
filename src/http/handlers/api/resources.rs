//! The PHP panel's `Api\V1` resources for a server's child records: `BackupResource`,
//! `ServerDatabaseResource`, `DatabaseHostResource`, `FirewallRuleResource`,
//! `InterconnectResource`, `ServerUserResource` and `WorkflowResource`. Relations PHP reads from
//! loaded models are passed in by the caller.

use serde_json::{Value, json};

use crate::models::{Backup, DatabaseHost, FirewallRule, Interconnect, Server, ServerDatabase, ServerUser, Workflow};
use crate::services::server_databases::has_capacity;
use crate::support::time::iso8601_opt;

/// `BackupResource::transform`.
pub fn backup_attributes(backup: &Backup) -> Value {
    json!({
        "id": backup.id,
        "server_id": backup.server_id,
        "name": backup.name,
        "uuid": backup.uuid.to_string(),
        "size_bytes": backup.size_bytes,
        "checksum": backup.checksum,
        "status": backup.status,
        "error": backup.error,
        "completed_at": iso8601_opt(backup.completed_at.as_ref()),
        "created_at": iso8601_opt(backup.created_at.as_ref()),
        "updated_at": iso8601_opt(backup.updated_at.as_ref()),
    })
}

/// `ServerDatabaseResource::transform`: the password only with `can_view_password`, and the host
/// (`id`, `name`, `host`, `port`) when it's given.
pub fn server_database_attributes(
    database: &ServerDatabase,
    host: Option<&DatabaseHost>,
    can_view_password: bool,
) -> Value {
    json!({
        "id": database.id,
        "server_id": database.server_id,
        "database_host_id": database.database_host_id,
        "name": database.name,
        "database": database.database,
        "username": database.username,
        "remote": database.remote,
        "password": can_view_password.then(|| database.password.clone().into_inner()),
        "host": host.map(|host| json!({ "id": host.id, "name": host.name, "host": host.host, "port": host.port })),
        "created_at": iso8601_opt(database.created_at.as_ref()),
        "updated_at": iso8601_opt(database.updated_at.as_ref()),
    })
}

/// `DatabaseHostResource::transform`: `databases_count` and `has_capacity` when the count is
/// given (`withCount('databases')`); the username and timestamps unless `for_client`.
pub fn database_host_attributes(host: &DatabaseHost, databases_count: Option<u64>, for_client: bool) -> Value {
    let mut attributes = json!({
        "id": host.id,
        "name": host.name,
        "host": host.host,
        "port": host.port,
        "max_databases": host.max_databases,
        "node_id": host.node_id,
    });
    if let Some(count) = databases_count {
        attributes["databases_count"] = json!(count);
        attributes["has_capacity"] = json!(has_capacity(host, count));
    }
    if !for_client {
        attributes["username"] = json!(host.username);
        attributes["created_at"] = json!(iso8601_opt(host.created_at.as_ref()));
        attributes["updated_at"] = json!(iso8601_opt(host.updated_at.as_ref()));
    }
    attributes
}

/// `FirewallRuleResource::transform`.
pub fn firewall_rule_attributes(rule: &FirewallRule) -> Value {
    json!({
        "id": rule.id,
        "server_id": rule.server_id,
        "direction": rule.direction,
        "action": rule.action,
        "protocol": rule.protocol,
        "source": rule.source,
        "port_start": rule.port_start,
        "port_end": rule.port_end,
        "notes": rule.notes,
        "created_at": iso8601_opt(rule.created_at.as_ref()),
        "updated_at": iso8601_opt(rule.updated_at.as_ref()),
    })
}

/// `InterconnectResource::transform`: `servers` is the loaded relation (`[]` when not loaded),
/// and `is_member` says whether `current_server_id` is in it when both are given.
pub fn interconnect_attributes(
    interconnect: &Interconnect,
    servers: Option<&[Server]>,
    current_server_id: Option<i64>,
) -> Value {
    let members: Vec<Value> = servers
        .unwrap_or_default()
        .iter()
        .map(|server| json!({ "id": server.id, "name": server.name, "status": server.status }))
        .collect();
    let mut attributes = json!({
        "id": interconnect.id,
        "node_id": interconnect.node_id,
        "name": interconnect.name,
        "servers": members,
        "created_at": iso8601_opt(interconnect.created_at.as_ref()),
        "updated_at": iso8601_opt(interconnect.updated_at.as_ref()),
    });
    if let (Some(current), Some(servers)) = (current_server_id, servers) {
        attributes["is_member"] = json!(servers.iter().any(|server| server.id == current));
    }
    attributes
}

/// Loads an interconnect's servers, oldest first.
pub async fn interconnect_servers(interconnect: &Interconnect) -> laravel::Result<Vec<Server>> {
    interconnect.servers().query().order_by(Server::id).get().await
}

/// `ServerUserResource::transform`, never naming the linked account: `email` is
/// `server_subusers::effective_email` of the subuser.
pub fn server_user_attributes(subuser: &ServerUser, email: &str) -> Value {
    json!({
        "id": subuser.id,
        "email": email,
        "permissions": subuser.expanded_permissions(),
        "created_at": iso8601_opt(subuser.created_at.as_ref()),
        "updated_at": iso8601_opt(subuser.updated_at.as_ref()),
    })
}

/// `WorkflowResource::transform`.
pub fn workflow_attributes(workflow: &Workflow) -> Value {
    let list = |value: &Value| if value.is_null() { json!([]) } else { value.clone() };
    json!({
        "id": workflow.id,
        "server_id": workflow.server_id,
        "name": workflow.name,
        "enabled": workflow.enabled,
        "nodes": list(&workflow.nodes),
        "edges": list(&workflow.edges),
        "created_at": iso8601_opt(workflow.created_at.as_ref()),
        "updated_at": iso8601_opt(workflow.updated_at.as_ref()),
    })
}

/// `LocationResource::transform`, with `nodes_count` when it's given (`withCount('nodes')`).
pub fn location_attributes(location: &crate::models::Location, nodes_count: Option<u64>) -> Value {
    let mut attributes = json!({
        "id": location.id,
        "name": location.name,
        "country": location.country,
        "created_at": iso8601_opt(location.created_at.as_ref()),
        "updated_at": iso8601_opt(location.updated_at.as_ref()),
    });
    if let Some(count) = nodes_count {
        attributes["nodes_count"] = json!(count);
    }
    attributes
}

/// `AllocationResource::transform` for an allocation whose `server` relation (the server using it
/// as its primary) was loaded: it counts as assigned when it has a `server_id` or such a server.
pub fn loaded_allocation_attributes(allocation: &crate::models::Allocation, is_primary_of_a_server: bool) -> Value {
    let mut attributes = super::server_resources::allocation_attributes(allocation, None);
    attributes["is_assigned"] = json!(allocation.server_id.is_some() || is_primary_of_a_server);
    attributes
}

/// What a node resource shows besides its columns, as PHP decides by what it loaded.
#[derive(Default)]
pub struct NodeExtras<'a> {
    pub servers_count: Option<u64>,
    pub allocations_count: Option<u64>,
    pub location: Option<&'a crate::models::Location>,
    /// The node's allocations, each with whether a server uses it as its primary.
    pub allocations: Option<Vec<(&'a crate::models::Allocation, bool)>>,
}

/// `NodeResource::transform`. The allocations are sorted by port.
pub fn node_attributes(node: &crate::models::Node, extras: NodeExtras<'_>) -> Value {
    let status = crate::http::handlers::admin::nodes::connection_status(node);
    let mut attributes = json!({
        "id": node.id,
        "location_id": node.location_id,
        "name": node.name,
        "fqdn": node.fqdn,
        "daemon_port": node.daemon_port,
        "sftp_port": node.sftp_port,
        "use_ssl": node.use_ssl,
        "status": node.status,
        "connection_status": status,
        "online": status == "online",
        "daemon_uuid": node.daemon_uuid,
        "daemon_version": node.daemon_version,
        "enrolled_at": iso8601_opt(node.enrolled_at.as_ref()),
        "last_seen_at": iso8601_opt(node.last_seen_at.as_ref()),
        "created_at": iso8601_opt(node.created_at.as_ref()),
        "updated_at": iso8601_opt(node.updated_at.as_ref()),
    });
    if let Some(count) = extras.servers_count {
        attributes["servers_count"] = json!(count);
    }
    if let Some(count) = extras.allocations_count {
        attributes["allocations_count"] = json!(count);
    }
    if let Some(location) = extras.location {
        attributes["location"] = location_attributes(location, None);
    }
    if let Some(mut allocations) = extras.allocations {
        allocations.sort_by_key(|(allocation, _)| allocation.port);
        attributes["allocations"] = allocations
            .into_iter()
            .map(|(allocation, primary)| loaded_allocation_attributes(allocation, primary))
            .collect();
    }
    attributes
}

/// What a user resource shows besides its columns (`withCount`, `include=api_keys`).
#[derive(Default)]
pub struct UserExtras<'a> {
    pub servers_count: Option<u64>,
    pub api_keys_count: Option<u64>,
    pub api_keys: Option<&'a [crate::models::ApiKey]>,
}

/// `UserResource::transform` with the counts and keys the query loaded.
pub fn application_user_attributes(user: &crate::models::User, extras: UserExtras<'_>) -> Value {
    let mut attributes = super::user_attributes(user);
    if let Some(count) = extras.servers_count {
        attributes["servers_count"] = json!(count);
    }
    if let Some(count) = extras.api_keys_count {
        attributes["api_keys_count"] = json!(count);
    }
    if let Some(keys) = extras.api_keys {
        attributes["api_keys"] = keys
            .iter()
            .map(|key| {
                json!({
                    "id": key.id,
                    "type": key.r#type,
                    "identifier": key.identifier,
                    "masked_token": key.masked_token(),
                    "name": key.name,
                    "is_active": key.is_active(),
                    "last_used_at": iso8601_opt(key.last_used_at.as_ref()),
                })
            })
            .collect();
    }
    attributes
}

/// A JSON list or map column as PHP's `array` cast hands it back (`?? []`): `[]` when missing or
/// empty, else the value as stored.
fn php_array_or_empty(value: Option<&Value>) -> (Value, usize) {
    match value {
        Some(Value::Array(items)) if !items.is_empty() => (Value::Array(items.clone()), items.len()),
        Some(Value::Object(map)) if !map.is_empty() => (Value::Object(map.clone()), map.len()),
        _ => (json!([]), 0),
    }
}

/// `CargoResource::transform`: the definition and cargofile with `include_definition`, and
/// `servers_count` when it's given (`withCount('servers')`).
pub fn cargo_attributes(cargo: &crate::models::Cargo, include_definition: bool, servers_count: Option<u64>) -> Value {
    let (docker_images, docker_images_count) = php_array_or_empty(cargo.docker_images.as_ref());
    let (variables, variables_count) = php_array_or_empty(cargo.variables.as_ref());
    let mut attributes = json!({
        "id": cargo.id,
        "name": cargo.name,
        "slug": cargo.slug,
        "author": cargo.author,
        "description": cargo.description,
        "source_type": cargo.source_type,
        "docker_images": docker_images,
        "docker_images_count": docker_images_count,
        "variables": variables,
        "variables_count": variables_count,
        "startup_command": cargo.startup_command,
        "requires_privileged": cargo.requires_privileged,
        "created_at": iso8601_opt(cargo.created_at.as_ref()),
        "updated_at": iso8601_opt(cargo.updated_at.as_ref()),
    });
    if include_definition {
        attributes["definition"] = cargo.definition.clone();
        attributes["cargofile"] = json!(cargo.cargofile);
    }
    if let Some(count) = servers_count {
        attributes["servers_count"] = json!(count);
    }
    attributes
}

/// The Application API's `DatabaseHostResource::transform`: [`database_host_attributes`] plus the
/// `node` (`id`, `name`) and the `databases` when they were loaded.
pub fn application_database_host_attributes(
    host: &DatabaseHost,
    databases_count: Option<u64>,
    node: Option<Option<&crate::models::Node>>,
    databases: Option<&[ServerDatabase]>,
) -> Value {
    let mut attributes = database_host_attributes(host, databases_count, false);
    if let Some(node) = node {
        attributes["node"] = node.map_or(Value::Null, |node| json!({ "id": node.id, "name": node.name }));
    }
    if let Some(databases) = databases {
        attributes["databases"] = databases
            .iter()
            .map(|database| {
                json!({
                    "id": database.id,
                    "server_id": database.server_id,
                    "name": database.name,
                    "database": database.database,
                    "username": database.username,
                    "remote": database.remote,
                    "created_at": iso8601_opt(database.created_at.as_ref()),
                })
            })
            .collect();
    }
    attributes
}

/// What an Application server resource shows besides its columns, as PHP decides by what it
/// loaded. `None` leaves the key out; `allocation: Some(None)` is a loaded but missing primary.
#[derive(Default)]
pub struct ServerExtras<'a> {
    pub databases_count: Option<u64>,
    pub allocation: Option<Option<&'a crate::models::Allocation>>,
    pub allocations: Option<&'a [crate::models::Allocation]>,
    pub user: Option<&'a crate::models::User>,
    pub node: Option<&'a crate::models::Node>,
    pub cargo: Option<&'a crate::models::Cargo>,
    pub active_transfer: Option<Option<&'a crate::models::ServerTransfer>>,
    /// PHP loads the allocations of a server list with only their own columns
    /// (`allocation:id,node_id,server_id,bind_ip,port,ip_alias`), so their timestamps are null.
    pub bare_allocations: bool,
}

/// `ApplicationServerResource::transform`.
pub fn application_server_attributes(server: &Server, extras: ServerExtras<'_>) -> Value {
    let mut attributes = json!({
        "id": server.id,
        "name": server.name,
        "status": server.status,
        "suspended": server.is_suspended(),
        "suspended_at": iso8601_opt(server.suspended_at.as_ref()),
        "user_id": server.user_id,
        "node_id": server.node_id,
        "cargo_id": server.cargo_id,
        "allocation_id": server.allocation_id,
        "memory_mib": server.memory_mib,
        "cpu_limit": server.cpu_limit,
        "disk_mib": server.disk_mib,
        "backup_limit": server.backup_limit,
        "allocation_limit": server.allocation_limit,
        "database_limit": server.database_limit,
        "docker_image": server.docker_image,
        "docker_image_override": server.docker_image_override,
        "startup_command_override": server.startup_command_override,
        "variables": match &server.variables {
            Some(Value::Object(values)) => Value::Object(values.clone()),
            _ => json!({}),
        },
        "last_error": server.last_error,
        "created_at": iso8601_opt(server.created_at.as_ref()),
        "updated_at": iso8601_opt(server.updated_at.as_ref()),
    });
    let allocation = |allocation: &crate::models::Allocation, primary: bool| {
        let mut rendered = super::server_resources::allocation_attributes(allocation, Some(primary));
        if extras.bare_allocations {
            rendered["created_at"] = Value::Null;
            rendered["updated_at"] = Value::Null;
        }
        rendered
    };
    if let Some(count) = extras.databases_count {
        attributes["databases_count"] = json!(count);
    }
    if let Some(primary) = extras.allocation {
        attributes["allocation"] = primary.map_or(Value::Null, |primary| allocation(primary, true));
    }
    if let Some(allocations) = extras.allocations {
        attributes["allocations"] = allocations
            .iter()
            .map(|item| allocation(item, Some(item.id) == server.allocation_id))
            .collect();
    }
    if let Some(user) = extras.user {
        attributes["user"] = json!({ "id": user.id, "name": user.name, "email": user.email });
    }
    if let Some(node) = extras.node {
        attributes["node"] = json!({
            "id": node.id,
            "name": node.name,
            "fqdn": node.fqdn,
            "sftp_port": node.sftp_port,
            "online": crate::services::server_configuration::node_online(node),
        });
    }
    if let Some(cargo) = extras.cargo {
        attributes["cargo"] = json!({
            "id": cargo.id,
            "name": cargo.name,
            "slug": cargo.slug,
            "startup_command": cargo.startup_command,
        });
    }
    if let Some(transfer) = extras.active_transfer {
        attributes["active_transfer"] = transfer.map_or(Value::Null, |transfer| {
            json!({
                "id": transfer.id,
                "status": transfer.status,
                "progress": transfer.progress,
                "source_node_id": transfer.source_node_id,
                "target_node_id": transfer.target_node_id,
                "target_allocation_id": transfer.target_allocation_id,
            })
        });
    }
    attributes
}
