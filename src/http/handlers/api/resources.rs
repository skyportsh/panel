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
