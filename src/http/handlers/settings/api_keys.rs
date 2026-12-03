//! `/settings/api-keys` (`Settings\ApiKeysController`): the signed-in user's client API keys.

use laravel::auth::Auth;
use laravel::http::{Next, middleware};
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::routing::Params;
use laravel::session::Session;
use serde_json::json;

use crate::config::api::{Api, MAX_KEYS_PER_USER};
use crate::http::handlers::admin::api_keys::ApiKeyForm;
use crate::http::handlers::api::api_key_attributes;
use crate::http::handlers::invalid;
use crate::models::{ApiKey, Server, User};
use crate::services::api_key_management as management;
use crate::services::api_keys;
use crate::services::api_permission_registry;

const NEW_TOKEN_KEY: &str = "new_api_key_token";
const NEW_TOKEN_NAME_KEY: &str = "new_api_key_name";

/// Answers `404` unless `{apiKey}` is one of the user's own client keys, before the form is
/// decoded or validated (a82aaa2), so nobody learns about other users' keys from the errors.
#[middleware]
pub async fn ensure_own_client_key(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    let user = auth.user().await?;
    let id: Option<i64> = request.route("apiKey").and_then(|value| value.parse().ok());
    let key = match id {
        Some(id) => ApiKey::find(id).await?,
        None => None,
    };
    let own = key
        .zip(user)
        .is_some_and(|(key, user)| key.user_id == user.id && key.r#type == ApiKey::TYPE_CLIENT);
    if !own {
        laravel::abort!(404, "API key not found.");
    }

    Ok(next.run(request).await)
}

pub async fn index(user: Authenticated<User>, session: Session) -> laravel::Result<Response> {
    let keys: Vec<serde_json::Value> = ApiKey::query()
        .filter(ApiKey::user_id.eq(user.id))
        .filter(ApiKey::r#type.eq(ApiKey::TYPE_CLIENT))
        .order_by(ApiKey::created_at.desc())
        .order_by(ApiKey::id.desc())
        .get()
        .await?
        .iter()
        .map(|key| api_key_attributes(key, None, None))
        .collect();

    let accessible = if user.is_admin {
        None
    } else {
        Some(management::accessible_server_ids(user.id).await?)
    };
    let servers: Vec<serde_json::Value> = Server::query()
        .filter(accessible.map(|ids| Server::id.is_in(ids.into_iter().collect::<Vec<_>>())))
        .order_by(Server::name.asc())
        .get()
        .await?
        .iter()
        .map(|server| json!({ "id": server.id, "name": server.name, "status": server.status }))
        .collect();

    Ok(inertia::render(
        "settings/api-keys",
        props! {
            apiKeys => keys,
            permissionGroups => api_permission_registry::client_permission_groups(),
            availablePermissions => api_permission_registry::available_permissions_for_type(ApiKey::TYPE_CLIENT),
            accessibleServers => servers,
            rateLimitDefaults => json!({
                "default": Api::current().client_rate_limit,
                "max": Api::current().max_custom_rate_limit,
            }),
            newToken => session.get::<String>(NEW_TOKEN_KEY),
            newTokenName => session.get::<String>(NEW_TOKEN_NAME_KEY),
        },
    )
    .into_response())
}

pub async fn store(user: Authenticated<User>, Valid(input): Valid<ApiKeyForm>) -> laravel::Result<Redirect> {
    let existing = ApiKey::query()
        .filter(ApiKey::user_id.eq(user.id))
        .filter(ApiKey::r#type.eq(ApiKey::TYPE_CLIENT))
        .count()
        .await?;
    if existing >= MAX_KEYS_PER_USER.unsigned_abs() {
        return Err(invalid(
            "name",
            &format!(
                "You have reached the maximum limit of {} Client API keys.",
                MAX_KEYS_PER_USER
            ),
        ));
    }

    let changes = input.changes(true)?;
    management::validate(
        ApiKey::TYPE_CLIENT,
        &user,
        &changes,
        "You can only scope an API key to servers you have access to.",
    )
    .await?;
    let (key, token) = api_keys::create(&user, ApiKey::TYPE_CLIENT, changes.into())
        .await?
        .map_err(|message| invalid("permissions", &message))?;

    Ok(Redirect::back()
        .with(
            "success",
            "API key created. Copy your secret token now — it will not be shown again.",
        )
        .with(NEW_TOKEN_KEY, token)
        .with(NEW_TOKEN_NAME_KEY, key.name))
}

pub async fn update(
    user: Authenticated<User>,
    Params(id): Params<i64>,
    Valid(input): Valid<ApiKeyForm>,
) -> laravel::Result<Redirect> {
    let key = ApiKey::find_or_fail(id).await?;
    let changes = input.changes(false)?;
    management::validate(
        ApiKey::TYPE_CLIENT,
        &user,
        &changes,
        "You can only scope an API key to servers the key owner can access.",
    )
    .await?;
    api_keys::update(&key, changes)
        .await?
        .map_err(|message| invalid("permissions", &message))?;

    Ok(Redirect::back().with("success", "API key updated."))
}

pub async fn destroy(Params(id): Params<i64>) -> laravel::Result<Redirect> {
    let key = ApiKey::find_or_fail(id).await?;
    api_keys::delete(&key).await?;

    Ok(Redirect::back().with("success", "API key deleted."))
}
