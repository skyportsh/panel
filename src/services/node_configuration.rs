//! `NodeConfigurationService`: the enrollment token an admin hands to skyportd, and the
//! configuration a node's daemon runs with.

use laravel::model::{create, update};
use laravel::time::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use crate::models::{Location, Node, NodeCredential};
use crate::support::hashing::sha256_hex;
use crate::support::random::alphanumeric;
use crate::support::time::iso8601;

/// How long an enrollment token works.
const ENROLLMENT_TOKEN_LIFETIME: SignedDuration = SignedDuration::from_hours(1);

/// A freshly issued enrollment token.
#[derive(Debug, Clone)]
pub struct IssuedToken {
    pub token: String,
    pub expires_at: Timestamp,
}

/// Issues a new enrollment token for `node`. It resets the node to `configured` and revokes the
/// daemon's current secret and callback token, so the daemon has to enroll again.
pub async fn issue(node: &mut Node) -> laravel::Result<IssuedToken> {
    let token = alphanumeric(64);
    let expires_at = laravel::now().timestamp() + ENROLLMENT_TOKEN_LIFETIME;
    let token_hash = sha256_hex(token.as_bytes());

    let existing = NodeCredential::query()
        .filter(NodeCredential::node_id.eq(node.id))
        .first()
        .await?;
    match existing {
        Some(mut credential) => {
            update!(credential {
                enrollment_token_hash: Some(token_hash),
                enrollment_expires_at: Some(expires_at),
                enrollment_used_at: None,
                daemon_secret_hash: None,
                daemon_secret_issued_at: None,
                daemon_callback_token: None,
            })
            .await?;
        }
        None => {
            create!(NodeCredential {
                node_id: node.id,
                enrollment_token_hash: Some(token_hash),
                enrollment_expires_at: Some(expires_at),
            })
            .await?;
        }
    }

    update!(node {
        status: "configured",
        daemon_uuid: None,
        daemon_version: None,
        enrolled_at: None,
    })
    .await?;

    Ok(IssuedToken { token, expires_at })
}

/// The settings a node's daemon runs with (`configurationPayload`).
pub fn configuration_payload(node: &Node, location: &Location) -> Value {
    json!({
        "daemon_port": node.daemon_port,
        "fqdn": node.fqdn,
        "location_country": location.country,
        "location_name": location.name,
        "name": node.name,
        "sftp_port": node.sftp_port,
        "updated_at": iso8601(&node.updated_at.unwrap_or_else(|| laravel::now().timestamp())),
        "use_ssl": node.use_ssl,
    })
}
