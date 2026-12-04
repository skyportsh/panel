//! Who may do what on a server: owners and admins may do everything, subusers what their
//! `ServerUser` permissions allow. Ports the PHP panel's `AuthorizesServerAccess` (controllers)
//! and `AuthorizesClientServerRequest` (form requests, checked before validation).

use laravel::http::Request;

use crate::models::{Server, ServerUser, User};

/// The message PHP's controllers abort with when a subuser lacks a permission.
pub const PERMISSION_DENIED: &str = "You do not have permission to perform this action.";

/// The refusal for anyone but an admin while the server is suspended.
pub const SERVER_SUSPENDED: &str = "This server is suspended. Contact an administrator.";

/// Whether the server is closed to `user`: suspended servers are open to admins only.
pub fn is_closed_to(user: &User, server: &Server) -> bool {
    server.is_suspended() && !user.is_admin
}

/// The subuser row linking `user` to `server`.
pub async fn find_server_user(user: &User, server: &Server) -> laravel::Result<Option<ServerUser>> {
    ServerUser::first_where(ServerUser::server_id.eq(server.id) & ServerUser::user_id.eq(user.id)).await
}

/// Admins, and the owner while the server isn't suspended.
pub fn is_owner_or_admin(user: &User, server: &Server) -> bool {
    user.is_admin || (user.id == server.user_id && !server.is_suspended())
}

/// Whether `user` holds `permission` on `server` (owners and admins hold every permission).
pub async fn has_permission(user: &User, server: &Server, permission: &str) -> laravel::Result<bool> {
    if is_owner_or_admin(user, server) {
        return Ok(true);
    }
    if is_closed_to(user, server) {
        return Ok(false);
    }

    Ok(find_server_user(user, server)
        .await?
        .is_some_and(|subuser| subuser.has_permission(permission)))
}

/// The user's permissions on `server`: `["*"]` for owners and admins, the expanded granular
/// permissions for subusers, nothing for anyone else.
pub async fn permissions(user: &User, server: &Server) -> laravel::Result<Vec<String>> {
    if is_owner_or_admin(user, server) {
        return Ok(vec!["*".to_owned()]);
    }
    if is_closed_to(user, server) {
        return Ok(Vec::new());
    }

    Ok(find_server_user(user, server)
        .await?
        .map(|subuser| subuser.expanded_permissions())
        .unwrap_or_default())
}

/// PHP's `authorizeServerAccess`: owners and admins pass; others need a subuser row (`403`
/// without a message otherwise) and, when given, the permission (`403` with
/// [`PERMISSION_DENIED`]).
pub async fn authorize(user: &User, server: &Server, permission: Option<&str>) -> laravel::Result<()> {
    if is_owner_or_admin(user, server) {
        return Ok(());
    }
    if is_closed_to(user, server) {
        return Err(laravel::abort_with(403, SERVER_SUSPENDED));
    }

    let Some(subuser) = find_server_user(user, server).await? else {
        return Err(laravel::abort(403));
    };

    match permission {
        Some(permission) if !subuser.has_permission(permission) => Err(laravel::abort_with(403, PERMISSION_DENIED)),
        _ => Ok(()),
    }
}

/// PHP's `authorizeOwnerOrAdmin`: a `403` with `message` for anyone else.
pub fn authorize_owner_or_admin(user: &User, server: &Server, message: &str) -> laravel::Result<()> {
    if is_owner_or_admin(user, server) {
        Ok(())
    } else if is_closed_to(user, server) {
        Err(laravel::abort_with(403, SERVER_SUSPENDED))
    } else {
        Err(laravel::abort_with(403, message))
    }
}

/// The signed-in user and the `{server}` of the request, for form-request authorization.
async fn user_and_server(request: &Request) -> laravel::Result<Option<(User, Server)>> {
    let Some(user) = request.user::<User>().await? else {
        return Ok(None);
    };
    let Some(server_id) = request.route("server").and_then(|id| id.parse::<i64>().ok()) else {
        return Ok(None);
    };
    let Some(server) = Server::find(server_id).await? else {
        return Ok(None);
    };

    Ok(Some((user, server)))
}

/// PHP's `authorizeClientServerPermission`, run before validation: the user must own the
/// request's server, be an admin, or be a subuser holding `permission`.
pub async fn request_has_permission(request: &Request, permission: &str) -> laravel::Result<bool> {
    match user_and_server(request).await? {
        Some((user, server)) => has_permission(&user, &server, permission).await,
        None => Ok(false),
    }
}

/// PHP's `authorizeClientServerOwnerOrAdmin`, run before validation.
pub async fn request_is_owner_or_admin(request: &Request) -> laravel::Result<bool> {
    Ok(user_and_server(request)
        .await?
        .is_some_and(|(user, server)| is_owner_or_admin(&user, &server)))
}

/// Implements `ValidatesRequest` for a form-request input type so the request is authorized
/// before validation, as PHP's form requests do: `permission = "file.read"` needs that server
/// permission, `owner_or_admin` the server's owner or an admin.
#[macro_export]
macro_rules! authorize_server_request {
    ($input:ty, permission = $permission:expr) => {
        impl laravel::validation::ValidatesRequest for $input {
            async fn authorize(request: &laravel::http::Request) -> laravel::Result<bool> {
                $crate::services::server_access::request_has_permission(request, $permission).await
            }
        }
    };
    ($input:ty, owner_or_admin) => {
        impl laravel::validation::ValidatesRequest for $input {
            async fn authorize(request: &laravel::http::Request) -> laravel::Result<bool> {
                $crate::services::server_access::request_is_owner_or_admin(request).await
            }
        }
    };
}
