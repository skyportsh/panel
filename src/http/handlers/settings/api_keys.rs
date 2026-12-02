//! `/settings/api-keys` (`Settings\ApiKeysController`): the signed-in user's client API keys.

use laravel::auth::Auth;
use laravel::http::{Next, middleware};
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::routing::Params;
use laravel::session::Session;
use serde_json::json;

use crate::http::handlers::admin::api_keys::ApiKeyForm;
use crate::models::{ApiKey, Server, User};
use crate::services::api_key_management::{self as management};
use crate::services::api_permissions;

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
        .map(|key| management::resource(key, None))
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
            permissionGroups => api_permissions::client_permission_groups(),
            availablePermissions => api_permissions::available_permissions_for_type(ApiKey::TYPE_CLIENT),
            accessibleServers => servers,
            rateLimitDefaults => json!({
                "default": management::CLIENT_RATE_LIMIT,
                "max": management::MAX_RATE_LIMIT,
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
    if existing >= management::MAX_KEYS_PER_USER.unsigned_abs() {
        return Err(crate::http::handlers::invalid(
            "name",
            &format!(
                "You have reached the maximum limit of {} Client API keys.",
                management::MAX_KEYS_PER_USER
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
    let issued = management::create(&user, ApiKey::TYPE_CLIENT, changes).await?;

    Ok(Redirect::back()
        .with(
            "success",
            "API key created. Copy your secret token now — it will not be shown again.",
        )
        .with(NEW_TOKEN_KEY, issued.plain_text_token)
        .with(NEW_TOKEN_NAME_KEY, issued.key.name))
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
    management::update(key, changes).await?;

    Ok(Redirect::back().with("success", "API key updated."))
}

pub async fn destroy(Params(id): Params<i64>) -> laravel::Result<Redirect> {
    let key = ApiKey::find_or_fail(id).await?;
    management::delete(&key).await?;

    Ok(Redirect::back().with("success", "API key deleted."))
}
