//! The activity log: every non-GET request to a named route by a signed-in user becomes a
//! `user_activities` row, as the PHP panel's `RecordUserActivity` records it.

use laravel::auth::Auth;
use laravel::context;
use laravel::http::{Next, Request, Response, middleware};
use laravel::model::create;
use serde_json::{Map, Value, json};

use crate::models::{User, UserActivity};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::server_activity;

const ACTION_KEY: &str = "audit.action";
const CONTEXT_KEY: &str = "audit.context";

/// Lets a handler name the activity it performed and add details to its log entry (the PHP
/// panel's `AuditContext`).
pub struct AuditContext;

impl AuditContext {
    /// Merges `details` into the entry's context and, when given, replaces its action.
    pub fn put(details: Map<String, Value>, action: Option<&str>) {
        let mut merged: Map<String, Value> = context::get_hidden(CONTEXT_KEY).unwrap_or_default();
        merged.extend(details);
        context::add_hidden(CONTEXT_KEY, Value::Object(merged));
        if let Some(action) = action.filter(|action| !action.is_empty()) {
            context::add_hidden(ACTION_KEY, action.to_owned());
        }
    }

    fn pull() -> (Option<String>, Map<String, Value>) {
        let action = context::get_hidden(ACTION_KEY);
        let details = context::get_hidden(CONTEXT_KEY).unwrap_or_default();
        context::forget_hidden(ACTION_KEY);
        context::forget_hidden(CONTEXT_KEY);
        (action, details)
    }
}

const REDACTED_QUERY: [&str; 6] = [
    "token",
    "secret",
    "password",
    "current_password",
    "password_confirmation",
    "api_key",
];

#[middleware]
pub async fn record_user_activity(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    AuditContext::pull();

    let user_before = auth.user().await?;
    let impersonator_id: Option<Value> = request
        .session()
        .ok()
        .and_then(|session| session.get("impersonator_id"));
    let route_name = crate::routes::current_name(&request);
    let method = request.method().as_str().to_owned();
    let route_parameters: Map<String, Value> = request
        .current_route()
        .map(|route| {
            route
                .params()
                .iter()
                .map(|(key, value)| (key.clone(), Value::String(value.clone())))
                .collect()
        })
        .unwrap_or_default();
    let full_url = request.url();
    let scheme_and_host = full_url.strip_suffix(request.path()).unwrap_or(&full_url).to_owned();
    let raw_path = request.path().to_owned();
    let query: Map<String, Value> = url::form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes())
        .filter(|(key, _)| !REDACTED_QUERY.contains(&key.as_ref()))
        .map(|(key, value)| (key.into_owned(), Value::String(value.into_owned())))
        .collect();
    let referer = request.header("referer").map(str::to_owned);
    let user_agent = request.header("user-agent").map(str::to_owned);
    let ip = request.ip().to_canonical().to_string();

    let response = next.run(request).await;
    let (action_override, details) = AuditContext::pull();

    let Some(route_name) = route_name else {
        return Ok(response);
    };
    if method == "GET"
        || method == "HEAD"
        || ["debugbar.", "horizon.", "telescope."]
            .iter()
            .any(|p| route_name.starts_with(p))
    {
        return Ok(response);
    }

    // After stopping impersonation the admin is signed in again; record it against them.
    let user = if route_name == "admin.stop-impersonating" {
        auth.user().await?.or(user_before)
    } else {
        match user_before {
            Some(user) => Some(user),
            None => auth.user().await?,
        }
    };
    let Some(user) = user else { return Ok(response) };
    // The request may have deleted the account (PHP checks `$user->exists`).
    if User::find(user.id).await?.is_none() {
        return Ok(response);
    }

    let session_revoke = route_name == "sessions.destroy" || route_name == "api.v1.client.account.sessions.destroy";
    let path = if route_name == "api.v1.client.account.sessions.destroy" {
        "/api/v1/client/account/sessions/[redacted]".to_owned()
    } else if session_revoke {
        "/settings/sessions/[redacted]".to_owned()
    } else {
        raw_path
    };
    let route_parameters: Map<String, Value> = route_parameters
        .into_iter()
        .filter(|(key, _)| !(session_revoke && key == "session"))
        .collect();

    let server_id = server_activity::server_route(
        route_name,
        response.status().as_u16(),
        route_parameters.get("server").and_then(Value::as_str),
    );
    let action = action_override.unwrap_or_else(|| action_for(route_name));
    if let Some(server_id) = server_id {
        let mut properties = details.clone();
        properties.insert("description".to_owned(), Value::String(action.clone()));
        if let Some(impersonator_id) = &impersonator_id {
            properties.insert("impersonator_id".to_owned(), impersonator_id.clone());
        }
        server_activity::record(
            server_id,
            Some(user.id),
            route_name,
            Some(ip),
            Value::Object(properties),
        )
        .await?;
    }

    let mut entry = json!({
        "full_url": if session_revoke { format!("{scheme_and_host}{path}") } else { full_url },
        "query": query,
        "referer": referer,
        "route_parameters": route_parameters,
    });
    let object = entry.as_object_mut().expect("an object");
    if let Some(impersonator_id) = impersonator_id {
        object.insert("impersonator_id".to_owned(), impersonator_id);
    }
    object.extend(details);

    create!(UserActivity {
        user_id: user.id,
        action: action,
        route_name: route_name,
        method: method,
        path: path,
        status_code: i64::from(response.status().as_u16()),
        user_agent: user_agent,
        context: entry,
    })
    .await?;

    Ok(response)
}

/// `RecordUserActivity` on the API groups (`/api/v1/client`, `/api/v1/application`), after the
/// key is authenticated: every non-GET request to a named route is recorded against the key's
/// owner, with the key's ID, identifier and type in the context. Revoking a session through the
/// API records `/api/v1/client/account/sessions/[redacted]` instead of the session ID.
#[middleware]
pub async fn record_api_activity(request: Request, next: Next) -> laravel::Result<Response> {
    AuditContext::pull();

    let auth = request.extension::<ApiAuth>().cloned();
    let route_name = crate::routes::current_name(&request);
    let method = request.method().as_str().to_owned();
    let route_parameters: Vec<(String, String)> = request
        .current_route()
        .map(|route| route.params().iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let full_url = request.url();
    let scheme_and_host = full_url.strip_suffix(request.path()).unwrap_or(&full_url).to_owned();
    let raw_path = request.path().to_owned();
    let query: Map<String, Value> = url::form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes())
        .filter(|(key, _)| !REDACTED_QUERY.contains(&key.as_ref()))
        .map(|(key, value)| (key.into_owned(), Value::String(value.into_owned())))
        .collect();
    let referer = request.header("referer").map(str::to_owned);
    let user_agent = request.header("user-agent").map(str::to_owned);
    let ip = request.ip().to_canonical().to_string();

    let response = next.run(request).await;
    let (action_override, details) = AuditContext::pull();

    let (Some(route_name), Some(auth)) = (route_name, auth) else {
        return Ok(response);
    };
    if method == "GET" || method == "HEAD" {
        return Ok(response);
    }
    // The request may have deleted the account.
    if User::find(auth.user.id).await?.is_none() {
        return Ok(response);
    }

    let session_revoke = route_name == "api.v1.client.account.sessions.destroy";
    let path = if session_revoke {
        "/api/v1/client/account/sessions/[redacted]".to_owned()
    } else {
        raw_path
    };
    let route_parameters: Map<String, Value> = route_parameters
        .into_iter()
        .filter(|(key, _)| !(session_revoke && key == "session"))
        .map(|(key, value)| (key, Value::String(value)))
        .collect();
    let action = action_override.unwrap_or_else(|| action_for(route_name));
    if let Some(server_id) = server_activity::server_route(
        route_name,
        response.status().as_u16(),
        route_parameters.get("server").and_then(Value::as_str),
    ) {
        let mut properties = details.clone();
        properties.insert("description".to_owned(), Value::String(action.clone()));
        properties.insert("api_key_identifier".to_owned(), json!(auth.key.identifier));
        server_activity::record(
            server_id,
            Some(auth.user.id),
            route_name,
            Some(ip),
            Value::Object(properties),
        )
        .await?;
    }

    // PHP encodes an empty array as a list.
    let as_php_array = |map: Map<String, Value>| if map.is_empty() { json!([]) } else { Value::Object(map) };

    let mut entry = json!({
        "full_url": if session_revoke { format!("{scheme_and_host}{path}") } else { full_url },
        "query": as_php_array(query),
        "referer": referer,
        "route_parameters": as_php_array(route_parameters),
        "api_key_id": auth.key.id,
        "api_key_identifier": auth.key.identifier,
        "api_key_type": auth.key.kind,
    });
    entry.as_object_mut().expect("an object").extend(details);

    create!(UserActivity {
        user_id: auth.user.id,
        action: action,
        route_name: route_name,
        method: method,
        path: path,
        status_code: i64::from(response.status().as_u16()),
        user_agent: user_agent,
        context: entry,
    })
    .await?;

    Ok(response)
}

/// The activity log's description of a route, as the PHP panel words it.
pub fn action_for(route_name: &str) -> String {
    let known = match route_name {
        "login.store" => "Logged in",
        "logout" => "Logged out",
        "password.confirm.store" => "Confirmed password",
        "profile.update" => "Updated profile",
        "profile.destroy" => "Deleted account",
        "two-factor.confirm" => "Confirmed two-factor authentication",
        "two-factor.disable" => "Disabled two-factor authentication",
        "two-factor.enable" => "Enabled two-factor authentication",
        "two-factor.login.store" => "Completed two-factor login",
        "two-factor.regenerate-recovery-codes" => "Regenerated recovery codes",
        "user-password.update" => "Changed password",
        "sessions.destroy" => "Revoked session",
        "sessions.destroy-others" => "Revoked other sessions",
        "passkeys.store" => "Registered a passkey",
        "passkeys.destroy" => "Deleted a passkey",
        "ssh-keys.store" => "Added an SSH key",
        "ssh-keys.destroy" => "Deleted an SSH key",
        "api-keys.store" => "Created a Client API key",
        "api-keys.update" => "Updated a Client API key",
        "api-keys.destroy" => "Deleted a Client API key",
        "admin.api-keys.store" => "Created an Application API key",
        "admin.api-keys.update" => "Updated an API key",
        "admin.api-keys.destroy" => "Deleted an API key",
        "admin.api-keys.bulk-destroy" => "Bulk deleted API keys",
        "admin.users.store" => "Created a user",
        "admin.users.update" => "Updated a user",
        "admin.users.destroy" => "Deleted a user",
        "admin.users.bulk-destroy" => "Bulk deleted users",
        "admin.users.suspend" => "Suspended a user",
        "admin.users.unsuspend" => "Unsuspended a user",
        "admin.users.impersonate" => "Started impersonating a user",
        "admin.stop-impersonating" => "Stopped impersonating",
        "admin.servers.store" => "Created a server",
        "admin.servers.update" => "Updated a server",
        "admin.servers.update-startup" => "Updated server startup overrides",
        "admin.servers.transfer" => "Initiated server transfer",
        "admin.servers.transfer.cancel" => "Cancelled server transfer",
        "admin.servers.destroy" => "Deleted a server",
        "admin.servers.bulk-destroy" => "Bulk deleted servers",
        "admin.servers.reinstall" => "Reinstalled a server",
        "admin.servers.mounts.store" => "Attached a mount to a server",
        "admin.servers.mounts.destroy" => "Detached a mount from a server",
        "admin.mounts.store" => "Created a mount",
        "admin.mounts.update" => "Updated a mount",
        "admin.mounts.destroy" => "Deleted a mount",
        "admin.settings.backups.update" => "Updated backup storage settings",
        "admin.settings.backups.test" => "Tested backup storage",
        "admin.nodes.store" => "Created a node",
        "admin.nodes.update" => "Updated a node",
        "admin.nodes.destroy" => "Deleted a node",
        "admin.nodes.bulk-destroy" => "Bulk deleted nodes",
        "admin.nodes.configure-token" => "Generated node configuration token",
        "admin.nodes.allocations.store" => "Created node allocations",
        "admin.nodes.allocations.destroy" => "Deleted a node allocation",
        "admin.nodes.allocations.bulk-destroy" => "Bulk deleted node allocations",
        "admin.cargo.store" => "Created a cargo",
        "admin.cargo.update" => "Updated a cargo",
        "admin.cargo.destroy" => "Deleted a cargo",
        "admin.cargo.bulk-destroy" => "Bulk deleted cargo",
        "admin.cargo.import" => "Imported cargo",
        "admin.depot.install" => "Installed cargo from the depot",
        "admin.depot.destroy" => "Removed depot cargo",
        "admin.depot.refresh" => "Checked the depot for updates",
        "admin.depot.settings" => "Updated depot settings",
        "admin.depot.update" => "Updated a cargo from the depot",
        "admin.depot.update-all" => "Updated all cargo from the depot",
        "admin.locations.store" => "Created a location",
        "admin.locations.update" => "Updated a location",
        "admin.locations.destroy" => "Deleted a location",
        "admin.locations.bulk-destroy" => "Bulk deleted locations",
        "admin.databases.store" => "Created a database host",
        "admin.databases.update" => "Updated a database host",
        "admin.databases.test" => "Tested a database host connection",
        "admin.databases.destroy" => "Deleted a database host",
        "admin.databases.bulk-destroy" => "Bulk deleted database hosts",
        "admin.settings.update" => "Updated panel settings",
        "client.servers.users.store" => "Added server subuser",
        "client.servers.users.update" => "Updated server subuser permissions",
        "client.servers.users.destroy" => "Removed server subuser",
        "client.servers.power" => "Sent server power signal",
        "client.servers.settings.general.update" => "Updated server name",
        "client.servers.settings.startup.update" => "Updated server startup settings",
        "client.servers.backups.store" => "Created server backup",
        "client.servers.backups.restore" => "Restored server backup",
        "client.servers.backups.destroy" => "Deleted server backup",
        "client.servers.databases.store" => "Created server database",
        "client.servers.databases.rotate-password" => "Rotated server database password",
        "client.servers.databases.destroy" => "Deleted server database",
        "client.servers.allocations.store" => "Added server allocation",
        "client.servers.allocations.primary.update" => "Updated primary allocation",
        "client.servers.allocations.destroy" => "Released server allocation",
        "client.servers.firewall.store" => "Created firewall rule",
        "client.servers.firewall.destroy" => "Deleted firewall rule",
        "client.servers.workflows.store" => "Created server workflow",
        "client.servers.workflows.update" => "Updated server workflow",
        "client.servers.workflows.destroy" => "Deleted server workflow",
        "client.servers.interconnect.store" => "Created server interconnect",
        "client.servers.interconnect.join" => "Joined server interconnect",
        "client.servers.interconnect.leave" => "Left server interconnect",
        "client.servers.interconnect.add-server" => "Added server to interconnect",
        "client.servers.interconnect.remove-server" => "Removed server from interconnect",
        "client.servers.interconnect.destroy" => "Deleted server interconnect",
        "client.servers.files.contents.update" => "Updated server file contents",
        "client.servers.files.store" => "Created server file",
        "client.servers.files.directories.store" => "Created server folder",
        "client.servers.files.destroy" => "Deleted server files",
        "client.servers.files.rename" => "Renamed server file",
        "client.servers.files.move" => "Moved server files",
        "client.servers.files.copy" => "Copied server files",
        "client.servers.files.permissions.update" => "Updated server file permissions",
        "client.servers.files.archive" => "Archived server files",
        "client.servers.files.extract" => "Extracted server archive",
        "client.servers.files.upload" => "Uploaded server file",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }

    // Str::title() after replacing `.`, `-` and `_` with spaces.
    route_name
        .replace(['.', '-', '_'], " ")
        .split(' ')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn unknown_routes_are_titled() {
        assert_eq!(super::action_for("logout"), "Logged out");
        assert_eq!(
            super::action_for("api.v1.client.servers.power_signal"),
            "Api V1 Client Servers Power Signal"
        );
    }
}
