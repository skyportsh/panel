//! The skyportd HTTP client core: how the panel addresses a node's daemon.
//!
//! Every PHP service that calls skyportd (`ServerPowerService`, `ServerFilesystemService`,
//! `ServerBackupService`, `ServerTransferService`, ...) repeats the same steps, which live here:
//!
//! - the node must be enrolled: it needs a `daemon_uuid` and a credential with a
//!   `daemon_callback_token` (PHP's `encrypted` cast, decrypted by [`Encrypted`]); otherwise the
//!   call is [`DaemonError::NotConfigured`];
//! - URLs are `scheme://fqdn:daemon_port/path`, with https/wss when the node uses SSL, after the
//!   checks of PHP's `Node::daemonUrl` (a valid FQDN, a valid port, an absolute path);
//! - requests carry the token as a bearer token, accept JSON, follow no redirects (PHP's
//!   `withoutRedirecting`), and time out after 10 seconds unless a call says otherwise;
//! - bodies and queries carry the panel's identity: `panel_version`, `protocol_version` and the
//!   daemon's `uuid`;
//! - a call fails with [`DaemonError::Connection`] when no response arrives and with
//!   [`DaemonError::Rejected`] on a non-2xx status, whose `message` field the panel shows.
//!
//! Area-specific endpoints live in sibling modules (one per area), built on [`DaemonClient`].
//! Tests fake the daemon with `app::testing::fake_daemon` and `app::testing::daemon_url`.
//!
//! [`Encrypted`]: laravel::crypt::Encrypted

pub mod admin;
pub mod api;
pub mod backups;
pub mod files;
pub mod server;

use std::net::Ipv4Addr;
use std::sync::OnceLock;

use laravel::http::Method;
use laravel::http::client::{self, Client, PendingRequest, Response};
use laravel::time::ToSpan;
use serde_json::{Map, Value, json};

use crate::config::skyport::{PROTOCOL_VERSION, Skyport};
use crate::models::{Node, NodeCredential, Server};

/// How long a daemon call waits for its response unless it sets its own timeout.
pub const DEFAULT_TIMEOUT_SECONDS: i64 = 10;

/// How long a daemon call waits to connect.
pub const CONNECT_TIMEOUT_SECONDS: i64 = 10;

/// Hostnames of cloud metadata services, which must never be a node's endpoint.
const BLOCKED_HOSTNAMES: [&str; 6] = [
    "metadata",
    "metadata.google.internal",
    "metadata.goog",
    "metadata.azure.com",
    "instance-data",
    "instance-data.ec2.internal",
];

/// Why a daemon call failed.
#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    /// The node isn't enrolled yet: it has no daemon UUID or no callback token.
    #[error("the node has no daemon credential yet")]
    NotConfigured,
    /// The node's FQDN, port or the endpoint path can't make a safe daemon URL.
    #[error("{0}")]
    InvalidUrl(&'static str),
    /// No response arrived: the daemon is unreachable, the TLS handshake failed or it timed out.
    #[error("failed to contact the daemon: {0}")]
    Connection(#[source] client::Error),
    /// The daemon answered with a status outside 2xx.
    #[error("the daemon answered {}", .0.status())]
    Rejected(Box<Response>),
    /// The daemon answered 2xx with a body the panel can't read.
    #[error("the daemon returned an invalid response")]
    InvalidResponse,
    /// Loading the node's credential failed.
    #[error("{0}")]
    Other(laravel::Error),
}

impl From<laravel::Error> for DaemonError {
    fn from(error: laravel::Error) -> Self {
        Self::Other(error)
    }
}

impl DaemonError {
    /// The daemon's response, when it answered with an error status.
    pub fn response(&self) -> Option<&Response> {
        match self {
            Self::Rejected(response) => Some(response),
            _ => None,
        }
    }

    /// The daemon's own `message` when it rejected the call, otherwise `fallback`, as PHP's
    /// `$response->json('message') ?: $fallback`.
    pub fn message_or(&self, fallback: &str) -> String {
        self.response()
            .and_then(response_message)
            .unwrap_or_else(|| fallback.to_owned())
    }
}

/// The non-empty string `message` field of a daemon's JSON response.
pub fn response_message(response: &Response) -> Option<String> {
    let body: Value = response.json().ok()?;

    body.get("message")
        .and_then(Value::as_str)
        .filter(|message| !message.is_empty())
        .map(str::to_owned)
}

/// Whether `host` is a hostname or IPv4 address a daemon URL may point at, as PHP's
/// `ValidNodeFqdn::isValid`: no scheme, port or path, no cloud metadata host, no `0.0.0.0/8` or
/// link-local address, and no hostname whose last label is numeric.
pub fn is_valid_fqdn(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if BLOCKED_HOSTNAMES.contains(&host.to_ascii_lowercase().as_str()) {
        return false;
    }

    let parts: Vec<&str> = host.split('.').collect();
    let looks_like_ipv4 = parts.len() == 4
        && parts
            .iter()
            .all(|part| (1..=3).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit()));
    if looks_like_ipv4 {
        let Ok(address) = parts
            .iter()
            .map(|part| part.parse::<u8>())
            .collect::<Result<Vec<u8>, _>>()
        else {
            return false;
        };
        // PHP's FILTER_VALIDATE_IP rejects leading zeros, such as `010.0.0.1`.
        if parts.iter().any(|part| part.len() > 1 && part.starts_with('0')) {
            return false;
        }
        let address = Ipv4Addr::new(address[0], address[1], address[2], address[3]);

        return !(address.is_link_local() || address.octets()[0] == 0);
    }

    let valid_label = |label: &str| {
        let bytes = label.as_bytes();
        !bytes.is_empty()
            && bytes.len() <= 63
            && bytes.iter().all(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
            && bytes[0] != b'-'
            && bytes[bytes.len() - 1] != b'-'
    };
    if !parts.iter().all(|label| valid_label(label)) {
        return false;
    }

    let last = parts[parts.len() - 1].to_ascii_lowercase();
    let numeric = last.bytes().all(|byte| byte.is_ascii_digit());
    let hexadecimal = last
        .strip_prefix("0x")
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_hexdigit()));

    !(numeric || hexadecimal)
}

/// The shared transport for daemon calls: no redirects, so the bearer token only reaches the node.
fn transport() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();

    CLIENT.get_or_init(|| {
        Client::new()
            .connect_timeout(CONNECT_TIMEOUT_SECONDS.seconds())
            .configure_transport(|transport| transport.redirect(client::reqwest::redirect::Policy::none()))
    })
}

/// A node's daemon, ready to call.
#[derive(Clone)]
pub struct DaemonClient {
    node_id: i64,
    scheme_ssl: bool,
    fqdn: String,
    port: i64,
    token: String,
    daemon_uuid: String,
}

impl std::fmt::Debug for DaemonClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DaemonClient")
            .field("node_id", &self.node_id)
            .field("base_url", &self.base_url(false))
            .field("token", &"[redacted]")
            .finish()
    }
}

impl DaemonClient {
    /// The daemon of `node`, or [`DaemonError::NotConfigured`] while the node isn't enrolled, or
    /// [`DaemonError::InvalidUrl`] when its FQDN or port is unusable.
    pub async fn for_node(node: &Node) -> Result<Self, DaemonError> {
        let credential = NodeCredential::query()
            .filter(NodeCredential::node_id.eq(node.id))
            .first()
            .await?;
        let token = credential
            .and_then(|credential| credential.daemon_callback_token)
            .map(|token| token.into_inner())
            .filter(|token| !token.is_empty());
        let daemon_uuid = node.daemon_uuid.clone().filter(|uuid| !uuid.is_empty());

        let (Some(token), Some(daemon_uuid)) = (token, daemon_uuid) else {
            return Err(DaemonError::NotConfigured);
        };

        Self::new(node, token, daemon_uuid)
    }

    /// The daemon of the node `server` runs on.
    pub async fn for_server(server: &Server) -> Result<Self, DaemonError> {
        let node = Node::find(server.node_id).await?.ok_or(DaemonError::NotConfigured)?;

        Self::for_node(&node).await
    }

    /// A client for `node` with an already-known token and daemon UUID.
    pub fn new(node: &Node, token: String, daemon_uuid: String) -> Result<Self, DaemonError> {
        if !is_valid_fqdn(&node.fqdn) {
            return Err(DaemonError::InvalidUrl("The node has an invalid FQDN."));
        }
        if !(1..=65535).contains(&node.daemon_port) {
            return Err(DaemonError::InvalidUrl("The node has an invalid daemon port."));
        }

        Ok(Self {
            node_id: node.id,
            scheme_ssl: node.use_ssl,
            fqdn: node.fqdn.clone(),
            port: node.daemon_port,
            token,
            daemon_uuid,
        })
    }

    pub fn node_id(&self) -> i64 {
        self.node_id
    }

    /// The daemon's UUID, which every call sends as `uuid`.
    pub fn daemon_uuid(&self) -> &str {
        &self.daemon_uuid
    }

    /// The bearer token the panel calls the daemon with.
    pub fn token(&self) -> &str {
        &self.token
    }

    fn base_url(&self, websocket: bool) -> String {
        let scheme = match (websocket, self.scheme_ssl) {
            (false, false) => "http",
            (false, true) => "https",
            (true, false) => "ws",
            (true, true) => "wss",
        };

        format!("{scheme}://{}:{}", self.fqdn, self.port)
    }

    fn checked_path(path: &str) -> Result<&str, DaemonError> {
        if !path.starts_with('/') || path.starts_with("//") || path.contains(['\r', '\n', '\0']) {
            return Err(DaemonError::InvalidUrl("The daemon endpoint path is invalid."));
        }

        Ok(path)
    }

    /// The HTTP(S) URL of a daemon endpoint, as PHP's `Node::daemonUrl($path)`.
    pub fn url(&self, path: &str) -> Result<String, DaemonError> {
        Ok(format!("{}{}", self.base_url(false), Self::checked_path(path)?))
    }

    /// The WS(S) URL of a daemon endpoint, as PHP's `Node::daemonUrl($path, websocket: true)`.
    pub fn websocket_url(&self, path: &str) -> Result<String, DaemonError> {
        Ok(format!("{}{}", self.base_url(true), Self::checked_path(path)?))
    }

    /// The identity fields every call carries: `panel_version`, `protocol_version` and `uuid`.
    pub fn identity(&self) -> Map<String, Value> {
        let mut identity = Map::new();
        identity.insert("panel_version".into(), json!(Skyport::current().version()));
        identity.insert("protocol_version".into(), json!(PROTOCOL_VERSION));
        identity.insert("uuid".into(), json!(self.daemon_uuid));
        identity
    }

    /// `fields` (a JSON object, or `null`) with the identity fields added.
    pub fn with_identity(&self, fields: Value) -> Value {
        let mut body = match fields {
            Value::Object(fields) => fields,
            _ => Map::new(),
        };
        body.extend(self.identity());

        Value::Object(body)
    }

    /// A request to a daemon endpoint with the bearer token, `Accept: application/json` and the
    /// default timeout. Add the body or query (see [`with_identity`](Self::with_identity)) and
    /// send it with [`send`](Self::send).
    pub fn request(&self, method: Method, path: &str) -> Result<PendingRequest, DaemonError> {
        Ok(transport()
            .request(method, self.url(path)?)
            .token(&self.token)
            .accept_json()
            .timeout(DEFAULT_TIMEOUT_SECONDS.seconds()))
    }

    /// Sends a daemon request: a missing response is [`DaemonError::Connection`] and a non-2xx
    /// status is [`DaemonError::Rejected`].
    pub async fn send(request: PendingRequest) -> Result<Response, DaemonError> {
        let response = request.send().await.map_err(|error| match error {
            client::Error::Status(response) => DaemonError::Rejected(response),
            error => DaemonError::Connection(error),
        })?;

        if response.successful() {
            Ok(response)
        } else {
            Err(DaemonError::Rejected(Box::new(response)))
        }
    }

    /// `POST`s `fields` plus the identity as JSON.
    pub async fn post(&self, path: &str, fields: Value) -> Result<Response, DaemonError> {
        Self::send(self.request(Method::POST, path)?.json(self.with_identity(fields))).await
    }

    /// `GET`s with `fields` plus the identity as the query string.
    pub async fn get(&self, path: &str, fields: Value) -> Result<Response, DaemonError> {
        Self::send(self.request(Method::GET, path)?.query(self.with_identity(fields))).await
    }

    /// `DELETE`s with `fields` plus the identity as a JSON body.
    pub async fn delete(&self, path: &str, fields: Value) -> Result<Response, DaemonError> {
        Self::send(self.request(Method::DELETE, path)?.json(self.with_identity(fields))).await
    }

    /// The JSON object a successful response carries, or [`DaemonError::InvalidResponse`].
    pub fn json_object(response: &Response) -> Result<Map<String, Value>, DaemonError> {
        match response.json::<Value>() {
            Ok(Value::Object(object)) => Ok(object),
            _ => Err(DaemonError::InvalidResponse),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_valid_fqdn;

    #[test]
    fn accepts_hostnames_and_public_addresses() {
        for host in [
            "node.example.com",
            "localhost",
            "a-b.c",
            "10.0.0.1",
            "192.168.1.20",
            "1.2.3.4",
        ] {
            assert!(is_valid_fqdn(host), "{host}");
        }
    }

    #[test]
    fn rejects_unsafe_hosts() {
        for host in [
            "",
            "metadata",
            "Metadata.Google.Internal",
            "169.254.169.254",
            "0.0.0.0",
            "0.1.2.3",
            "256.1.1.1",
            "010.0.0.1",
            "-bad.example.com",
            "bad-.example.com",
            "bad..example.com",
            "example.com:80",
            "http://example.com",
            "example.com/path",
            "1.2.3",
            "example.123",
            "example.0x1f",
            "under_score.com",
        ] {
            assert!(!is_valid_fqdn(host), "{host}");
        }
        assert!(!is_valid_fqdn(&"a".repeat(254)));
        assert!(!is_valid_fqdn(&format!("{}.com", "a".repeat(64))));
    }

    #[test]
    fn length_limits_are_inclusive() {
        // 253 characters in labels of at most 63 is the longest valid name, one more is too long.
        let label = "a".repeat(63);
        let longest = format!("{label}.{label}.{label}.{}", "a".repeat(61));
        assert_eq!(longest.len(), 253);
        assert!(is_valid_fqdn(&longest));
        assert!(!is_valid_fqdn(&format!("{longest}a")));
        assert!(is_valid_fqdn(&format!("{label}.com")));
        assert!(is_valid_fqdn("a"));
    }

    #[test]
    fn numeric_and_hexadecimal_last_labels_are_refused_only_when_whole() {
        assert!(is_valid_fqdn("node.1a"));
        assert!(is_valid_fqdn("node.0x"));
        assert!(is_valid_fqdn("node.0xg1"));
        assert!(!is_valid_fqdn("node.0XFF"));
        assert!(!is_valid_fqdn("1.2.3.4.5"));
        assert!(is_valid_fqdn("255.255.255.255"));
        assert!(!is_valid_fqdn("1.2.3.04"));
        assert!(is_valid_fqdn("100.0.0.0"));
        assert!(!is_valid_fqdn("169.254.0.1"));
    }
}
