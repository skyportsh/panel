//! The routes skyportd calls (`/api/daemon/*`, the PHP panel's `App\Http\Controllers\Daemon`).
//! Each authenticates the daemon by the bearer secret it got at enrollment; failures answer JSON
//! `{"message": ..}` with the PHP panel's statuses, which skyportd shows or acts on.

pub mod activity;
pub mod backup_upload;
pub mod configuration;
pub mod heartbeat;
pub mod server_runtime;
pub mod server_sync;
pub mod sftp_auth;

use laravel::prelude::*;
use serde_json::json;

/// The message every daemon route answers when the request has no bearer secret.
pub const MISSING_SECRET: &str = "Missing daemon secret.";

/// A JSON `{"message": ..}` response with a status.
pub fn message(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "message": message }))).into_response()
}

/// The non-empty bearer secret of a daemon request.
pub fn daemon_secret(request: &Request) -> Option<String> {
    request
        .bearer_token()
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
}

/// The node whose daemon holds `secret`, after checking its identity and protocol version, or the
/// response a failure gets.
pub async fn authenticated_node(
    secret: Option<String>,
    daemon_uuid: &str,
    protocol_version: i64,
) -> laravel::Result<Result<crate::models::Node, Response>> {
    let Some(secret) = secret else {
        return Ok(Err(message(StatusCode::UNAUTHORIZED, MISSING_SECRET)));
    };
    let Some(credential) = crate::services::node_configuration::credential_for_secret(&secret).await? else {
        return Ok(Err(message(StatusCode::UNAUTHORIZED, "Invalid daemon secret.")));
    };
    let Some(node) = crate::models::Node::find(credential.node_id).await? else {
        return Ok(Err(message(StatusCode::UNAUTHORIZED, "Invalid daemon secret.")));
    };
    if let Err(error) = crate::services::panel_version::ensure_compatible(protocol_version) {
        return Ok(Err(message(StatusCode::UNPROCESSABLE_ENTITY, &error)));
    }
    if node
        .daemon_uuid
        .as_deref()
        .is_some_and(|uuid| !uuid.is_empty() && !crate::support::hashing::hash_equals(uuid, daemon_uuid))
    {
        return Ok(Err(message(
            StatusCode::UNPROCESSABLE_ENTITY,
            "The daemon identity does not match this node.",
        )));
    }

    Ok(Ok(node))
}

/// Whether `value` is a UUID in its hyphenated form, as Laravel's `uuid` rule checks.
pub fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

#[cfg(test)]
mod tests {
    #[test]
    fn uuids_are_hyphenated_hex() {
        assert!(super::is_uuid("550e8400-e29b-41d4-a716-446655440000"));
        assert!(super::is_uuid("550E8400-E29B-41D4-A716-446655440000"));
        assert!(!super::is_uuid("550e8400e29b41d4a716446655440000"));
        assert!(!super::is_uuid("550e8400-e29b-41d4-a716-44665544000g"));
        assert!(!super::is_uuid("550e8400-e29b-41d4-a716-4466554400000"));
    }
}
