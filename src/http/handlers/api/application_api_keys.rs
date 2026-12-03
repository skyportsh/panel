//! The Application API's application keys (the PHP panel's `Api\V1\Application\ApiKeyController`).
//! Every admin's application keys are listed; a key creates children of itself and may only change
//! or delete keys inside its own delegation envelope. Client keys are out of reach.

use std::collections::HashMap;

use laravel::prelude::*;
use serde_json::json;

use super::key_delegation::{ensure_target_key_within_delegation_envelope, validate_delegated_key_envelope};
use super::requests::{self, StoreApiKey, UpdateApiKey};
use super::support::{
    Listing, collection_response, empty_response, error_response, forbidden, paginate_query, query_filled, query_param,
};
use super::{api_key_attributes, resource};
use crate::http::handlers::admin::php_boolean;
use crate::http::handlers::invalid;
use crate::models::{ApiKey, User};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::api_keys;

const ESCALATION: &str = "PrivilegeEscalationDenied";
const APPLICATION_ONLY: &str = "This endpoint only permits managing application API keys.";

/// A key with its owner (`user:id,name,email,is_admin`).
async fn with_owner(key: &ApiKey) -> laravel::Result<serde_json::Value> {
    let owner = User::find(key.user_id).await?;
    Ok(api_key_attributes(key, None, owner.as_ref()))
}

/// `GET /api/v1/application/api-keys`: every application key, newest first, with its owner;
/// filtered by `?user_id=`, `?active_only=` and `?search=` (name, identifier or owner email).
pub async fn index(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let mut query = ApiKey::query()
        .filter(ApiKey::r#type.eq(ApiKey::TYPE_APPLICATION))
        .order_by(ApiKey::id.desc());
    if let Some(user_id) = query_filled(&request, "user_id") {
        query = query.filter(ApiKey::user_id.eq(user_id.trim().parse::<i64>().unwrap_or(0)));
    }
    if php_boolean(query_param(&request, "active_only").as_deref()) {
        let now = laravel::now().timestamp();
        query =
            query.filter(ApiKey::revoked_at.is_null() & (ApiKey::expires_at.is_null() | ApiKey::expires_at.gt(now)));
    }
    if let Some(search) = query_filled(&request, "search") {
        query = query.filter(
            ApiKey::name.contains(&search)
                | ApiKey::identifier.contains(&search)
                | ApiKey::user.exists_where(User::email.contains(&search)),
        );
    }

    let page = paginate_query(query, &request).await?;
    let items = match &page {
        Listing::Offset(page) => page.items(),
        Listing::Cursor(page) => page.items(),
        Listing::Plain(items) => items.as_slice(),
    };
    let owner_ids: Vec<i64> = items.iter().map(|key| key.user_id).collect();
    let owners: HashMap<i64, User> = User::query()
        .filter(User::id.is_in(owner_ids))
        .get()
        .await?
        .into_iter()
        .map(|user| (user.id, user))
        .collect();

    Ok(collection_response(
        page,
        "api_key",
        |key| api_key_attributes(key, None, owners.get(&key.user_id)),
        None,
    ))
}

/// `POST /api/v1/application/api-keys`: a child of the calling key, for its owner, returning the
/// token once in `meta.secret_token`.
pub async fn store(auth: ApiAuth, mut request: Request) -> laravel::Result<Response> {
    requests::prepare(&mut request);
    let input: StoreApiKey = request.validate().await?;
    if let Some(denied) =
        validate_delegated_key_envelope(&auth.key, ApiKey::TYPE_APPLICATION, &input.attributes(), true)
    {
        return Ok(error_response(ESCALATION, StatusCode::FORBIDDEN, denied, None));
    }

    let (key, token) = match api_keys::create(
        &auth.user,
        ApiKey::TYPE_APPLICATION,
        input.into_new_key(Some(auth.key.id)),
    )
    .await?
    {
        Ok(created) => created,
        Err(message) => return Err(invalid("permissions", &message)),
    };

    Ok(resource(
        "api_key",
        with_owner(&key).await?,
        StatusCode::CREATED,
        Some(json!({ "secret_token": token })),
    ))
}

/// `GET /api/v1/application/api-keys/{apiKey}`: an application key; a Client key is `403`.
pub async fn show(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let key: ApiKey = request.model("apiKey").await?;
    if key.r#type != ApiKey::TYPE_APPLICATION {
        return Err(forbidden(APPLICATION_ONLY));
    }

    Ok(resource("api_key", with_owner(&key).await?, StatusCode::OK, None))
}

/// `PATCH /api/v1/application/api-keys/{apiKey}`: changes, revokes or restores an application key
/// no broader than the calling key, to settings inside the calling key's envelope.
pub async fn update(auth: ApiAuth, mut request: Request) -> laravel::Result<Response> {
    let key: ApiKey = request.model("apiKey").await?;
    ensure_target_key_within_delegation_envelope(&auth.key, &key, ApiKey::TYPE_APPLICATION)?;

    requests::prepare(&mut request);
    let input: UpdateApiKey = request.validate().await?;
    let changes = input.changes();
    if let Some(denied) = validate_delegated_key_envelope(&auth.key, ApiKey::TYPE_APPLICATION, &changes, false) {
        return Ok(error_response(ESCALATION, StatusCode::FORBIDDEN, denied, None));
    }

    let updated = match api_keys::update(&key, changes).await? {
        Ok(updated) => updated,
        Err(message) => return Err(invalid("permissions", &message)),
    };

    Ok(resource("api_key", with_owner(&updated).await?, StatusCode::OK, None))
}

/// `DELETE /api/v1/application/api-keys/{apiKey}`: deletes an application key no broader than the
/// calling key, with every key derived from it.
pub async fn destroy(auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let key: ApiKey = request.model("apiKey").await?;
    ensure_target_key_within_delegation_envelope(&auth.key, &key, ApiKey::TYPE_APPLICATION)?;
    api_keys::delete(&key).await?;

    Ok(empty_response())
}

/// `ids` of `bulkDestroy`.
#[laravel::input]
#[validate(anyone)]
pub struct BulkDestroyApiKeys {
    #[validate(required, min_items(1), max_items(100), each(required, exists(ApiKey::id)))]
    ids: Vec<i64>,
}

/// `DELETE /api/v1/application/api-keys/bulk`: deletes the listed keys, none unless every one is an
/// application key inside the calling key's envelope.
pub async fn bulk_destroy(auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: BulkDestroyApiKeys = request.validate().await?;
    let targets = ApiKey::query().filter(ApiKey::id.is_in(&input.ids)).get().await?;
    for target in &targets {
        ensure_target_key_within_delegation_envelope(&auth.key, target, ApiKey::TYPE_APPLICATION)?;
    }

    let count = api_keys::bulk_delete(&input.ids, None).await?;
    Ok(resource(
        "bulk_api_key_deletion",
        json!({ "deleted_count": count }),
        StatusCode::OK,
        None,
    ))
}
