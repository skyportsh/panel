//! The per-server activity log: what people did on a server through the panel and the API (from
//! the audit middleware), and what skyportd saw them do on the console and over SFTP.

use laravel::db::{self, Builder, Condition, col};
use laravel::model::{Relation, create};
use laravel::time::{Dates, Timestamp, ToSpan};
use serde_json::{Map, Value, json};

use crate::models::{Server, ServerActivity, User};
use crate::support::time::iso8601_opt;

/// Entries older than this are pruned when new ones arrive.
pub const KEEP_DAYS: i64 = 90;
/// Most events skyportd may send in one request.
pub const MAX_BATCH: usize = 500;
/// Maximum number of rows returned by a single CSV/JSON export.
pub const MAX_EXPORT_ROWS: usize = 10_000;
/// The largest `properties` object kept, in bytes of JSON; bigger ones are dropped.
const MAX_PROPERTIES_BYTES: usize = 4096;

/// What skyportd reports, and how the activity page words it.
pub const DAEMON_EVENTS: [(&str, &str); 21] = [
    ("server:console.command", "Sent a console command"),
    ("server:power.start", "Started the server"),
    ("server:power.stop", "Stopped the server"),
    ("server:power.restart", "Restarted the server"),
    ("server:power.kill", "Killed the server"),
    ("server:sftp.write", "Wrote a file over SFTP"),
    ("server:sftp.create-directory", "Created a folder over SFTP"),
    ("server:sftp.rename", "Renamed a file over SFTP"),
    ("server:sftp.delete", "Deleted files over SFTP"),
    ("server:lifecycle.crash", "Server crashed unexpectedly"),
    ("server:lifecycle.oom", "Server ran out of memory (OOM)"),
    ("server:lifecycle.install.completed", "Server installation completed"),
    ("server:lifecycle.install.failed", "Server installation failed"),
    ("server:workflow.completed", "Workflow completed"),
    ("server:workflow.failed", "Workflow failed"),
    ("server:backup.completed", "Backup completed"),
    ("server:backup.failed", "Backup failed"),
    ("server:backup.restored", "Backup restored"),
    ("server:backup.restore-failed", "Backup restore failed"),
    ("server:sftp.auth.success", "Signed in over SFTP"),
    ("server:sftp.auth.failed", "Failed SFTP sign-in attempt"),
];

/// Valid non-`"all"` source filter values.
pub const SOURCES: [&str; 5] = ["panel", "api", "console", "sftp", "system"];
/// Valid range filter values.
pub const RANGES: [&str; 5] = ["24h", "7d", "30d", "90d", "custom"];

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

/// Classifies an event name into its activity source tab (`sftp`, `console`, `system`, `api`, `panel`).
pub fn source_of(event: &str) -> &'static str {
    if event.starts_with("server:sftp.") {
        "sftp"
    } else if event.starts_with("server:console.") || event.starts_with("server:power.") {
        "console"
    } else if event.starts_with("server:lifecycle.")
        || event.starts_with("server:workflow.")
        || event.starts_with("server:backup.")
    {
        "system"
    } else if event.starts_with("api.") {
        "api"
    } else {
        "panel"
    }
}

/// The details worth showing: files, commands and the like, without bookkeeping keys.
pub fn public_properties(properties: &Value) -> Value {
    match properties {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| !matches!(key.as_str(), "description" | "impersonator_id" | "api_key_identifier"))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        ),
        _ => json!({}),
    }
}

/// Raw filter inputs accepted by both the Inertia activity page and the Client API.
#[derive(Debug, Clone, Default)]
pub struct ActivityFilterParams {
    pub source: Option<String>,
    pub search: Option<String>,
    pub actor: Option<String>,
    pub event: Option<String>,
    pub range: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
}

/// Sanitized filter values echoed back to the UI and used to build queries.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct NormalizedFilters {
    pub source: String,
    pub search: String,
    pub actor: String,
    pub event: String,
    pub range: String,
    pub from: String,
    pub to: String,
}

fn trimmed(value: Option<&str>) -> String {
    value.map(str::trim).unwrap_or_default().to_owned()
}

/// Normalizes raw query parameters into the canonical filter contract.
pub fn normalize_filters(params: &ActivityFilterParams) -> NormalizedFilters {
    let source = params
        .source
        .as_deref()
        .map(str::trim)
        .filter(|source| SOURCES.contains(source))
        .unwrap_or("all")
        .to_owned();
    let search = trimmed(params.search.as_deref());
    let actor = {
        let raw = trimmed(params.actor.as_deref());
        if raw == "system" || raw.parse::<i64>().is_ok_and(|id| id > 0) {
            raw
        } else {
            String::new()
        }
    };
    let event = trimmed(params.event.as_deref());
    let range = params
        .range
        .as_deref()
        .map(str::trim)
        .filter(|range| RANGES.contains(range))
        .unwrap_or("")
        .to_owned();
    let from = trimmed(params.from.as_deref());
    let to = trimmed(params.to.as_deref());

    NormalizedFilters {
        source,
        search,
        actor,
        event,
        range,
        from,
        to,
    }
}

fn source_condition(source: &str) -> Option<Condition> {
    match source {
        "sftp" => Some(ServerActivity::event.starts_with("server:sftp.")),
        "console" => Some(
            ServerActivity::event.starts_with("server:console.") | ServerActivity::event.starts_with("server:power."),
        ),
        "system" => Some(
            ServerActivity::event.starts_with("server:lifecycle.")
                | ServerActivity::event.starts_with("server:workflow.")
                | ServerActivity::event.starts_with("server:backup."),
        ),
        "api" => Some(ServerActivity::event.starts_with("api.")),
        "panel" => Some(
            !ServerActivity::event.starts_with("server:sftp.")
                & !ServerActivity::event.starts_with("server:console.")
                & !ServerActivity::event.starts_with("server:power.")
                & !ServerActivity::event.starts_with("server:lifecycle.")
                & !ServerActivity::event.starts_with("server:workflow.")
                & !ServerActivity::event.starts_with("server:backup.")
                & !ServerActivity::event.starts_with("api."),
        ),
        _ => None,
    }
}

fn is_date_only(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit)
}

fn parse_from_timestamp(raw: &str) -> Option<Timestamp> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if is_date_only(raw) {
        format!("{raw}T00:00:00Z").parse::<Timestamp>().ok()
    } else {
        raw.parse::<Timestamp>().ok()
    }
}

/// Returns `(timestamp, inclusive)`: date-only `YYYY-MM-DD` becomes `(next_day_00:00:00Z, false)`
/// so `created_at < next_day` includes the entire calendar day in UTC; RFC3339 is inclusive.
fn parse_to_timestamp(raw: &str) -> Option<(Timestamp, bool)> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if is_date_only(raw) {
        let start = format!("{raw}T00:00:00Z").parse::<Timestamp>().ok()?;
        Some((start.plus(24.hours()), false))
    } else {
        raw.parse::<Timestamp>().ok().map(|ts| (ts, true))
    }
}

/// Builds the filtered, newest-first `ServerActivity` query for `server_id`.
///
/// `show_ip` MUST be `user.is_admin`: when `false`, `search` never inspects `ip` so non-admins
/// cannot probe IP addresses through search queries.
pub fn filtered_query(server_id: i64, filters: &NormalizedFilters, show_ip: bool) -> Builder<ServerActivity> {
    let mut query = ServerActivity::query()
        .with(ServerActivity::user)
        .filter(ServerActivity::server_id.eq(server_id))
        .filter(source_condition(&filters.source));

    if filters.actor == "system" {
        query = query.filter(ServerActivity::user_id.is_null());
    } else if let Ok(user_id) = filters.actor.parse::<i64>() {
        query = query.filter(ServerActivity::user_id.eq(user_id));
    }

    if !filters.event.is_empty() {
        query = query.filter(ServerActivity::event.eq(filters.event.as_str()));
    }

    let now = laravel::now().timestamp();
    match filters.range.as_str() {
        "24h" => {
            query = query.filter(ServerActivity::created_at.ge(now.minus(24.hours())));
        }
        "7d" => {
            query = query.filter(ServerActivity::created_at.ge(now.minus(7.days())));
        }
        "30d" => {
            query = query.filter(ServerActivity::created_at.ge(now.minus(30.days())));
        }
        "90d" => {
            query = query.filter(ServerActivity::created_at.ge(now.minus(90.days())));
        }
        _ => {
            if let Some(from) = parse_from_timestamp(&filters.from) {
                query = query.filter(ServerActivity::created_at.ge(from));
            }
            if let Some((to, inclusive)) = parse_to_timestamp(&filters.to) {
                if inclusive {
                    query = query.filter(ServerActivity::created_at.le(to));
                } else {
                    query = query.filter(ServerActivity::created_at.lt(to));
                }
            }
        }
    }

    if !filters.search.is_empty() {
        let term = filters.search.as_str();
        let base = ServerActivity::event.contains(term)
            | col("properties").contains(term)
            | ServerActivity::user.exists_where(User::name.contains(term) | User::email.contains(term));
        let condition = if show_ip {
            base | ServerActivity::ip.contains(term)
        } else {
            base
        };
        query = query.filter(condition);
    }

    query.order_by(ServerActivity::id.desc())
}

/// Distinct actors and events present on `server_id` for the Inertia filter dropdowns.
pub async fn filter_options(server_id: i64) -> laravel::Result<Value> {
    let user_ids: Vec<i64> = db::table("server_activities")
        .select(["user_id"])
        .distinct()
        .filter(col("server_id").eq(server_id) & col("user_id").is_not_null())
        .get::<i64>()
        .await?;

    let mut actors = vec![json!({
        "value": "system",
        "label": "System",
        "email": Value::Null,
    })];
    if !user_ids.is_empty() {
        let users = User::query()
            .filter(User::id.is_in(&user_ids))
            .order_by(User::name)
            .get()
            .await?;
        for user in users {
            actors.push(json!({
                "value": user.id.to_string(),
                "label": user.name,
                "email": user.email,
            }));
        }
    }

    let mut event_names: Vec<String> = db::table("server_activities")
        .select(["event"])
        .distinct()
        .filter(col("server_id").eq(server_id))
        .get::<String>()
        .await?;
    event_names.sort();
    let events: Vec<Value> = event_names
        .into_iter()
        .map(|event| {
            let label = describe(&event, &json!({}));
            json!({ "value": event, "label": label })
        })
        .collect();

    Ok(json!({
        "actors": actors,
        "events": events,
    }))
}

/// Serializes one `ServerActivity` entry for the Inertia page (`ip` is `null` for non-admins).
pub fn serialize_inertia_entry(entry: &ServerActivity, show_ip: bool) -> Value {
    let properties = entry.properties.clone().unwrap_or_else(|| json!({}));
    json!({
        "id": entry.id,
        "event": entry.event,
        "source": source_of(&entry.event),
        "description": describe(&entry.event, &properties),
        "properties": public_properties(&properties),
        "ip": if show_ip { entry.ip.clone() } else { None },
        "user": entry.user.as_ref().map(|user: &User| json!({ "id": user.id, "name": user.name, "email": user.email })),
        "created_at": iso8601_opt(entry.created_at.as_ref()),
    })
}

/// Serializes one `ServerActivity` entry for the Client API and JSON export (`ip` key is included
/// only for admins).
pub fn serialize_api_entry(entry: &ServerActivity, show_ip: bool) -> Value {
    let properties = entry.properties.clone().unwrap_or_else(|| json!({}));
    let mut object = Map::new();
    object.insert("id".to_owned(), json!(entry.id));
    object.insert("event".to_owned(), json!(entry.event));
    object.insert("source".to_owned(), json!(source_of(&entry.event)));
    object.insert("description".to_owned(), json!(describe(&entry.event, &properties)));
    object.insert("properties".to_owned(), public_properties(&properties));
    if show_ip {
        object.insert("ip".to_owned(), json!(entry.ip));
    }
    object.insert(
        "user".to_owned(),
        entry.user.as_ref().map_or(
            Value::Null,
            |user: &User| json!({ "id": user.id, "name": user.name, "email": user.email }),
        ),
    );
    object.insert("created_at".to_owned(), json!(iso8601_opt(entry.created_at.as_ref())));
    Value::Object(object)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Csv,
    Json,
}

impl ExportFormat {
    /// Parses `?format=` (`csv` or `json`, defaulting to `json` when omitted/blank).
    pub fn parse(raw: Option<&str>) -> Result<Self, &'static str> {
        match raw.map(str::trim) {
            None | Some("") => Ok(Self::Json),
            Some(value) if value.eq_ignore_ascii_case("json") => Ok(Self::Json),
            Some(value) if value.eq_ignore_ascii_case("csv") => Ok(Self::Csv),
            _ => Err("The format must be either csv or json."),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            Self::Csv => "text/csv; charset=utf-8",
            Self::Json => "application/json; charset=utf-8",
        }
    }
}

/// Fetches up to [`MAX_EXPORT_ROWS`] filtered activity entries for export.
pub async fn export_entries(
    server_id: i64,
    filters: &NormalizedFilters,
    show_ip: bool,
) -> laravel::Result<Vec<ServerActivity>> {
    filtered_query(server_id, filters, show_ip)
        .limit(MAX_EXPORT_ROWS as u64)
        .get()
        .await
}

/// Neutralizes spreadsheet formula injection (leading `=`, `+`, `-`, `@`, `\t`, `\r`) and applies
/// RFC 4180 CSV quoting.
pub fn sanitize_csv_cell(value: &str) -> String {
    let neutralized = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if neutralized.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", neutralized.replace('"', "\"\""))
    } else {
        neutralized
    }
}

/// Renders filtered activity rows as CSV or JSON (`ip` included only when `show_ip` is true).
pub fn render_export(entries: &[ServerActivity], format: ExportFormat, show_ip: bool) -> String {
    match format {
        ExportFormat::Json => {
            let items: Vec<Value> = entries
                .iter()
                .map(|entry| serialize_api_entry(entry, show_ip))
                .collect();
            serde_json::to_string_pretty(&items).unwrap_or_else(|_| "[]".to_owned())
        }
        ExportFormat::Csv => {
            let mut out = String::new();
            if show_ip {
                out.push_str("id,created_at,source,event,description,actor_name,actor_email,ip,properties\r\n");
            } else {
                out.push_str("id,created_at,source,event,description,actor_name,actor_email,properties\r\n");
            }

            for entry in entries {
                let properties = entry.properties.clone().unwrap_or_else(|| json!({}));
                let created_at = iso8601_opt(entry.created_at.as_ref()).unwrap_or_default();
                let source = source_of(&entry.event);
                let description = describe(&entry.event, &properties);
                let actor_name = entry.user.as_ref().map_or("System", |user| user.name.as_str());
                let actor_email = entry.user.as_ref().map_or("", |user| user.email.as_str());
                let props_json = serde_json::to_string(&public_properties(&properties)).unwrap_or_else(|_| "{}".into());

                let mut cells = vec![
                    sanitize_csv_cell(&entry.id.to_string()),
                    sanitize_csv_cell(&created_at),
                    sanitize_csv_cell(source),
                    sanitize_csv_cell(&entry.event),
                    sanitize_csv_cell(&description),
                    sanitize_csv_cell(actor_name),
                    sanitize_csv_cell(actor_email),
                ];
                if show_ip {
                    cells.push(sanitize_csv_cell(entry.ip.as_deref().unwrap_or("")));
                }
                cells.push(sanitize_csv_cell(&props_json));

                out.push_str(&cells.join(","));
                out.push_str("\r\n");
            }
            out
        }
    }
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
            describe("server:lifecycle.oom", &json!({})),
            "Server ran out of memory (OOM)"
        );
        assert_eq!(
            describe("server:sftp.auth.failed", &json!({})),
            "Failed SFTP sign-in attempt"
        );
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

    #[test]
    fn source_classification_covers_all_categories() {
        assert_eq!(source_of("server:sftp.write"), "sftp");
        assert_eq!(source_of("server:sftp.auth.failed"), "sftp");
        assert_eq!(source_of("server:console.command"), "console");
        assert_eq!(source_of("server:power.restart"), "console");
        assert_eq!(source_of("server:lifecycle.crash"), "system");
        assert_eq!(source_of("server:lifecycle.oom"), "system");
        assert_eq!(source_of("server:lifecycle.install.completed"), "system");
        assert_eq!(source_of("server:workflow.completed"), "system");
        assert_eq!(source_of("server:backup.completed"), "system");
        assert_eq!(source_of("server:backup.restore-failed"), "system");
        assert_eq!(source_of("api.v1.client.servers.power"), "api");
        assert_eq!(source_of("client.servers.files.write"), "panel");
    }

    #[test]
    fn csv_cells_neutralize_formula_injection_and_quote() {
        assert_eq!(sanitize_csv_cell("normal"), "normal");
        assert_eq!(sanitize_csv_cell("=CMD|' /C calc'!A0"), "'=CMD|' /C calc'!A0");
        assert_eq!(sanitize_csv_cell("+1+1"), "'+1+1");
        assert_eq!(sanitize_csv_cell("-2+3"), "'-2+3");
        assert_eq!(sanitize_csv_cell("@SUM(A1:A2)"), "'@SUM(A1:A2)");
        assert_eq!(sanitize_csv_cell("\t=1+1"), "'\t=1+1");
        assert_eq!(sanitize_csv_cell("\r=1+1"), "\"'\r=1+1\"");
        assert_eq!(sanitize_csv_cell("a,b\"c"), "\"a,b\"\"c\"");
        assert_eq!(
            sanitize_csv_cell("=HYPERLINK(\"http://x\",\"y\")"),
            "\"'=HYPERLINK(\"\"http://x\"\",\"\"y\"\")\""
        );
    }

    #[test]
    fn export_format_parses_csv_json_and_rejects_others() {
        assert_eq!(ExportFormat::parse(None), Ok(ExportFormat::Json));
        assert_eq!(ExportFormat::parse(Some("")), Ok(ExportFormat::Json));
        assert_eq!(ExportFormat::parse(Some("JSON")), Ok(ExportFormat::Json));
        assert_eq!(ExportFormat::parse(Some("csv")), Ok(ExportFormat::Csv));
        assert!(ExportFormat::parse(Some("xml")).is_err());
    }

    #[test]
    fn date_parsing_handles_date_only_and_rfc3339() {
        assert_eq!(
            parse_from_timestamp("2026-03-10"),
            Some("2026-03-10T00:00:00Z".parse().unwrap())
        );
        assert_eq!(
            parse_from_timestamp("2026-03-10T12:30:00Z"),
            Some("2026-03-10T12:30:00Z".parse().unwrap())
        );
        assert_eq!(
            parse_to_timestamp("2026-03-10"),
            Some(("2026-03-11T00:00:00Z".parse().unwrap(), false))
        );
        assert_eq!(
            parse_to_timestamp("2026-03-10T12:30:00Z"),
            Some(("2026-03-10T12:30:00Z".parse().unwrap(), true))
        );
        assert_eq!(parse_from_timestamp("not-a-date"), None);
        assert_eq!(parse_to_timestamp(""), None);
    }
}
