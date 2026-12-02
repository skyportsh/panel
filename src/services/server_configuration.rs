//! The server definition skyportd runs a server from (the PHP panel's
//! `ServerConfigurationService`), plus the bits of `App\Support\ServerVariables` and
//! `Allocation::forServer` it needs.
//!
//! The daemon reads this payload from `GET /api/daemon/servers/{server}/sync` and from the panel's
//! pushes to `POST /api/daemon/servers/sync`, so its shape is part of the daemon protocol.

use serde_json::{Map, Value, json};

use crate::models::{Allocation, Cargo, FirewallRule, Interconnect, Server, User, Workflow};
use crate::support::time::iso8601;

/// Why a server can't be described to its daemon.
pub const MISSING_PRIMARY_ALLOCATION: &str = "The server is missing its primary allocation.";

/// The allocations a server may use: those assigned to it on its node, plus its primary one,
/// except any that is another server's primary allocation. The primary one comes first.
pub async fn allocations_for_server(server: &Server) -> laravel::Result<Vec<Allocation>> {
    let mut owned = Allocation::server_id.eq(server.id);
    if let Some(primary) = server.allocation_id {
        owned |= Allocation::id.eq(primary);
    }
    let mut allocations = Allocation::query()
        .filter(Allocation::node_id.eq(server.node_id))
        .filter(owned)
        .order_by(Allocation::id)
        .get()
        .await?;

    let ids: Vec<i64> = allocations.iter().map(|allocation| allocation.id).collect();
    let taken: Vec<Option<i64>> = if ids.is_empty() {
        Vec::new()
    } else {
        Server::query()
            .filter(Server::allocation_id.is_in(&ids) & Server::id.ne(server.id))
            .pluck(Server::allocation_id)
            .await?
    };
    allocations.retain(|allocation| !taken.contains(&Some(allocation.id)));
    allocations.sort_by_key(|allocation| Some(allocation.id) != server.allocation_id);

    Ok(allocations)
}

/// The cargo's variables with the server's values in place of the defaults
/// (`ServerVariables::resolve`).
pub fn resolve_variables(cargo: &Cargo, values: Option<&Value>) -> Vec<Value> {
    let values = values.and_then(Value::as_object);
    let Some(Value::Array(variables)) = &cargo.variables else {
        return Vec::new();
    };

    variables
        .iter()
        .map(|variable| {
            let mut variable = variable.clone();
            let key = variable
                .get("env_variable")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if let (Some(value), Some(object)) = (
                values
                    .and_then(|values| values.get(&key))
                    .filter(|value| !value.is_null()),
                variable.as_object_mut(),
            ) {
                object.insert("default_value".to_owned(), Value::String(php_string(value)));
            }
            variable
        })
        .collect()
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

fn list_or_empty(value: Option<&Value>) -> Value {
    value
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or_else(|| json!([]))
}

/// The server's full definition for its daemon. The inner error is
/// [`MISSING_PRIMARY_ALLOCATION`].
pub async fn payload(server: &Server) -> laravel::Result<Result<Value, &'static str>> {
    let Some(primary) = (match server.allocation_id {
        Some(id) => Allocation::find(id).await?,
        None => None,
    }) else {
        return Ok(Err(MISSING_PRIMARY_ALLOCATION));
    };

    let cargo = Cargo::find_or_fail(server.cargo_id).await?;
    let user = User::find_or_fail(server.user_id).await?;
    let allocations: Vec<Value> = allocations_for_server(server)
        .await?
        .iter()
        .map(|allocation| {
            json!({
                "bind_ip": allocation.bind_ip,
                "id": allocation.id,
                "ip_alias": allocation.ip_alias,
                "is_primary": allocation.id == primary.id,
                "port": allocation.port,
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

    let now = laravel::now().timestamp();
    let mut cargo_payload = Map::new();
    cargo_payload.insert("config_files".into(), json!(cargo.config_files));
    cargo_payload.insert("config_logs".into(), json!(cargo.config_logs));
    cargo_payload.insert("config_startup".into(), json!(cargo.config_startup));
    cargo_payload.insert("config_stop".into(), json!(cargo.config_stop));
    cargo_payload.insert("definition".into(), cargo.definition.clone());
    cargo_payload.insert("disk_mib".into(), json!(server.disk_mib));
    cargo_payload.insert("docker_images".into(), list_or_empty(cargo.docker_images.as_ref()));
    cargo_payload.insert("features".into(), list_or_empty(cargo.features.as_ref()));
    cargo_payload.insert("file_denylist".into(), list_or_empty(cargo.file_denylist.as_ref()));
    cargo_payload.insert(
        "file_hidden_list".into(),
        list_or_empty(cargo.file_hidden_list.as_ref()),
    );
    cargo_payload.insert("id".into(), json!(cargo.id));
    cargo_payload.insert("install_container".into(), json!(cargo.install_container));
    cargo_payload.insert("install_entrypoint".into(), json!(cargo.install_entrypoint));
    cargo_payload.insert("install_script".into(), json!(cargo.install_script));
    cargo_payload.insert("requires_privileged".into(), json!(cargo.requires_privileged));
    cargo_payload.insert("memory_mib".into(), json!(server.memory_mib));
    cargo_payload.insert("name".into(), json!(cargo.name));
    cargo_payload.insert("slug".into(), json!(cargo.slug));
    cargo_payload.insert("source_type".into(), json!(cargo.source_type));
    cargo_payload.insert(
        "startup_command".into(),
        json!(
            server
                .startup_command_override
                .as_ref()
                .or(cargo.startup_command.as_ref())
        ),
    );
    cargo_payload.insert(
        "variables".into(),
        Value::Array(resolve_variables(&cargo, server.variables.as_ref())),
    );

    Ok(Ok(json!({
        "allocation": {
            "bind_ip": primary.bind_ip,
            "id": primary.id,
            "ip_alias": primary.ip_alias,
            "port": primary.port,
        },
        "allocations": allocations,
        "cargo": cargo_payload,
        "created_at": iso8601(&server.created_at.unwrap_or(now)),
        "docker_image": server.docker_image_override.as_ref().or(server.docker_image.as_ref()),
        "id": server.id,
        "limits": {
            "cpu_limit": server.cpu_limit,
            "disk_mib": server.disk_mib,
            "memory_mib": server.memory_mib,
        },
        "name": server.name,
        "node_id": server.node_id,
        "status": server.status,
        "updated_at": iso8601(&server.updated_at.unwrap_or(now)),
        "user": {
            "email": user.email,
            "id": user.id,
            "name": user.name,
        },
        "volume_path": format!("volumes/{}", server.id),
        "interconnects": interconnects,
        "workflows": workflows,
        "firewall_rules": firewall_rules,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_string_casts_like_php() {
        assert_eq!(php_string(&json!("a")), "a");
        assert_eq!(php_string(&json!(5)), "5");
        assert_eq!(php_string(&json!(true)), "1");
        assert_eq!(php_string(&json!(false)), "");
        assert_eq!(php_string(&Value::Null), "");
    }
}
