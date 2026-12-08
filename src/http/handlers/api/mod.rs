//! The public API (`/api/v1`, the PHP panel's `App\Http\Controllers\Api\V1`) and its docs
//! (`ApiDocsController`). Responses follow the PHP `FormatsApiResponses` envelope: a resource is
//! `{"object": .., "attributes": ..}` and errors use the API's error body.

pub mod account;
pub mod account_api_keys;
pub mod application_activity;
pub mod application_api_keys;
pub mod application_cargo;
pub mod application_database_hosts;
pub mod application_locations;
pub mod application_nodes;
pub mod application_overview;
pub mod application_servers;
pub mod application_settings;
pub mod application_users;
pub mod client;
pub mod client_server_activity;
pub mod client_server_allocations;
pub mod client_server_backups;
pub mod client_server_databases;
pub mod client_server_files;
pub mod client_server_firewall;
pub mod client_server_interconnects;
pub mod client_server_settings;
pub mod client_server_users;
pub mod client_server_workflows;
pub mod client_servers;
pub mod docs;
pub mod key_delegation;
pub mod requests;
pub mod resources;
pub mod server_access;
pub mod server_resources;
pub mod support;

use laravel::prelude::*;
use serde_json::{Value, json};

use crate::models::UserActivity;
use crate::models::{ApiKey, User};
use crate::services::api_key_authentication::EffectiveKey;
use crate::support::time::iso8601_opt;

/// `{"object": .., "attributes": ..}` with a status and optional `meta`.
pub fn resource(object: &str, attributes: Value, status: StatusCode, meta: Option<Value>) -> Response {
    let mut payload = json!({ "object": object, "attributes": attributes });
    if let Some(meta) = meta {
        payload["meta"] = meta;
    }
    (status, Json(payload)).into_response()
}

/// `UserResource::transform`.
pub fn user_attributes(user: &User) -> Value {
    json!({
        "id": user.id,
        "name": user.name,
        "email": user.email,
        "is_admin": user.is_admin,
        "is_suspended": user.is_suspended(),
        "suspended_at": iso8601_opt(user.suspended_at.as_ref()),
        "email_verified_at": iso8601_opt(user.email_verified_at.as_ref()),
        "two_factor_enabled": user.two_factor_confirmed_at.is_some(),
        "created_at": iso8601_opt(user.created_at.as_ref()),
        "updated_at": iso8601_opt(user.updated_at.as_ref()),
    })
}

/// `ApiKeyResource::transform`. For the authenticated key, `effective` holds the permissions,
/// servers, expiry and rate limit its ancestors narrow it to, and `owner` adds the `user` object.
pub fn api_key_attributes(key: &ApiKey, effective: Option<&EffectiveKey>, owner: Option<&User>) -> Value {
    let mut key = key.clone();
    if let Some(effective) = effective {
        key.permissions = json!(effective.permissions);
        key.allowed_servers = effective.allowed_servers.as_ref().map(|servers| json!(servers));
        key.expires_at = effective.expires_at;
        key.rate_limit = effective.rate_limit;
    }
    let client = key.r#type == ApiKey::TYPE_CLIENT;
    let mut attributes = json!({
        "id": key.id,
        "type": key.r#type,
        "identifier": key.identifier,
        "masked_token": key.masked_token(),
        "name": key.name,
        "permissions": key.permission_list(),
        "allowed_ips": key.allowed_ips,
        "allowed_servers": if client { key.allowed_servers.clone() } else { None },
        "rate_limit": key.rate_limit,
        "is_active": key.is_active(),
        "is_expired": key.is_expired(),
        "is_revoked": key.is_revoked(),
        "expires_at": iso8601_opt(key.expires_at.as_ref()),
        "last_used_at": iso8601_opt(key.last_used_at.as_ref()),
        "last_used_ip": key.last_used_ip,
        "revoked_at": iso8601_opt(key.revoked_at.as_ref()),
        "created_at": iso8601_opt(key.created_at.as_ref()),
        "updated_at": iso8601_opt(key.updated_at.as_ref()),
    });
    if let Some(owner) = owner {
        attributes["user"] = json!({
            "id": owner.id,
            "name": owner.name,
            "email": owner.email,
            "is_admin": owner.is_admin,
        });
    }
    attributes
}

/// `ActivityResource::transform`. With `redact_admin_audit`, the context keys only admins see
/// (`admin_audit`, `target_user_id`, `account_matched`) are removed.
pub fn activity_attributes(activity: &UserActivity, redact_admin_audit: bool) -> Value {
    // PHP's `$activity->context ?? []` encodes as an empty list.
    let mut context = activity.context.clone().unwrap_or_else(|| json!([]));
    if redact_admin_audit && let Some(map) = context.as_object_mut() {
        for key in ["admin_audit", "target_user_id", "account_matched"] {
            map.remove(key);
        }
    }
    json!({
        "id": activity.id,
        "action": activity.action,
        "route_name": activity.route_name,
        "method": activity.method,
        "path": activity.path,
        "status_code": activity.status_code,
        "user_agent": activity.user_agent,
        "context": context,
        "created_at": iso8601_opt(activity.created_at.as_ref()),
    })
}
