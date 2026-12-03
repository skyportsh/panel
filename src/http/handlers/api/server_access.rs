//! Server access for the Client API (the PHP panel's `Api\V1\Concerns\AuthorizesApiServerAccess`
//! over `Client\Concerns\AuthorizesServerAccess`, whose user half is
//! [`crate::services::server_access`]): a request reaches a server only when the key's
//! server scope, the key's permissions and the user's own access (owner, admin, or subuser
//! permission) all allow it.
//!
//! Call these at the top of a handler, before validating the body, so a caller probing a server
//! it can't reach gets a `403` and never learns what the input should look like. A missing server
//! is a `404` from route model binding (`server: Server`) before any of this runs.

use crate::models::{ApiKey, Server, ServerUser};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::api_permission_registry;
use crate::services::server_access::{self, is_owner_or_admin};

use super::support::forbidden;

pub const KEY_NOT_SCOPED: &str = "This API key is not authorized to access this server.";
pub const USER_LACKS_PERMISSION: &str = server_access::PERMISSION_DENIED;
pub const OWNER_OR_ADMIN_ONLY: &str = "Only the server owner or an administrator can perform this action.";

/// The key's message for a permission it doesn't hold.
pub fn key_lacks_permission(permission: &str) -> String {
    format!("This API key lacks the required permission ({permission}).")
}

/// The key's half of every check: the server is in its scope and it holds `permission`.
fn authorize_key(auth: &ApiAuth, server: &Server, permission: &str) -> laravel::Result<()> {
    if !auth.key.allows_server(server.id) {
        return Err(forbidden(KEY_NOT_SCOPED));
    }
    if !auth.key.has_permission(permission) {
        return Err(forbidden(key_lacks_permission(permission)));
    }

    Ok(())
}

/// `authorizeApiServerAccess`: the key reaches the server and holds `permission`, and the user may
/// use it. `server.read` only needs the user to have any access to the server; other permissions
/// need the subuser to hold them too.
pub async fn authorize_server_access(auth: &ApiAuth, server: &Server, permission: &str) -> laravel::Result<()> {
    authorize_key(auth, server, permission)?;
    let user_permission = (permission != "server.read").then_some(permission);

    server_access::authorize(&auth.user, server, user_permission).await
}

/// `authorizeApiServerOwnerOrAdmin`: the key reaches the server and holds `permission`, and the
/// user owns the server or is an admin. `message` replaces the default denial message.
pub fn authorize_server_owner_or_admin(
    auth: &ApiAuth,
    server: &Server,
    permission: &str,
    message: Option<&str>,
) -> laravel::Result<()> {
    authorize_key(auth, server, permission)?;
    if !is_owner_or_admin(&auth.user, server) {
        return Err(forbidden(message.unwrap_or(OWNER_OR_ADMIN_ONLY)));
    }

    Ok(())
}

/// `hasEffectiveServerPermission`: whether both the key and the user allow `permission`.
pub async fn has_effective_server_permission(
    auth: &ApiAuth,
    server: &Server,
    permission: &str,
) -> laravel::Result<bool> {
    if !auth.key.allows_server(server.id) || !auth.key.has_permission(permission) {
        return Ok(false);
    }

    server_access::has_permission(&auth.user, server, permission).await
}

/// `effectiveServerPermissions`: what the request may do on the server, the user's permissions
/// intersected with the key's. `["*"]` only when both are unrestricted; an owner or admin with a
/// narrower key gets the key's granular server permissions (`control.reinstall` included).
pub async fn effective_server_permissions(auth: &ApiAuth, server: &Server) -> laravel::Result<Vec<String>> {
    if !auth.key.allows_server(server.id) {
        return Ok(Vec::new());
    }

    let user_permissions = server_access::permissions(&auth.user, server).await?;
    let key_permissions =
        api_permission_registry::expand_granted_permissions(ApiKey::TYPE_CLIENT, &auth.key.permissions);

    if user_permissions == ["*"] {
        if auth.key.permissions.iter().any(|permission| permission == "*") {
            return Ok(vec!["*".to_owned()]);
        }
        return Ok(key_permissions
            .into_iter()
            .filter(|permission| {
                permission == "control.reinstall" || ServerUser::available_permissions().contains(&permission.as_str())
            })
            .collect());
    }

    Ok(user_permissions
        .into_iter()
        .filter(|permission| key_permissions.contains(permission))
        .collect())
}

/// A form request's `authorizeClientServerPermission`, run before validation: the key and the user
/// hold `permission` on the server, or a `403` "This action is unauthorized.".
pub async fn authorize_form_permission(auth: &ApiAuth, server: &Server, permission: &str) -> laravel::Result<()> {
    if has_effective_server_permission(auth, server, permission).await? {
        Ok(())
    } else {
        Err(forbidden(super::client_servers::UNAUTHORIZED_ACTION))
    }
}

/// A form request's `authorizeClientServerOwnerOrAdmin`, run before validation: the user owns the
/// server or is an admin, and the key reaches the server and holds `permission`, or a `403`
/// "This action is unauthorized.".
pub fn authorize_form_owner_or_admin(auth: &ApiAuth, server: &Server, permission: &str) -> laravel::Result<()> {
    if is_owner_or_admin(&auth.user, server) && auth.key.allows_server(server.id) && auth.key.has_permission(permission)
    {
        Ok(())
    } else {
        Err(forbidden(super::client_servers::UNAUTHORIZED_ACTION))
    }
}
