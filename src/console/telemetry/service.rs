//! The PHP panel's `TelemetryService`: builds the anonymous install and heartbeat reports and
//! sends them to `SKYPORT_TELEMETRY_ENDPOINT`, unless telemetry is turned off.

use laravel::db::{self, Driver, col};
use laravel::http::client::{self, Error};
use laravel::time::{SignedDuration, ToSpan};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::sanitizer::sanitize_error_message;
use crate::config::skyport::Skyport;
use crate::models::Node;
use crate::services::app_settings::AppSettings;

/// The most error entries a heartbeat carries.
pub const MAX_ERRORS_PER_REPORT: usize = 50;
/// The most nodes a heartbeat describes.
pub const MAX_NODES_PER_REPORT: u64 = 100;
const MAX_ERROR_TYPE_LENGTH: usize = 100;
const MAX_ERROR_COUNT: u64 = 100_000;
/// Hosts allowed to receive telemetry over plain HTTP, for local development and tests.
const LOOPBACK_HOSTS: [&str; 4] = ["localhost", "127.0.0.1", "::1", "[::1]"];

/// One kind of error found in the log, and how often it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorEntry {
    pub kind: String,
    pub message: String,
    pub count: u64,
}

impl ErrorEntry {
    pub fn new(kind: impl Into<String>, message: impl Into<String>, count: u64) -> Self {
        Self {
            kind: kind.into(),
            message: message.into(),
            count,
        }
    }
}

/// Telemetry as configured: the endpoint, the `SKYPORT_TELEMETRY_ENABLED` override and the
/// application key the anonymous IDs derive from.
#[derive(Debug, Clone)]
pub struct Telemetry {
    endpoint: String,
    enabled_override: Option<bool>,
    app_key: String,
}

impl Telemetry {
    /// Telemetry as `.env` configures it.
    pub fn current() -> Self {
        let skyport = Skyport::current();
        Self {
            endpoint: skyport.telemetry_endpoint.clone(),
            enabled_override: skyport.telemetry_override(),
            app_key: laravel::config().app.key.clone().unwrap_or_default(),
        }
    }

    pub fn with_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.endpoint = endpoint.into();
        self
    }

    pub fn with_app_key(mut self, app_key: impl Into<String>) -> Self {
        self.app_key = app_key.into();
        self
    }

    /// Whether telemetry is on: `SKYPORT_TELEMETRY_ENABLED` when set, otherwise the admin setting,
    /// which defaults to on (`AppSettingsService::telemetryEnabled`).
    pub async fn is_enabled(&self) -> bool {
        if let Some(enabled) = self.enabled_override {
            return enabled;
        }
        // PHP treats a missing settings table as the default, on.
        AppSettings::load()
            .await
            .map_or(true, |settings| settings.telemetry_enabled(None))
    }

    pub fn is_configured(&self) -> bool {
        self.endpoint().is_some()
    }

    /// The endpoint when it's a valid URL without credentials, query or fragment, served over
    /// HTTPS, or over HTTP on a loopback host.
    pub fn endpoint(&self) -> Option<&str> {
        let endpoint = self.endpoint.trim();
        let url = url::Url::parse(endpoint).ok()?;
        if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
            return None;
        }
        let host = url.host_str().filter(|host| !host.is_empty())?.to_ascii_lowercase();

        match url.scheme() {
            "https" => Some(endpoint),
            "http" if LOOPBACK_HOSTS.contains(&host.as_str()) => Some(endpoint),
            _ => None,
        }
    }

    /// The SHA-256 of the application key, which identifies the panel without revealing the key.
    pub fn instance_id(&self) -> Option<String> {
        let key = self.app_key.trim();
        (!key.is_empty()).then(|| sha256(key))
    }

    /// The install report, or `None` without an application key.
    pub fn build_install_payload(&self) -> Option<Map<String, Value>> {
        let instance_id = self.instance_id()?;
        let payload = json!({
            "event": "install",
            "instance_id": instance_id,
            "panel_version": Skyport::current().version(),
            "php_version": Value::Null,
        });

        payload.as_object().cloned()
    }

    pub async fn report_install(&self) -> bool {
        match self.build_install_payload() {
            Some(payload) => self.send(payload).await,
            None => false,
        }
    }

    /// The heartbeat: the panel's drivers and versions, resource counts, anonymised nodes and
    /// the sanitised errors.
    pub async fn build_heartbeat_payload(&self, errors: &[ErrorEntry]) -> Map<String, Value> {
        let payload = json!({
            "event": "heartbeat",
            "panel_version": Skyport::current().version(),
            "php_version": Value::Null,
            "panel": panel_metadata().await,
            "totals": totals().await,
            "nodes": self.nodes().await,
            "errors": sanitize_errors(errors),
        });
        let mut payload = payload.as_object().cloned().unwrap_or_default();
        if let Some(instance_id) = self.instance_id() {
            payload.insert("instance_id".into(), instance_id.into());
        }

        payload
    }

    pub async fn report_heartbeat(&self, errors: &[ErrorEntry]) -> bool {
        let payload = self.build_heartbeat_payload(errors).await;
        self.send(payload).await
    }

    /// Reports one error, unless sanitising leaves nothing of its message.
    pub async fn report_error(&self, kind: &str, message: &str) -> bool {
        let message = sanitize_error_message(message);
        if message.is_empty() {
            return false;
        }
        let mut payload = json!({
            "event": "error",
            "panel_version": Skyport::current().version(),
            "error_type": sanitize_error_type(kind),
            "error_message": message,
        })
        .as_object()
        .cloned()
        .unwrap_or_default();
        if let Some(instance_id) = self.instance_id() {
            payload.insert("instance_id".into(), instance_id.into());
        }

        self.send(payload).await
    }

    /// Posts the payload with a timestamp: no redirects, a 5 second timeout and a second attempt
    /// after a connection failure or a 5xx. Telemetry never fails the caller; it answers whether
    /// the endpoint accepted the report.
    async fn send(&self, mut payload: Map<String, Value>) -> bool {
        if !self.is_enabled().await {
            return false;
        }
        let Some(endpoint) = self.endpoint() else {
            tracing::debug!("Telemetry skipped: endpoint is not configured or invalid.");
            return false;
        };
        payload.insert("timestamp".into(), timestamp().into());

        let sent = client::post(endpoint)
            .json(Value::Object(payload))
            .timeout(5.seconds())
            .retry(2, 100.milliseconds())
            .retry_when(|error, _| match error {
                Error::Connection(_) => true,
                Error::Status(response) => response.server_error(),
                _ => false,
            })
            .configure_transport(|transport| transport.redirect(client::reqwest::redirect::Policy::none()))
            .await;

        match sent {
            Ok(response) => response.successful(),
            Err(error) => {
                tracing::debug!("Telemetry send failed: {}", sanitize_error_message(&error.to_string()));
                false
            }
        }
    }

    /// Up to [`MAX_NODES_PER_REPORT`] nodes, most recently seen first, without names, hosts,
    /// addresses or daemon UUIDs.
    async fn nodes(&self) -> Vec<Value> {
        let key = self.app_key.trim();
        if key.is_empty() {
            return Vec::new();
        }
        let Ok(nodes) = Node::query()
            .order_by(Node::last_seen_at.desc())
            .order_by(Node::id.asc())
            .limit(MAX_NODES_PER_REPORT)
            .get()
            .await
        else {
            return Vec::new();
        };

        nodes.iter().map(|node| node_summary(key, node)).collect()
    }
}

/// Carbon's `toIso8601String()` for now.
pub fn timestamp() -> String {
    crate::support::time::iso8601(&laravel::now().timestamp())
}

fn sha256(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

fn node_summary(app_key: &str, node: &Node) -> Value {
    const TEXT_FIELDS: [(&str, usize); 7] = [
        ("os", 128),
        ("kernel_version", 128),
        ("arch", 64),
        ("docker_version", 128),
        ("cgroup_driver", 64),
        ("cgroup_version", 32),
        ("storage_driver", 64),
    ];
    const NUMBER_FIELDS: [&str; 5] = [
        "cpu_threads",
        "memory_mb",
        "containers_running",
        "containers_stopped",
        "containers_total",
    ];

    let daemon_version = node
        .daemon_version
        .as_deref()
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .map(|version| truncate(version, 50));
    let mut entry = Map::new();
    entry.insert("node_id".into(), sha256(&format!("{app_key}:node:{}", node.id)).into());
    entry.insert(
        "status".into(),
        crate::http::handlers::admin::nodes::connection_status(node).into(),
    );
    entry.insert("daemon_version".into(), daemon_version.into());

    let system_info = node.system_info.as_ref().and_then(Value::as_object);
    for (field, max_length) in TEXT_FIELDS {
        if let Some(Value::String(value)) = system_info.and_then(|info| info.get(field)) {
            let cleaned = replace_control_characters(value);
            let cleaned = cleaned.trim();
            if !cleaned.is_empty() {
                entry.insert(field.into(), truncate(cleaned, max_length).into());
            }
        }
    }
    for field in NUMBER_FIELDS {
        if let Some(number) = system_info.and_then(|info| info.get(field)).and_then(php_integer) {
            entry.insert(field.into(), number.max(0).into());
        }
    }

    Value::Object(entry)
}

/// PHP's `is_int($val) || (is_numeric($val) && (string) (int) $val === (string) $val)`: an
/// integer, or a string that is exactly an integer's decimal form.
fn php_integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.parse::<i64>().ok().filter(|number| number.to_string() == *text),
        _ => None,
    }
}

fn replace_control_characters(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut in_run = false;
    for c in value.chars() {
        if c.is_ascii_control() {
            if !in_run {
                out.push(' ');
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    out
}

fn truncate(value: &str, max_length: usize) -> String {
    value.chars().take(max_length).collect()
}

fn sanitize_error_type(kind: &str) -> String {
    let kind = replace_control_characters(kind).trim().to_ascii_lowercase();
    if kind.is_empty() {
        return "error".to_owned();
    }

    truncate(&kind, MAX_ERROR_TYPE_LENGTH)
}

/// Sanitises each entry, merges the ones that sanitise to the same type and message, and keeps
/// the first [`MAX_ERRORS_PER_REPORT`].
pub fn sanitize_errors(errors: &[ErrorEntry]) -> Vec<Value> {
    let mut grouped: Vec<ErrorEntry> = Vec::new();
    for error in errors {
        let kind = sanitize_error_type(&error.kind);
        let message = sanitize_error_message(&error.message);
        if message.is_empty() {
            continue;
        }
        let count = error.count.clamp(1, MAX_ERROR_COUNT);
        match grouped
            .iter_mut()
            .find(|entry| entry.kind == kind && entry.message == message)
        {
            Some(entry) => entry.count = (entry.count + count).min(MAX_ERROR_COUNT),
            None => grouped.push(ErrorEntry::new(kind, message, count)),
        }
    }

    grouped
        .into_iter()
        .take(MAX_ERRORS_PER_REPORT)
        .map(|entry| json!({ "type": entry.kind, "message": entry.message, "count": entry.count }))
        .collect()
}

/// The drivers and database version, as `config('database.default')` and friends name them.
async fn panel_metadata() -> Value {
    let config = laravel::config();
    let session_driver = match &config.session.driver {
        laravel::config::session::Driver::File => "file".to_owned(),
        laravel::config::session::Driver::Database => "database".to_owned(),
        laravel::config::session::Driver::Redis => "redis".to_owned(),
        laravel::config::session::Driver::Cookie => "cookie".to_owned(),
        laravel::config::session::Driver::Memory => "memory".to_owned(),
        laravel::config::session::Driver::Custom(name) => name.clone(),
    };

    json!({
        "database_driver": truncate(&config.database.default, 50),
        "database_version": database_version().await,
        "cache_driver": truncate(&config.cache.default, 50),
        "queue_driver": truncate(&config.queue.default, 50),
        "session_driver": truncate(&session_driver, 50),
        "filesystem_driver": truncate(&config.filesystems.default, 50),
    })
}

/// The server version PDO reports (`PDO::ATTR_SERVER_VERSION`).
async fn database_version() -> Option<String> {
    let driver = db::default_connection().ok()?.driver();
    let version = match driver {
        Driver::Sqlite => db::query!("select sqlite_version()").scalar::<String>().await,
        Driver::Postgres => db::query!("show server_version").scalar::<String>().await,
        Driver::MySql | Driver::MariaDb => db::query!("select version()").scalar::<String>().await,
    };
    let version = version.ok()??;
    let version = version.trim();

    (!version.is_empty()).then(|| truncate(version, 64))
}

/// Resource counts across the panel. A table that can't be counted counts as zero.
async fn totals() -> Value {
    async fn count(query: db::Builder) -> u64 {
        query.count().await.unwrap_or(0)
    }

    let online_since = laravel::now().timestamp() - SignedDuration::from_mins(2);
    let online_nodes = Node::query()
        .filter(Node::status.eq("online") & Node::last_seen_at.ge(online_since))
        .count()
        .await
        .unwrap_or(0);
    let backup_size_bytes: i64 = db::table("backups")
        .sum::<i64>("size_bytes")
        .await
        .ok()
        .flatten()
        .unwrap_or(0)
        .max(0);

    json!({
        "users": count(db::table("users")).await,
        "admins": count(db::table("users").filter(col("is_admin").eq(true))).await,
        "locations": count(db::table("locations")).await,
        "nodes": count(db::table("nodes")).await,
        "online_nodes": online_nodes,
        "servers": count(db::table("servers")).await,
        "allocations": count(db::table("allocations")).await,
        "allocated_allocations": count(db::table("allocations").filter(col("server_id").is_not_null())).await,
        "cargos": count(db::table("cargos")).await,
        "backups": count(db::table("backups")).await,
        "backup_size_bytes": backup_size_bytes,
        "workflows": count(db::table("workflows")).await,
        "interconnects": count(db::table("interconnects")).await,
    })
}
