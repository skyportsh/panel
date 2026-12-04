//! The Client API's servers: the list, one server, console websocket credentials and power
//! signals (the PHP panel's `Api\V1\Client\ServerController`).

use std::collections::HashMap;

use laravel::prelude::*;
use laravel::validation::{Field, InputValue, RuleError, ValidationRule};
use serde_json::{Map, Value, json};

use super::resource;
use super::server_access::{authorize_server_access, effective_server_permissions, has_effective_server_permission};
use super::server_resources::{SERVER_INCLUDES, ServerRelations, client_server_attributes};
use super::support::{Listing, collection_response, error_response, paginate_query, query_filled, requested_includes};
use crate::http::middleware::AuditContext;
use crate::models::{Server, ServerUser};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::server_power;
use crate::support::server_power_state;

/// The message of a form request whose `authorize` refuses (PHP's `AuthorizationException`).
pub const UNAUTHORIZED_ACTION: &str = "This action is unauthorized.";

/// `ServerUser::permissionForPowerSignal`.
pub fn permission_for_power_signal(signal: &str) -> Option<&'static str> {
    match signal {
        server_power_state::START => Some("control.start"),
        server_power_state::STOP => Some("control.stop"),
        server_power_state::RESTART => Some("control.restart"),
        server_power_state::KILL => Some("control.kill"),
        _ => None,
    }
}

/// PHP's `$request->integer($name)` of a query value: its leading integer, or 0.
fn query_integer(value: &str) -> i64 {
    let digits: String = value
        .trim_start()
        .chars()
        .enumerate()
        .take_while(|(index, character)| character.is_ascii_digit() || (*index == 0 && matches!(character, '-' | '+')))
        .map(|(_, character)| character)
        .collect();
    digits.parse().unwrap_or(0)
}

/// The servers of a listing.
fn listing_items(listing: &Listing<Server>) -> &[Server] {
    match listing {
        Listing::Offset(page) => page.items(),
        Listing::Cursor(page) => page.items(),
        Listing::Plain(items) => items,
    }
}

/// `GET /api/v1/client/servers`: the servers the user owns or is a subuser of (every server for
/// an admin asking `?scope=all`), within the key's server scope, filtered by `?status=`,
/// `?node_id=` and `?search=` (name), oldest first.
pub async fn index(auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let user = &auth.user;
    let show_all = user.is_admin && query_filled(&request, "scope").as_deref() == Some("all");
    let includes = requested_includes(&request, &SERVER_INCLUDES);

    let mut query = Server::query();
    if !show_all {
        let shared: Vec<i64> = ServerUser::query()
            .filter(ServerUser::user_id.eq(user.id))
            .get()
            .await?
            .into_iter()
            .map(|subuser| subuser.server_id)
            .collect();
        query = query.filter(Server::user_id.eq(user.id) | Server::id.is_in(shared));
    }
    if let Some(allowed) = &auth.key.allowed_servers {
        let allowed = if allowed.is_empty() { vec![-1] } else { allowed.clone() };
        query = query.filter(Server::id.is_in(allowed));
    }
    if let Some(status) = query_filled(&request, "status") {
        query = query.filter(Server::status.eq(status));
    }
    if let Some(node_id) = query_filled(&request, "node_id") {
        query = query.filter(Server::node_id.eq(query_integer(&node_id)));
    }
    if let Some(search) = query_filled(&request, "search") {
        query = query.filter(Server::name.contains(&search));
    }

    let page = paginate_query(query.order_by(Server::id.asc()), &request).await?;
    let servers = listing_items(&page);
    let relations = ServerRelations::load(servers, &includes).await?;
    let mut permissions: HashMap<i64, Vec<String>> = HashMap::new();
    for server in servers {
        permissions.insert(server.id, effective_server_permissions(&auth, server).await?);
    }

    Ok(collection_response(
        page,
        "server",
        |server| {
            client_server_attributes(
                server,
                Some(user.id),
                permissions.get(&server.id).map(Vec::as_slice),
                &relations,
            )
        },
        None,
    ))
}

/// `GET /api/v1/client/servers/{server}`.
pub async fn show(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "server.read").await?;

    let includes = requested_includes(&request, &SERVER_INCLUDES);
    let relations = ServerRelations::load(std::slice::from_ref(&server), &includes).await?;
    let permissions = effective_server_permissions(&auth, &server).await?;

    Ok(resource(
        "server",
        client_server_attributes(&server, Some(auth.user.id), Some(&permissions), &relations),
        StatusCode::OK,
        None,
    ))
}

/// `GET /api/v1/client/servers/{server}/websocket`: signed credentials for the console websocket,
/// carrying the request's effective permissions.
pub async fn websocket(auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "control.console").await?;
    let permissions = effective_server_permissions(&auth, &server).await?;

    Ok(
        match server_power::issue_websocket_token(&server, auth.user.id, &permissions).await? {
            Ok(credentials) => resource("websocket_credentials", credentials, StatusCode::OK, None),
            Err(message) => error_response("DaemonUnavailable", StatusCode::UNPROCESSABLE_ENTITY, &message, None),
        },
    )
}

/// A string power signal, one of `ServerPowerState::actions()`.
struct PowerSignal;

impl ValidationRule for PowerSignal {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match field.value {
            None | Some(InputValue::Null) => Ok(()),
            Some(value) => match value.as_str() {
                Some(signal) if server_power_state::ACTIONS.contains(&signal) => Ok(()),
                Some(_) => Err(field.reject("The selected :attribute is invalid.")),
                None => Err(field.reject("The :attribute field must be a string.")),
            },
        }
    }
}

/// `StoreServerPowerRequest`, authorized by [`authorize_power`] before it's validated.
#[laravel::input]
#[validate(anyone)]
pub struct StoreServerPower {
    #[validate(required, PowerSignal)]
    signal: Value,
}

/// The raw `signal` of the body, before validation.
#[laravel::input]
struct PowerSignalInput {
    signal: Option<Value>,
}

/// Whether the key and the user hold `permission` on the server (a form request's
/// `authorizeClientServerPermission`).
pub async fn may(auth: &ApiAuth, server: &Server, permission: &str) -> laravel::Result<bool> {
    has_effective_server_permission(auth, server, permission).await
}

/// `authorizeClientServerOwnerOrAdmin('control.reinstall')`.
fn may_reinstall(auth: &ApiAuth, server: &Server) -> bool {
    (auth.user.is_admin || auth.user.id == server.user_id)
        && auth.key.allows_server(server.id)
        && auth.key.has_permission("control.reinstall")
}

/// `StoreServerPowerRequest::authorize`: a reinstall needs the owner or an admin, a known signal
/// its permission, and anything else (an invalid signal) any power permission, so a caller who
/// can't use the server gets a `403` and never a `422`.
async fn authorize_power(auth: &ApiAuth, server: &Server, signal: Option<&Value>) -> laravel::Result<bool> {
    let signal = signal.and_then(Value::as_str);
    if signal == Some(server_power_state::REINSTALL) {
        return Ok(may_reinstall(auth, server));
    }
    if let Some(permission) = signal.and_then(permission_for_power_signal) {
        return may(auth, server, permission).await;
    }
    for permission in ["control.start", "control.stop", "control.restart", "control.kill"] {
        if may(auth, server, permission).await? {
            return Ok(true);
        }
    }

    Ok(may_reinstall(auth, server))
}

/// `POST /api/v1/client/servers/{server}/power`: sends `signal` to the daemon. A reinstall is
/// only for the server's owner or an admin.
pub async fn power(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    let raw: PowerSignalInput = request.parse().unwrap_or(PowerSignalInput { signal: None });
    if !authorize_power(&auth, &server, raw.signal.as_ref()).await? {
        return Err(laravel::abort_with(403, UNAUTHORIZED_ACTION));
    }
    let input: StoreServerPower = request.validate().await?;
    let signal = input.signal.as_str().unwrap_or_default().to_owned();

    let mut details = Map::new();
    details.insert("server_id".into(), json!(server.id));
    details.insert("server_name".into(), json!(server.name));
    details.insert("signal".into(), json!(signal));
    AuditContext::put(details, None);

    let server = match server_power::dispatch(&server, &signal).await? {
        Ok(server) => {
            if signal == server_power_state::REINSTALL {
                crate::services::server_events::record(
                    server.id,
                    crate::services::server_events::KIND_REINSTALL_REQUESTED,
                    Some("Through the API."),
                    Some(auth.user.id),
                )
                .await?;
            }
            server
        }
        Err(message) => {
            return Ok(error_response(
                "DaemonPowerError",
                StatusCode::UNPROCESSABLE_ENTITY,
                &message,
                None,
            ));
        }
    };

    Ok(resource(
        "power_action",
        json!({
            "ok": true,
            "server": {
                "id": server.id,
                "status": server.status,
                "allowed_actions": server_power_state::map_for(&server.status),
            },
        }),
        StatusCode::OK,
        None,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_integers_as_php_does() {
        assert_eq!(query_integer("12"), 12);
        assert_eq!(query_integer(" 7abc"), 7);
        assert_eq!(query_integer("-3"), -3);
        assert_eq!(query_integer("abc"), 0);
    }

    #[test]
    fn maps_power_signals_to_permissions() {
        assert_eq!(permission_for_power_signal("start"), Some("control.start"));
        assert_eq!(permission_for_power_signal("stop"), Some("control.stop"));
        assert_eq!(permission_for_power_signal("restart"), Some("control.restart"));
        assert_eq!(permission_for_power_signal("kill"), Some("control.kill"));
        assert_eq!(permission_for_power_signal("reinstall"), None);
    }
}
