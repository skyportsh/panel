//! Daemon enrollment and node credentials (the PHP panel's `NodeConfigurationService`).
//!
//! An admin issues a one-hour enrollment token for a node; skyportd trades it once for a daemon
//! secret (which authenticates its calls to the panel) and a callback token (which authenticates
//! the panel's calls to it). Only SHA-256 hashes of the token and the secret are stored.

use laravel::db;
use laravel::model::{create, update};
use laravel::time::{Timestamp, ToSpan};
use serde_json::{Value, json};

use crate::models::{Location, Node, NodeCredential};
use crate::services::panel_version;
use crate::support::hashing::sha256_hex;
use crate::support::random;
use crate::support::time::iso8601;

/// The UUID a fresh skyportd install reports before the panel assigns it one.
pub const DEFAULT_DAEMON_UUID: &str = "00000000-0000-0000-0000-000000000000";

/// How often skyportd should send heartbeats and poll for tasks, in seconds.
const HEARTBEAT_INTERVAL_SECONDS: u64 = 30;
const TASK_POLL_INTERVAL_SECONDS: u64 = 5;

/// A freshly issued enrollment token, shown to the admin once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedToken {
    pub token: String,
    pub expires_at: Timestamp,
}

/// What skyportd sends to enroll.
#[derive(Debug, Clone)]
pub struct Enrollment<'a> {
    pub token: &'a str,
    pub uuid: &'a str,
    pub version: &'a str,
    pub protocol_version: i64,
}

/// The node credential whose daemon secret is `secret`, if any.
pub async fn credential_for_secret(secret: &str) -> laravel::Result<Option<NodeCredential>> {
    if secret.is_empty() {
        return Ok(None);
    }

    NodeCredential::first_where(NodeCredential::daemon_secret_hash.eq(sha256_hex(secret.as_bytes()))).await
}

/// Issues a new enrollment token for the node, revoking its current daemon secret and callback
/// token, and marks the node as waiting for its daemon.
pub async fn issue(node: &mut Node) -> laravel::Result<IssuedToken> {
    let token = random::alphanumeric(64);
    let expires_at = (laravel::now() + 1.hour()).timestamp();
    let token_hash = sha256_hex(token.as_bytes());

    match NodeCredential::first_where(NodeCredential::node_id.eq(node.id)).await? {
        Some(mut credential) => {
            update!(credential {
                enrollment_token_hash: token_hash,
                enrollment_expires_at: expires_at,
                enrollment_used_at: None::<Timestamp>,
                daemon_secret_hash: None::<String>,
                daemon_secret_issued_at: None::<Timestamp>,
                daemon_callback_token: None::<String>,
            })
            .await?;
        }
        None => {
            create!(NodeCredential {
                node: &*node,
                enrollment_token_hash: token_hash,
                enrollment_expires_at: expires_at,
            })
            .await?;
        }
    }

    update!(node {
        status: "configured",
        daemon_uuid: None::<String>,
        daemon_version: None::<String>,
        enrolled_at: None::<Timestamp>,
    })
    .await?;

    Ok(IssuedToken { token, expires_at })
}

/// Trades a valid, unused, unexpired enrollment token for the daemon's credentials. The inner
/// error is the message skyportd shows (a `422`).
pub async fn enroll(enrollment: &Enrollment<'_>) -> laravel::Result<Result<Value, String>> {
    let token_hash = sha256_hex(enrollment.token.as_bytes());
    let enrolled = db::transaction(async |_tx| {
        let Some(mut credential) = NodeCredential::query()
            .filter(NodeCredential::enrollment_token_hash.eq(token_hash))
            .lock_for_update()
            .first()
            .await?
        else {
            return Ok(Err("The enrollment token is invalid.".to_owned()));
        };
        let Some(mut node) = Node::query()
            .filter(Node::id.eq(credential.node_id))
            .lock_for_update()
            .first()
            .await?
        else {
            return Ok(Err("The enrollment token is invalid.".to_owned()));
        };

        let now = laravel::now().timestamp();
        if credential
            .enrollment_expires_at
            .is_none_or(|expires_at| expires_at < now)
        {
            return Ok(Err("The enrollment token has expired.".to_owned()));
        }
        if credential.enrollment_used_at.is_some() {
            return Ok(Err("The enrollment token has already been used.".to_owned()));
        }
        if let Err(message) = panel_version::ensure_compatible(enrollment.protocol_version) {
            return Ok(Err(message));
        }

        let secret = random::alphanumeric(64);
        let callback_token = random::alphanumeric(64);
        let daemon_uuid = resolve_daemon_uuid(enrollment.uuid, &node);

        update!(credential {
            enrollment_used_at: now,
            daemon_secret_hash: sha256_hex(secret.as_bytes()),
            daemon_secret_issued_at: now,
            daemon_callback_token: callback_token.as_str(),
        })
        .await?;
        update!(node {
            status: "online",
            daemon_uuid: daemon_uuid.as_str(),
            daemon_version: enrollment.version,
            enrolled_at: now,
        })
        .await?;

        Ok(Ok((node, secret, callback_token, daemon_uuid, now)))
    })
    .await?;

    let (node, secret, callback_token, daemon_uuid, now) = match enrolled {
        Ok(values) => values,
        Err(message) => return Ok(Err(message)),
    };

    Ok(Ok(json!({
        "configuration": configuration_payload(&node).await?,
        "daemon_callback_token": callback_token,
        "daemon_secret": secret,
        "daemon_uuid": daemon_uuid,
        "heartbeat_interval_seconds": HEARTBEAT_INTERVAL_SECONDS,
        "name": node.name,
        "node_id": node.id,
        "panel_time": iso8601(&now),
        "panel_version": panel_version::current(),
        "protocol_version": panel_version::protocol(),
        "task_poll_interval_seconds": TASK_POLL_INTERVAL_SECONDS,
    })))
}

/// The node settings skyportd applies on enrollment and after every heartbeat.
pub async fn configuration_payload(node: &Node) -> laravel::Result<Value> {
    let location = Location::find_or_fail(node.location_id).await?;
    let updated_at = node.updated_at.unwrap_or_else(|| laravel::now().timestamp());

    Ok(json!({
        "daemon_port": node.daemon_port,
        "fqdn": node.fqdn,
        "location_country": location.country,
        "location_name": location.name,
        "name": node.name,
        "sftp_port": node.sftp_port,
        "updated_at": iso8601(&updated_at),
        "use_ssl": node.use_ssl,
    }))
}

/// A daemon reporting the placeholder UUID keeps the node's UUID, or gets a new one.
fn resolve_daemon_uuid(requested: &str, node: &Node) -> String {
    if requested != DEFAULT_DAEMON_UUID {
        return requested.to_owned();
    }

    node.daemon_uuid
        .clone()
        .filter(|uuid| !uuid.is_empty())
        .unwrap_or_else(|| laravel::str::uuid().to_string())
}
