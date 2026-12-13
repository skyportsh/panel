//! Power signals and console websocket credentials (PHP's `ServerPowerService` and
//! `ServerWebsocketTokenService`). Errors are the messages the client pages show with a `422`.

use hmac::{Hmac, Mac};
use laravel::time::{Dates, ToSpan};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};
use sha2::Sha256;

use crate::config::skyport::{PROTOCOL_VERSION, Skyport};
use crate::daemon::{self, DaemonClient, DaemonError};
use crate::models::{Server, ServerUser};
use crate::support::time::iso8601;

/// The permission the daemon checks for reinstalls. Owners and admins hold it as `*`; a subuser
/// holds it only when granted.
pub const PERMISSION_CONTROL_REINSTALL: &str = "control.reinstall";

/// PHP's `rawurlencode`: everything but letters, digits and `-_.~` is encoded.
const RAW_URL: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

pub fn rawurlencode(value: &str) -> String {
    utf8_percent_encode(value, RAW_URL).to_string()
}

/// Sends `signal` to the server's daemon and returns the server as stored afterwards.
pub async fn dispatch(server: &Server, signal: &str) -> laravel::Result<Result<Server, String>> {
    dispatch_with_options(server, signal, false).await
}

/// Sends `signal` to the server's daemon with optional reinstall flags and returns the server as
/// stored afterwards.
pub async fn dispatch_with_options(
    server: &Server,
    signal: &str,
    keep_files: bool,
) -> laravel::Result<Result<Server, String>> {
    if server.is_transferring() {
        return Ok(Err(
            "This server is being transferred to another node. Power actions are unavailable until the transfer completes."
                .to_owned(),
        ));
    }

    match daemon::server::power_with_options(server, signal, keep_files).await {
        Ok(()) => {}
        Err(DaemonError::NotConfigured) => {
            return Ok(Err("Power controls are not available for this server yet.".into()));
        }
        Err(DaemonError::InvalidUrl(message)) => return Ok(Err(message.to_owned())),
        Err(DaemonError::Other(error)) => return Err(error),
        Err(error @ DaemonError::Rejected(_)) => {
            return Ok(Err(error.message_or("The daemon rejected the power action.")));
        }
        Err(_) => return Ok(Err("Failed to contact the daemon for this server.".into())),
    }

    Ok(Ok(Server::find(server.id).await?.unwrap_or_else(|| server.clone())))
}

/// The permissions a websocket token carries: `["*"]` for full access, otherwise the granular
/// permissions the daemon knows, never legacy umbrella keys.
pub fn daemon_permissions(permissions: &[String]) -> Vec<String> {
    if permissions.iter().any(|permission| permission == "*") {
        return vec!["*".to_owned()];
    }

    let mut allowed: Vec<String> = Vec::new();
    for permission in permissions {
        let known = ServerUser::available_permissions().contains(&permission.as_str())
            || permission == PERMISSION_CONTROL_REINSTALL;
        if known && !allowed.contains(permission) {
            allowed.push(permission.clone());
        }
    }

    allowed
}

/// Signed credentials for the server's console websocket, valid for 15 minutes: the payload's
/// JSON in hex, a `.`, and its HMAC-SHA256 keyed with the node's callback token.
pub async fn issue_websocket_token(
    server: &Server,
    user_id: i64,
    permissions: &[String],
) -> laravel::Result<Result<Value, String>> {
    if server.is_transferring() {
        return Ok(Err(
            "The console is unavailable while this server is being transferred to another node.".to_owned(),
        ));
    }

    let daemon = match DaemonClient::for_server(server).await {
        Ok(daemon) => daemon,
        Err(DaemonError::Other(error)) => return Err(error),
        Err(DaemonError::InvalidUrl(message)) => return Ok(Err(message.to_owned())),
        Err(_) => return Ok(Err("The websocket is not available for this server yet.".to_owned())),
    };

    let version = Skyport::current().version().to_owned();
    let expires_at = laravel::now().timestamp().plus(15.minutes());
    let payload = json!({
        "daemon_uuid": daemon.daemon_uuid(),
        "exp": expires_at.as_second(),
        "panel_version": version,
        "permissions": daemon_permissions(permissions),
        "protocol_version": PROTOCOL_VERSION,
        "server_id": server.id,
        // skyportd records console commands and power actions against this user.
        "user_id": user_id,
    });
    let payload_hex = hex::encode(serde_json::to_string(&payload)?.replace('/', "\\/"));

    let mut mac = Hmac::<Sha256>::new_from_slice(daemon.token().as_bytes())
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    mac.update(payload_hex.as_bytes());
    let signature = hex::encode(mac.finalize().into_bytes());

    let socket = match daemon.websocket_url(&format!(
        "/api/daemon/servers/{}/ws?uuid={}&panel_version={}&protocol_version={}",
        server.id,
        rawurlencode(daemon.daemon_uuid()),
        rawurlencode(&version),
        PROTOCOL_VERSION,
    )) {
        Ok(socket) => socket,
        Err(error) => return Ok(Err(error.to_string())),
    };

    Ok(Ok(json!({
        "expires_at": iso8601(&expires_at),
        "socket": socket,
        "token": format!("{payload_hex}.{signature}"),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn websocket_permissions_follow_the_daemon_contract() {
        let strings = |values: &[&str]| values.iter().map(|value| (*value).to_owned()).collect::<Vec<_>>();
        assert_eq!(daemon_permissions(&strings(&["file.read", "*"])), ["*"]);
        assert_eq!(
            daemon_permissions(&strings(&[
                "power",
                "control.start",
                "control.start",
                "control.reinstall",
                "bogus"
            ])),
            ["control.start", "control.reinstall"]
        );
        assert!(daemon_permissions(&[]).is_empty());
        assert_eq!(rawurlencode("a b/c~d-e_f.g"), "a%20b%2Fc~d-e_f.g");
    }
}
