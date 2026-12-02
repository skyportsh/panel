//! The Client API's personal API keys (the PHP panel's `Api\V1\Client\AccountApiKeyController`).
//! A key manages its owner's Client keys, and only within its own envelope: a key it creates
//! becomes its child, and it can't change or delete a broader key.

use laravel::prelude::*;

use super::key_delegation::{ensure_target_key_within_delegation_envelope, validate_delegated_key_envelope};
use super::requests::{self, StoreApiKey, UpdateApiKey};
use super::support::{collection_response, empty_response, error_response, not_found, paginate_query, query_filled};
use super::{api_key_attributes, resource};
use crate::config::api::MAX_KEYS_PER_USER;
use crate::http::handlers::invalid;
use crate::models::ApiKey;
use crate::services::api_key_authentication::ApiAuth;
use crate::services::api_keys;

const PRIVILEGE_ESCALATION: &str = "PrivilegeEscalationDenied";

/// `ensureOwnedClientKey`: the `{apiKey}` route parameter, when it's one of the user's Client keys.
async fn owned_client_key(auth: &ApiAuth, request: &Request) -> laravel::Result<ApiKey> {
    let key: ApiKey = request.model("apiKey").await?;
    if key.user_id != auth.user.id || key.r#type != ApiKey::TYPE_CLIENT {
        return Err(not_found("API key not found."));
    }
    Ok(key)
}

/// `GET /api/v1/client/account/api-keys`: the user's Client keys, newest first, filtered by
/// `?search=` (name or identifier).
pub async fn index(auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let mut query = ApiKey::query()
        .filter(ApiKey::user_id.eq(auth.user.id) & ApiKey::r#type.eq(ApiKey::TYPE_CLIENT))
        .order_by(ApiKey::id.desc());
    if let Some(search) = query_filled(&request, "search") {
        query = query.filter(ApiKey::name.contains(&search) | ApiKey::identifier.contains(&search));
    }

    let page = paginate_query(query, &request).await?;
    Ok(collection_response(
        page,
        "api_key",
        |key| api_key_attributes(key, None, None),
        None,
    ))
}

/// `POST /api/v1/client/account/api-keys`: issues a child of the calling key, returning its token
/// once in `meta.secret_token`.
pub async fn store(auth: ApiAuth, mut request: Request) -> laravel::Result<Response> {
    requests::prepare(&mut request);
    let input: StoreApiKey = request.validate().await?;

    let owned = ApiKey::query()
        .filter(ApiKey::user_id.eq(auth.user.id) & ApiKey::r#type.eq(ApiKey::TYPE_CLIENT))
        .count()
        .await?;
    if owned as i64 >= MAX_KEYS_PER_USER {
        return Ok(error_response(
            "ApiKeyLimitReached",
            StatusCode::UNPROCESSABLE_ENTITY,
            &format!("You have reached the maximum limit of {MAX_KEYS_PER_USER} Client API keys."),
            None,
        ));
    }

    if let Some(denied) = validate_delegated_key_envelope(&auth.key, ApiKey::TYPE_CLIENT, &input.attributes(), true) {
        return Ok(error_response(
            PRIVILEGE_ESCALATION,
            StatusCode::FORBIDDEN,
            denied,
            None,
        ));
    }

    let (key, token) =
        match api_keys::create(&auth.user, ApiKey::TYPE_CLIENT, input.into_new_key(Some(auth.key.id))).await? {
            Ok(created) => created,
            Err(message) => return Err(invalid("permissions", &message)),
        };

    Ok(resource(
        "api_key",
        api_key_attributes(&key, None, None),
        StatusCode::CREATED,
        Some(serde_json::json!({ "secret_token": token })),
    ))
}

/// `GET /api/v1/client/account/api-keys/{apiKey}`.
pub async fn show(auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let key = owned_client_key(&auth, &request).await?;

    Ok(resource(
        "api_key",
        api_key_attributes(&key, None, None),
        StatusCode::OK,
        None,
    ))
}

/// `PATCH /api/v1/client/account/api-keys/{apiKey}`: changes, revokes or restores one of the
/// user's keys no broader than the calling key, to settings inside the calling key's envelope.
pub async fn update(auth: ApiAuth, mut request: Request) -> laravel::Result<Response> {
    let key = owned_client_key(&auth, &request).await?;
    ensure_target_key_within_delegation_envelope(&auth.key, &key, ApiKey::TYPE_CLIENT)?;

    requests::prepare(&mut request);
    let input: UpdateApiKey = request.validate().await?;
    let changes = input.changes();
    if let Some(denied) = validate_delegated_key_envelope(&auth.key, ApiKey::TYPE_CLIENT, &changes, false) {
        return Ok(error_response(
            PRIVILEGE_ESCALATION,
            StatusCode::FORBIDDEN,
            denied,
            None,
        ));
    }

    let updated = match api_keys::update(&key, changes).await? {
        Ok(updated) => updated,
        Err(message) => return Err(invalid("permissions", &message)),
    };

    Ok(resource(
        "api_key",
        api_key_attributes(&updated, None, None),
        StatusCode::OK,
        None,
    ))
}

/// `DELETE /api/v1/client/account/api-keys/{apiKey}`: deletes one of the user's keys no broader
/// than the calling key, with every key derived from it.
pub async fn destroy(auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let key = owned_client_key(&auth, &request).await?;
    ensure_target_key_within_delegation_envelope(&auth.key, &key, ApiKey::TYPE_CLIENT)?;
    api_keys::delete(&key).await?;

    Ok(empty_response())
}
