//! The Client API's account endpoints (the PHP panel's `Api\V1\Client\PermissionController` and
//! `AccountController@show`).

use laravel::prelude::*;
use serde_json::json;

use super::{api_key_attributes, resource, user_attributes};
use crate::models::ApiKey;
use crate::services::api_key_authentication::ApiAuth;
use crate::services::api_permission_registry;

/// `GET /api/v1/client/permissions`: the Client permission matrix.
pub async fn permissions(_auth: ApiAuth) -> Response {
    resource(
        "permission_matrix",
        json!({
            "client": {
                "groups": api_permission_registry::client_permission_groups(),
                "available": api_permission_registry::available_permissions_for_type(ApiKey::TYPE_CLIENT),
                "wildcards": api_permission_registry::wildcard_tokens_for_type(ApiKey::TYPE_CLIENT),
            },
        }),
        StatusCode::OK,
        None,
    )
}

/// `GET /api/v1/client/account`: the key's owner and the key as it authenticated.
pub async fn account(auth: ApiAuth) -> laravel::Result<Response> {
    let key = ApiKey::find_or_fail(auth.key.id).await?;
    let mut attributes = user_attributes(&auth.user);
    attributes["api_key"] = api_key_attributes(&key, Some(&auth.key), Some(&auth.user));

    Ok(resource("account", attributes, StatusCode::OK, None))
}
