//! The per-server activity log: what people did on a server through the panel and the API (from
//! the audit middleware), and what skyportd saw them do on the console and over SFTP.

use laravel::model::create;
use laravel::time::{Dates, Timestamp, ToSpan};
use serde_json::{Map, Value, json};

use crate::models::{Server, ServerActivity, User};

/// Entries older than this are pruned when new ones arrive.
pub const KEEP_DAYS: i64 = 90;
/// Most events skyportd may send in one request.
pub const MAX_BATCH: usize = 500;
/// The largest `properties` object kept, in bytes of JSON; bigger ones are dropped.
const MAX_PROPERTIES_BYTES: usize = 4096;

/// What skyportd reports, and how the activity page words it.
pub const DAEMON_EVENTS: [(&str, &str); 9] = [
    ("server:console.command", "Sent a console command"),
    ("server:power.start", "Started the server"),
    ("server:power.stop", "Stopped the server"),
    ("server:power.restart", "Restarted the server"),
    ("server:power.kill", "Killed the server"),
    ("server:sftp.write", "Wrote a file over SFTP"),
    ("server:sftp.create-directory", "Created a folder over SFTP"),
    ("server:sftp.rename", "Renamed a file over SFTP"),
    ("server:sftp.delete", "Deleted files over SFTP"),
];

/// Records an action someone took on a server through a panel or API route. The action has
/// already happened, so the log never fails it: a server the action deleted is skipped, and a
/// failed write is only logged.
pub async fn record(
    server_id: i64,
    user_id: Option<i64>,
    event: &str,
    ip: Option<String>,
    properties: Value,
) -> laravel::Result<()> {
    match Server::find(server_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return Ok(()),
        Err(error) => {
            tracing::warn!(server_id, %error, "could not record server activity");
            return Ok(());
        }
    }
    let created = create!(ServerActivity {
        server_id: server_id,
        user_id: user_id,
        event: event,
        ip: ip,
        properties: bounded(properties),
    })
    .await;
    if let Err(error) = created {
        tracing::warn!(server_id, %error, "could not record server activity");
    }

    Ok(())
}

/// The ID of the server a route acts on, if it is a server route that succeeded.
pub fn server_route(route_name: &str, status: u16, server_parameter: Option<&str>) -> Option<i64> {
    let server_route = route_name.starts_with("client.servers.") || route_name.starts_with("api.v1.client.servers.");
    if !server_route || status >= 400 {
        return None;
    }
    server_parameter?.parse().ok()
}

fn bounded(properties: Value) -> Value {
    match &properties {
        Value::Object(map) if !map.is_empty() => {
            if serde_json::to_string(&properties).map_or(usize::MAX, |json| json.len()) <= MAX_PROPERTIES_BYTES {
                properties
            } else {
                json!({ "truncated": true })
            }
        }
        _ => json!({}),
    }
}

/// One event skyportd sent.
#[derive(Debug, serde::Deserialize)]
pub struct DaemonEvent {
    pub server_id: i64,
    pub user_id: Option<i64>,
    pub event: String,
    pub ip: Option<String>,
    #[serde(default)]
    pub metadata: Value,
    /// Unix seconds.
    pub timestamp: i64,
}

/// Stores the events skyportd on `node_id` sent and returns how many were kept. Events for servers
/// on other nodes, unknown events and malformed ones are dropped; unknown users become `None`.
pub async fn record_daemon_events(node_id: i64, events: Vec<Value>) -> laravel::Result<usize> {
    let events: Vec<DaemonEvent> = events
        .into_iter()
        .take(MAX_BATCH)
        .filter_map(|event| serde_json::from_value(event).ok())
        .filter(|event: &DaemonEvent| DAEMON_EVENTS.iter().any(|(name, _)| *name == event.event))
        .collect();
    if events.is_empty() {
        return Ok(0);
    }

    let mut server_ids: Vec<i64> = events.iter().map(|event| event.server_id).collect();
    server_ids.sort_unstable();
    server_ids.dedup();
    let servers: Vec<i64> = Server::query()
        .filter(Server::id.is_in(&server_ids) & Server::node_id.eq(node_id))
        .get()
        .await?
        .into_iter()
        .map(|server| server.id)
        .collect();
    let mut user_ids: Vec<i64> = events.iter().filter_map(|event| event.user_id).collect();
    user_ids.sort_unstable();
    user_ids.dedup();
    let users: Vec<i64> = User::query()
        .filter(User::id.is_in(&user_ids))
        .get()
        .await?
        .into_iter()
        .map(|user| user.id)
        .collect();

    let now = laravel::now().timestamp();
    let oldest = now.minus(7.days());
    let mut kept = 0;
    for event in events {
        if !servers.contains(&event.server_id) {
            continue;
        }
        let at = Timestamp::from_second(event.timestamp)
            .ok()
            .filter(|at| *at >= oldest && *at <= now.plus(1.minutes()))
            .unwrap_or(now);
        let ip = event
            .ip
            .as_deref()
            .and_then(|ip| ip.parse::<std::net::IpAddr>().ok())
            .map(|ip| ip.to_string());
        let properties = match event.metadata {
            Value::Object(map) => Value::Object(map),
            _ => Value::Object(Map::new()),
        };

        create!(ServerActivity {
            server_id: event.server_id,
            user_id: event.user_id.filter(|id| users.contains(id)),
            event: event.event,
            ip: ip,
            properties: bounded(properties),
            created_at: at,
            updated_at: at,
        })
        .await?;
        kept += 1;
    }

    ServerActivity::query()
        .filter(ServerActivity::server_id.is_in(&servers) & ServerActivity::created_at.lt(now.minus(KEEP_DAYS.days())))
        .delete()
        .await?;

    Ok(kept)
}

/// How the activity page describes an event.
pub fn describe(event: &str, properties: &Value) -> String {
    if let Some((_, label)) = DAEMON_EVENTS.iter().find(|(name, _)| *name == event) {
        return (*label).to_owned();
    }

    properties
        .get("description")
        .and_then(Value::as_str)
        .map_or_else(|| crate::http::middleware::audit::action_for(event), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_successful_server_routes_are_server_activity() {
        assert_eq!(server_route("client.servers.power", 302, Some("7")), Some(7));
        assert_eq!(
            server_route("api.v1.client.servers.files.write", 204, Some("12")),
            Some(12)
        );
        assert_eq!(server_route("client.servers.power", 422, Some("7")), None);
        assert_eq!(server_route("admin.servers.update", 302, Some("7")), None);
        assert_eq!(server_route("client.servers.power", 302, None), None);
        assert_eq!(server_route("client.servers.power", 302, Some("abc")), None);
    }

    #[test]
    fn properties_are_objects_of_bounded_size() {
        assert_eq!(bounded(json!(null)), json!({}));
        assert_eq!(bounded(json!(["a"])), json!({}));
        assert_eq!(bounded(json!({ "files": ["/a"] })), json!({ "files": ["/a"] }));
        assert_eq!(
            bounded(json!({ "big": "x".repeat(5000) })),
            json!({ "truncated": true })
        );
    }

    #[test]
    fn events_are_described_for_people() {
        assert_eq!(describe("server:power.start", &json!({})), "Started the server");
        assert_eq!(
            describe(
                "client.servers.backups.store",
                &json!({ "description": "Created server backup" })
            ),
            "Created server backup"
        );
        assert_eq!(
            describe("client.servers.something", &json!({})),
            "Client Servers Something"
        );
    }
}
