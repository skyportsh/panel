//! `/admin/api-keys` (`Admin\ApiKeysController`): every user's API keys, and the application keys
//! admins issue for themselves.

use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::routing::Params;
use laravel::session::Session;
use laravel::validation::Sometimes;
use serde_json::{Value, json};

use super::{counted, search_term, success};
use crate::config::api::Api;
use crate::http::handlers::api::api_key_attributes;
use crate::http::handlers::invalid;
use crate::models::{ApiKey, User};
use crate::services::api_key_management as management;
use crate::services::api_keys::{self, ApiKeyChanges};
use crate::services::api_permission_registry;

const NEW_TOKEN_KEY: &str = "new_admin_api_key_token";
const NEW_TOKEN_NAME_KEY: &str = "new_admin_api_key_name";

/// The fields of `StoreApiKeyRequest`/`UpdateApiKeyRequest`, shared with the account page. Each is
/// optional here; what a create requires and how values are checked is [`ApiKeyForm::changes`]
/// and [`management::validate`]. `allowed_ips`, `rate_limit` and `expires_at` arrive as the panel's
/// text inputs (blank meaning none) or as JSON values.
#[laravel::input]
#[validate(authenticated)]
pub struct ApiKeyForm {
    pub name: Sometimes<Option<String>>,
    pub permissions: Sometimes<Option<Vec<String>>>,
    pub allowed_ips: Sometimes<Option<Value>>,
    pub allowed_servers: Sometimes<Option<Vec<i64>>>,
    pub rate_limit: Sometimes<Option<Value>>,
    pub expires_at: Sometimes<Option<String>>,
    pub revoked: Sometimes<bool>,
}

impl ApiKeyForm {
    /// The changes the form asks for; `creating` requires a name and permissions.
    pub fn changes(&self, creating: bool) -> laravel::Result<ApiKeyChanges> {
        changes(
            creating,
            &self.name,
            &self.permissions,
            &self.allowed_ips,
            &self.allowed_servers,
            &self.rate_limit,
            &self.expires_at,
            &self.revoked,
        )
    }
}

/// Turns the submitted fields into [`ApiKeyChanges`], with Laravel's messages for missing or
/// mistyped values.
#[expect(clippy::too_many_arguments, reason = "one argument per form field")]
fn changes(
    creating: bool,
    name: &Sometimes<Option<String>>,
    permissions: &Sometimes<Option<Vec<String>>>,
    allowed_ips: &Sometimes<Option<Value>>,
    allowed_servers: &Sometimes<Option<Vec<i64>>>,
    rate_limit: &Sometimes<Option<Value>>,
    expires_at: &Sometimes<Option<String>>,
    revoked: &Sometimes<bool>,
) -> laravel::Result<ApiKeyChanges> {
    let mut errors = laravel::validation::InvalidInput::new();
    let mut changes = ApiKeyChanges::default();

    match name {
        Sometimes::Present(Some(name)) => changes.name = Some(name.clone()),
        Sometimes::Present(None) => {
            errors.add("name", "The name field is required.");
        }
        Sometimes::Missing if creating => {
            errors.add("name", "The name field is required.");
        }
        Sometimes::Missing => {}
    }
    match permissions {
        Sometimes::Present(Some(permissions)) if !permissions.is_empty() => {
            changes.permissions = Some(permissions.clone());
        }
        Sometimes::Present(_) => {
            errors.add("permissions", "The permissions field is required.");
        }
        Sometimes::Missing if creating => {
            errors.add("permissions", "The permissions field is required.");
        }
        Sometimes::Missing => {}
    }
    if let Sometimes::Present(value) = allowed_ips {
        changes.allowed_ips = Some(management::parse_allowed_ips(value.as_ref()));
    }
    if let Sometimes::Present(servers) = allowed_servers {
        changes.allowed_servers = Some(servers.clone());
    }
    if let Sometimes::Present(value) = rate_limit {
        let parsed = match value {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
            Some(Value::String(text)) => text.trim().parse::<i64>().map(Some).map_err(|_| ()),
            Some(Value::Number(number)) => number.as_i64().map(Some).ok_or(()),
            Some(_) => Err(()),
        };
        match parsed {
            Ok(limit) => changes.rate_limit = Some(limit),
            Err(()) => {
                errors.add("rate_limit", "The rate limit field must be an integer.");
            }
        }
    }
    if let Sometimes::Present(value) = expires_at {
        match value.as_deref().map(str::trim) {
            None | Some("") => changes.expires_at = Some(None),
            Some(text) => match management::parse_expires_at(text) {
                Some(timestamp) => changes.expires_at = Some(Some(timestamp)),
                None => {
                    errors.add("expires_at", "The expires at field must be a valid date.");
                }
            },
        }
    }
    if let Sometimes::Present(revoked) = revoked {
        changes.revoked = Some(*revoked);
    }

    if errors.is_empty() {
        Ok(changes)
    } else {
        Err(errors.into())
    }
}

#[laravel::query]
pub struct ApiKeyFilters {
    search: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

pub async fn index(session: Session, Query(filters): Query<ApiKeyFilters>) -> laravel::Result<Response> {
    let search = search_term(filters.search.as_ref());
    let kind = filters.kind.clone().unwrap_or_default();
    let kind_filter = [ApiKey::TYPE_CLIENT, ApiKey::TYPE_APPLICATION]
        .contains(&kind.as_str())
        .then(|| ApiKey::r#type.eq(kind.clone()));

    let page = ApiKey::query()
        .filter(kind_filter)
        .filter(search.map(|term| {
            ApiKey::name.contains(term)
                | ApiKey::identifier.contains(term)
                | ApiKey::user.exists_where(User::name.contains(term) | User::email.contains(term))
        }))
        .order_by(ApiKey::created_at.desc())
        .order_by(ApiKey::id.desc())
        .paginate(10)
        .await?
        .with_query_string();

    let owner_ids: Vec<i64> = page.items().iter().map(|key| key.user_id).collect();
    let owners = User::query().filter(User::id.is_in(owner_ids)).get().await?;
    let api_keys = page.map(|key: ApiKey| -> Value {
        let owner = owners.iter().find(|owner| owner.id == key.user_id);
        api_key_attributes(&key, None, owner)
    });

    Ok(inertia::render(
        "admin/api-keys",
        props! {
            apiKeys => api_keys,
            filters => json!({ "search": filters.search.clone().unwrap_or_default(), "type": kind }),
            permissionGroups => api_permission_registry::application_permission_groups(),
            availablePermissions => api_permission_registry::available_permissions_for_type(ApiKey::TYPE_APPLICATION),
            clientPermissionGroups => api_permission_registry::client_permission_groups(),
            rateLimitDefaults => json!({
                "default": Api::current().application_rate_limit,
                "max": Api::current().max_custom_rate_limit,
            }),
            newToken => session.get::<String>(NEW_TOKEN_KEY),
            newTokenName => session.get::<String>(NEW_TOKEN_NAME_KEY),
        },
    )
    .into_response())
}

/// Issues an application key for the signed-in admin.
pub async fn store(admin: Authenticated<User>, Valid(input): Valid<ApiKeyForm>) -> laravel::Result<Redirect> {
    let changes = input.changes(true)?;
    management::validate(ApiKey::TYPE_APPLICATION, &admin, &changes, "").await?;
    let (key, token) = api_keys::create(&admin, ApiKey::TYPE_APPLICATION, changes.into())
        .await?
        .map_err(|message| invalid("permissions", &message))?;

    Ok(
        success("Application API key created. Copy your secret token now — it will not be shown again.")
            .with(NEW_TOKEN_KEY, token)
            .with(NEW_TOKEN_NAME_KEY, key.name),
    )
}

/// Updates any user's key, including revoking it.
pub async fn update(Params(id): Params<i64>, Valid(input): Valid<ApiKeyForm>) -> laravel::Result<Redirect> {
    let key = ApiKey::find_or_fail(id).await?;
    let owner = User::find_or_fail(key.user_id).await?;
    let changes = input.changes(false)?;
    management::validate(
        &key.r#type,
        &owner,
        &changes,
        "You can only scope an API key to servers the key owner can access.",
    )
    .await?;
    api_keys::update(&key, changes)
        .await?
        .map_err(|message| invalid("permissions", &message))?;

    Ok(success("API key updated."))
}

pub async fn destroy(Params(id): Params<i64>) -> laravel::Result<Redirect> {
    let key = ApiKey::find_or_fail(id).await?;
    api_keys::delete(&key).await?;

    Ok(success("API key deleted."))
}

#[laravel::input]
#[validate(authenticated)]
pub struct BulkDestroyApiKeys {
    #[validate(required, min_items(1), each(exists(ApiKey::id)))]
    ids: Vec<i64>,
}

pub async fn bulk_destroy(Valid(input): Valid<BulkDestroyApiKeys>) -> laravel::Result<Redirect> {
    let deleted = api_keys::bulk_delete(&input.ids, None).await?;
    let count = usize::try_from(deleted).unwrap_or(usize::MAX);

    Ok(success(format!("{} deleted.", counted(count, "API key", "API keys"))))
}
