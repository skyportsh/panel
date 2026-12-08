//! The server configuration skyportd runs a server with (PHP's `ServerConfigurationService` and
//! `ServerVariables::resolve`), and the allocations a server holds (`Allocation::forServer`).

use laravel::time::{Dates, ToSpan};
use serde_json::{Value, json};

use crate::models::{Allocation, Cargo, FirewallRule, Interconnect, Node, Server, User, Workflow};
use crate::support::time::iso8601;

/// The allocations assigned to `server` on its node, primary first, then by port: those it holds
/// (`allocations.server_id`) plus its primary, minus any that another server uses as its primary.
pub async fn allocations_for(server: &Server) -> laravel::Result<Vec<Allocation>> {
    let held = match server.allocation_id {
        Some(primary) => Allocation::server_id.eq(server.id) | Allocation::id.eq(primary),
        None => Allocation::server_id.eq(server.id),
    };
    let mut allocations = Allocation::query()
        .filter(Allocation::node_id.eq(server.node_id) & held)
        .get()
        .await?;

    let ids: Vec<i64> = allocations.iter().map(|allocation| allocation.id).collect();
    let taken: Vec<i64> = if ids.is_empty() {
        Vec::new()
    } else {
        Server::query()
            .filter(Server::allocation_id.is_in(ids) & Server::id.ne(server.id))
            .get()
            .await?
            .into_iter()
            .filter_map(|other| other.allocation_id)
            .collect()
    };
    allocations.retain(|allocation| !taken.contains(&allocation.id));
    allocations.sort_by_key(|allocation| {
        (
            Some(allocation.id) != server.allocation_id,
            allocation.port,
            allocation.id,
        )
    });

    Ok(allocations)
}

/// The cargo's variables, with the server's values in place of their defaults.
pub fn resolve_variables(cargo: &Cargo, values: Option<&Value>) -> Value {
    let Some(Value::Array(variables)) = &cargo.variables else {
        return json!([]);
    };

    Value::Array(
        variables
            .iter()
            .map(|variable| {
                let mut variable = variable.clone();
                let key = variable
                    .get("env_variable")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if let Some(value) = values
                    .and_then(|values| values.get(&key))
                    .filter(|value| !value.is_null())
                    && let Value::Object(fields) = &mut variable
                {
                    fields.insert("default_value".into(), Value::String(php_string(value)));
                }
                variable
            })
            .collect(),
    )
}

/// PHP's `(string)` cast of a JSON scalar.
pub fn php_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(true) => "1".to_owned(),
        Value::Bool(false) | Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn json_or(value: &Option<Value>, default: Value) -> Value {
    value.clone().filter(|value| !value.is_null()).unwrap_or(default)
}

/// The message PHP throws when [`payload`] has no primary allocation to describe.
pub const MISSING_PRIMARY_ALLOCATION: &str = "The server is missing its primary allocation.";

/// The `server` payload of skyportd's sync endpoint, or `None` when the server has no primary
/// allocation (PHP throws, and callers treat it as a failed sync).
pub async fn payload(server: &Server) -> laravel::Result<Option<Value>> {
    let Some(allocation_id) = server.allocation_id else {
        return Ok(None);
    };
    let Some(allocation) = Allocation::find(allocation_id).await? else {
        return Ok(None);
    };
    let cargo = Cargo::find_or_fail(server.cargo_id).await?;
    let owner = User::find_or_fail(server.user_id).await?;
    let allocations: Vec<Value> = allocations_for(server)
        .await?
        .iter()
        .map(|item| {
            json!({
                "bind_ip": item.bind_ip,
                "id": item.id,
                "ip_alias": item.ip_alias,
                "is_primary": item.id == allocation.id,
                "port": item.port,
            })
        })
        .collect();

    let interconnects: Vec<Value> = server
        .interconnects()
        .query()
        .order_by(Interconnect::id)
        .get()
        .await?
        .into_iter()
        .filter(|interconnect| interconnect.user_id == server.user_id && interconnect.node_id == server.node_id)
        .map(|interconnect| json!({ "id": interconnect.id, "name": interconnect.name }))
        .collect();
    let workflows: Vec<Value> = Workflow::query()
        .filter(Workflow::server_id.eq(server.id) & Workflow::enabled.eq(true))
        .order_by(Workflow::id)
        .get()
        .await?
        .into_iter()
        .map(|workflow| json!({ "id": workflow.id, "name": workflow.name, "nodes": workflow.nodes }))
        .collect();
    let mounts: Vec<Value> = server
        .mounts()
        .query()
        .order_by(crate::models::Mount::id)
        .get()
        .await?
        .into_iter()
        .map(|mount| json!({ "source": mount.source, "target": mount.target, "read_only": mount.read_only }))
        .collect();
    let firewall_rules: Vec<Value> = FirewallRule::query()
        .filter(FirewallRule::server_id.eq(server.id))
        .order_by(FirewallRule::id)
        .get()
        .await?
        .into_iter()
        .map(|rule| {
            json!({
                "id": rule.id,
                "direction": rule.direction,
                "action": rule.action,
                "protocol": rule.protocol,
                "source": rule.source,
                "port_start": rule.port_start,
                "port_end": rule.port_end,
            })
        })
        .collect();
    let now = iso8601(&laravel::now().timestamp());

    Ok(Some(json!({
        "allocation": {
            "bind_ip": allocation.bind_ip,
            "id": allocation.id,
            "ip_alias": allocation.ip_alias,
            "port": allocation.port,
        },
        "allocations": allocations,
        "cargo": {
            "config_files": cargo.config_files,
            "config_logs": cargo.config_logs,
            "config_startup": cargo.config_startup,
            "config_stop": cargo.config_stop,
            "definition": cargo.definition,
            "disk_mib": server.disk_mib,
            "docker_images": json_or(&cargo.docker_images, json!([])),
            "features": json_or(&cargo.features, json!([])),
            "file_denylist": json_or(&cargo.file_denylist, json!([])),
            "file_hidden_list": json_or(&cargo.file_hidden_list, json!([])),
            "id": cargo.id,
            "install_container": cargo.install_container,
            "install_entrypoint": cargo.install_entrypoint,
            // An admin can create (or keep) a server without its cargo's install script;
            // skyportd then goes straight to starting it.
            "install_script": if server.skip_install_script { None } else { cargo.install_script.clone() },
            "requires_privileged": cargo.requires_privileged,
            "memory_mib": server.memory_mib,
            "name": cargo.name,
            "slug": cargo.slug,
            "source_type": cargo.source_type,
            "startup_command": server.startup_command_override.clone().or_else(|| cargo.startup_command.clone()),
            "variables": resolve_variables(&cargo, server.variables.as_ref()),
        },
        "created_at": server.created_at.as_ref().map_or_else(|| now.clone(), iso8601),
        "docker_image": crate::support::cargo_runtime_image::for_daemon(
            server.docker_image_override.as_deref(),
            cargo.docker_images.as_ref(),
            server.docker_image.as_deref(),
        ),
        "id": server.id,
        "limits": {
            "cpu_limit": server.cpu_limit,
            "cpu_pinning": server.cpu_pinning.clone().unwrap_or_default(),
            "disk_mib": server.disk_mib,
            "io_weight": server.io_weight,
            "memory_mib": server.memory_mib,
        },
        "mounts": mounts,
        "name": server.name,
        "node_id": server.node_id,
        "status": server.status,
        // skyportd keeps a suspended server stopped and refuses to start it, including
        // crash restarts and workflows that run on the node.
        "suspended": server.is_suspended(),
        "updated_at": server.updated_at.as_ref().map_or_else(|| now.clone(), iso8601),
        "user": { "email": owner.email, "id": owner.id, "name": owner.name },
        "volume_path": format!("volumes/{}", server.id),
        "interconnects": interconnects,
        "workflows": workflows,
        "firewall_rules": firewall_rules,
    })))
}

/// Whether a node is online: enrolled and seen in the last two minutes (PHP's `Node::isOnline`).
pub fn node_online(node: &Node) -> bool {
    if node.status == "draft" || node.status == "configured" {
        return false;
    }

    node.last_seen_at
        .as_ref()
        .is_some_and(|seen| !seen.plus(2.minutes()).is_past())
}
