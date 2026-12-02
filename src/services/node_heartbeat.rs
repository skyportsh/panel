//! Daemon heartbeats (the PHP panel's `NodeHeartbeatService`): skyportd reports in every 30
//! seconds with its identity and host metadata, and gets back the node configuration and the
//! servers the panel expects on the node.

use laravel::model::update;
use serde_json::{Map, Value};

use crate::models::{Node, Server};
use crate::services::{node_configuration, panel_version};
use crate::support::hashing::hash_equals;

/// What a heartbeat carries.
#[derive(Debug, Clone)]
pub struct Heartbeat<'a> {
    pub uuid: &'a str,
    pub version: &'a str,
    pub protocol_version: i64,
    pub system: Option<&'a Value>,
}

/// What the panel answers.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub configuration: Value,
    pub node: Node,
    pub server_ids: Vec<i64>,
}

/// The string host facts kept from a heartbeat, with their maximum lengths.
const STRING_KEYS: [(&str, usize); 7] = [
    ("os", 128),
    ("kernel_version", 128),
    ("arch", 64),
    ("docker_version", 128),
    ("cgroup_driver", 64),
    ("cgroup_version", 32),
    ("storage_driver", 64),
];

/// The numeric host facts kept from a heartbeat.
const INTEGER_KEYS: [&str; 5] = [
    "cpu_threads",
    "memory_mb",
    "containers_running",
    "containers_stopped",
    "containers_total",
];

/// Records a heartbeat from the daemon holding `daemon_secret`. The inner error is the message
/// skyportd gets with a `422`.
pub async fn record(daemon_secret: &str, heartbeat: &Heartbeat<'_>) -> laravel::Result<Result<Recorded, String>> {
    let Some(credential) = node_configuration::credential_for_secret(daemon_secret).await? else {
        return Ok(Err("The daemon secret is invalid.".to_owned()));
    };
    let Some(mut node) = Node::find(credential.node_id).await? else {
        return Ok(Err("The daemon secret is invalid.".to_owned()));
    };
    if let Err(message) = panel_version::ensure_compatible(heartbeat.protocol_version) {
        return Ok(Err(message));
    }
    if node
        .daemon_uuid
        .as_deref()
        .is_some_and(|uuid| !uuid.is_empty() && !hash_equals(uuid, heartbeat.uuid))
    {
        return Ok(Err("The daemon identity does not match this node.".to_owned()));
    }

    let now = laravel::now().timestamp();
    match extract_system_info(heartbeat.system) {
        Some(system_info) => {
            update!(node {
                status: "online",
                daemon_version: heartbeat.version,
                last_seen_at: now,
                system_info: Value::Object(system_info),
            })
            .await?;
        }
        None => {
            update!(node {
                status: "online",
                daemon_version: heartbeat.version,
                last_seen_at: now,
            })
            .await?;
        }
    }

    crate::services::server_transfer::retry_pending_cleanups(&node).await?;

    let server_ids = Server::query()
        .filter(Server::node_id.eq(node.id))
        .order_by(Server::id)
        .pluck(Server::id)
        .await?;

    Ok(Ok(Recorded {
        configuration: node_configuration::configuration_payload(&node).await?,
        node,
        server_ids,
    }))
}

/// Keeps only the allowlisted host and Docker facts from a heartbeat's `system` object: non-blank
/// strings (trimmed and cut to length) and whole numbers (at least zero).
pub fn extract_system_info(system: Option<&Value>) -> Option<Map<String, Value>> {
    let system = system?.as_object()?;
    let mut extracted = Map::new();

    for (key, max_length) in STRING_KEYS {
        if let Some(Value::String(value)) = system.get(key) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                extracted.insert(
                    key.to_owned(),
                    Value::String(trimmed.chars().take(max_length).collect()),
                );
            }
        }
    }

    for key in INTEGER_KEYS {
        let number = match system.get(key) {
            Some(Value::Number(number)) => number.as_i64(),
            Some(Value::String(text)) if text.parse::<i64>().is_ok_and(|parsed| parsed.to_string() == *text) => {
                text.parse::<i64>().ok()
            }
            _ => None,
        };
        if let Some(number) = number {
            extracted.insert(key.to_owned(), Value::from(number.max(0)));
        }
    }

    (!extracted.is_empty()).then_some(extracted)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn keeps_only_allowlisted_facts() {
        let system = json!({
            "os": "  Debian  ",
            "arch": "",
            "kernel_version": "x".repeat(200),
            "cpu_threads": 8,
            "memory_mb": "16384",
            "containers_running": -3,
            "containers_total": "1.5",
            "containers_stopped": 1.5,
            "secret": "nope",
        });

        let extracted = extract_system_info(Some(&system)).unwrap();

        assert_eq!(extracted["os"], "Debian");
        assert!(!extracted.contains_key("arch"));
        assert_eq!(extracted["kernel_version"].as_str().unwrap().len(), 128);
        assert_eq!(extracted["cpu_threads"], 8);
        assert_eq!(extracted["memory_mb"], 16384);
        assert_eq!(extracted["containers_running"], 0);
        assert!(!extracted.contains_key("containers_total"));
        assert!(!extracted.contains_key("containers_stopped"));
        assert!(!extracted.contains_key("secret"));
    }

    #[test]
    fn nothing_to_keep_is_none() {
        assert_eq!(extract_system_info(None), None);
        assert_eq!(extract_system_info(Some(&json!([1, 2]))), None);
        assert_eq!(extract_system_info(Some(&json!({ "os": " " }))), None);
    }
}
