//! The console page, power signals, websocket credentials and the transfer status poll
//! (`ServerConsoleController`, `ServerPowerController`, `ServerWebsocketController`,
//! `ServerTransferStatusController`).

use laravel::auth::Authenticated;
use laravel::http::Request;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::validation::ValidatesRequest;
use serde_json::{Map, Value, json};

use crate::http::middleware::AuditContext;
use crate::models::{Allocation, Cargo, Node, Server, ServerUser, User};
use crate::services::server_configuration::node_online;
use crate::services::{server_access, server_power};
use crate::support::server_power_state::{self, REINSTALL};

pub async fn show(user: Authenticated<User>, server: Server) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("control.console")).await?;

    let allocation = match server.allocation_id {
        Some(id) => Allocation::find(id).await?,
        None => None,
    };
    let cargo = Cargo::find_or_fail(server.cargo_id).await?;
    let node = Node::find_or_fail(server.node_id).await?;

    Ok(inertia::render(
        "server/console",
        props! {
            server => json!({
                "allocation": allocation.map(|allocation| json!({
                    "bind_ip": allocation.bind_ip,
                    "ip_alias": allocation.ip_alias,
                    "port": allocation.port,
                })),
                "allowed_actions": server_power_state::map_for(&server.status),
                "cargo": { "id": cargo.id, "name": cargo.name },
                "cpu_limit": server.cpu_limit,
                "disk_mib": server.disk_mib,
                "id": server.id,
                "last_error": server.last_error,
                "memory_mib": server.memory_mib,
                "name": server.name,
                "node": { "id": node.id, "name": node.name, "online": node_online(&node) },
                "status": server.status,
            }),
        },
    )
    .into_response())
}

/// The raw `signal`, whatever its type, for authorization before validation.
#[laravel::input]
struct SignalOnly {
    #[serde(default)]
    signal: Option<Value>,
}

#[laravel::input]
pub struct StorePower {
    #[validate(required, one_of("start", "stop", "restart", "kill", "reinstall"))]
    signal: String,
}

impl ValidatesRequest for StorePower {
    /// Before validation: a reinstall needs the owner or an admin, a known signal its permission,
    /// anything else any power permission (so validation can explain the bad signal).
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        let signal = request
            .parse::<SignalOnly>()
            .ok()
            .and_then(|input| input.signal)
            .and_then(|signal| signal.as_str().map(str::to_owned));

        if signal.as_deref() == Some(REINSTALL) {
            return server_access::request_is_owner_or_admin(request).await;
        }
        if let Some(permission) = signal.as_deref().and_then(ServerUser::permission_for_power_signal) {
            return server_access::request_has_permission(request, permission).await;
        }
        for permission in ["control.start", "control.stop", "control.restart", "control.kill"] {
            if server_access::request_has_permission(request, permission).await? {
                return Ok(true);
            }
        }

        server_access::request_is_owner_or_admin(request).await
    }
}

pub async fn power(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<StorePower>,
) -> laravel::Result<Response> {
    if input.signal == REINSTALL {
        server_access::authorize_owner_or_admin(
            &user,
            &server,
            "Only the server owner or an administrator can reinstall a server.",
        )?;
    } else {
        let Some(permission) = ServerUser::permission_for_power_signal(&input.signal) else {
            return Err(laravel::abort_with(403, "Unknown power signal."));
        };
        server_access::authorize(&user, &server, Some(permission)).await?;
    }

    let mut details = Map::new();
    details.insert("server_id".into(), json!(server.id));
    details.insert("server_name".into(), json!(server.name));
    details.insert("signal".into(), json!(input.signal));
    AuditContext::put(details, None);

    match server_power::dispatch(&server, &input.signal).await? {
        Ok(server) => {
            if input.signal == REINSTALL {
                crate::services::server_events::record(
                    server.id,
                    crate::services::server_events::KIND_REINSTALL_REQUESTED,
                    None,
                    Some(user.id),
                )
                .await?;
            }
            Ok(Json(json!({
                "ok": true,
                "server": {
                    "allowed_actions": server_power_state::map_for(&server.status),
                    "id": server.id,
                    "status": server.status,
                },
            }))
            .into_response())
        }
        Err(message) => Ok(unprocessable(&message)),
    }
}

pub async fn websocket(user: Authenticated<User>, server: Server) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("control.console")).await?;
    let permissions = server_access::permissions(&user, &server).await?;

    match server_power::issue_websocket_token(&server, user.id, &permissions).await? {
        Ok(payload) => Ok(Json(json!({ "data": payload })).into_response()),
        Err(message) => Ok(unprocessable(&message)),
    }
}

/// The lightweight status locked server pages poll during a transfer.
pub async fn transfer(user: Authenticated<User>, server: Server) -> laravel::Result<Json<Value>> {
    server_access::authorize(&user, &server, None).await?;
    let state = server.transfer_lock_state().await?;

    Ok(Json(json!({ "transferring": state.is_some(), "transfer": state })))
}

/// A `422` JSON response with a message, as PHP's controllers return for service errors.
pub fn unprocessable(message: &str) -> Response {
    (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "message": message }))).into_response()
}
