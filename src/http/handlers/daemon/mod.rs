//! The routes skyportd calls (`/api/daemon/*`, the PHP panel's `App\Http\Controllers\Daemon`).
//! Each authenticates the daemon by the bearer secret it got at enrollment; failures answer JSON
//! `{"message": ..}` with the PHP panel's statuses, which skyportd shows or acts on.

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
