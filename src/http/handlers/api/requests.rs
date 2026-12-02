//! The API key forms (the PHP panel's `Requests\ApiKeys\StoreApiKeyRequest` and
//! `UpdateApiKeyRequest`), shared by the Client account endpoints and the Application API.
//!
//! Their `authorize` lets everyone through: the handlers authorize first (key permission,
//! ownership, delegation envelope) and only then call [`prepare`] and `request.validate()`, so a
//! caller who may not touch a key gets its `403`/`404`, never a `422`.

use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil;
use laravel::validation::{Field, InputValue, Rule, RuleError, Rules, Sometimes, ValidatesRequest, ValidationRule};
use serde_json::Value;

// `max_items` takes literals: 50 is `MAX_ALLOWED_IPS`, 250 is `MAX_ALLOWED_SERVERS`.
use crate::config::api::Api;
use crate::models::{ApiKey, Server, ServerUser, User};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::api_keys::{ApiKeyChanges, NewApiKey};
use crate::services::api_permission_registry;
use crate::support::ip_cidr;

/// `prepareForValidation`: an `allowed_ips` string becomes the list of its comma or whitespace
/// separated entries (`null` when it has none), and blank `expires_at` / `rate_limit` become
/// `null`.
pub fn prepare(request: &mut Request) {
    request.transform_input(|input| {
        if let Some(Value::String(raw)) = input.get("allowed_ips") {
            let ips: Vec<Value> = raw
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(str::trim)
                .filter(|ip| !ip.is_empty())
                .map(|ip| Value::String(ip.to_owned()))
                .collect();
            let value = if ips.is_empty() { Value::Null } else { Value::Array(ips) };
            input.insert("allowed_ips".to_owned(), value);
        }
        for field in ["expires_at", "rate_limit"] {
            if input.get(field).and_then(Value::as_str) == Some("") {
                input.insert(field.to_owned(), Value::Null);
            }
        }
    });
}

/// A date as PHP's `date` rule and `Carbon::parse` read the formats clients send: RFC 3339 /
/// ISO 8601 with an offset, or a date and time (`2026-01-02 03:04:05`, `2026-01-02T03:04:05`) or a
/// date alone, both in UTC.
pub fn parse_date(value: &str) -> Option<Timestamp> {
    let value = value.trim();
    if let Ok(timestamp) = value.parse::<Timestamp>() {
        return Some(timestamp);
    }
    let utc = laravel::time::tz::TimeZone::UTC;
    if let Ok(datetime) = value.parse::<civil::DateTime>() {
        return utc.to_timestamp(datetime).ok();
    }
    value
        .parse::<civil::Date>()
        .ok()
        .and_then(|date| utc.to_timestamp(date.at(0, 0, 0, 0)).ok())
}

/// `date` and `after:now`.
pub struct FutureDate;

impl ValidationRule for FutureDate {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let Some(timestamp) = field.value.and_then(InputValue::as_str).and_then(parse_date) else {
            return Err(field.reject("The :attribute field must be a valid date."));
        };
        if timestamp <= laravel::now().timestamp() {
            return Err(field.reject("The :attribute field must be a date after now."));
        }
        Ok(())
    }
}

/// `ValidIpOrCidr`.
pub struct ValidIpOrCidr;

impl ValidationRule for ValidIpOrCidr {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match field.value.and_then(InputValue::as_str) {
            Some(value) if ip_cidr::is_valid(value) => Ok(()),
            _ => Err(field.reject("The :attribute must be a valid IPv4, IPv6, or CIDR address.")),
        }
    }
}

/// The `after` hook: a non-admin owner may only scope a Client key to servers they own or are a
/// subuser of.
struct AccessibleServers {
    owner_id: i64,
    message: &'static str,
}

impl ValidationRule for AccessibleServers {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let Some(items) = field.value.and_then(InputValue::as_array) else {
            return Ok(());
        };
        let mut ids: Vec<i64> = items
            .iter()
            .map(|item| match item {
                InputValue::Number(number) => number.as_i64().unwrap_or(0),
                InputValue::String(text) => text.trim().parse().unwrap_or(0),
                _ => 0,
            })
            .collect();
        ids.sort_unstable();
        ids.dedup();

        let subuser_servers: Vec<i64> = ServerUser::query()
            .filter(ServerUser::user_id.eq(self.owner_id) & ServerUser::server_id.is_in(&ids))
            .get()
            .await?
            .into_iter()
            .map(|subuser| subuser.server_id)
            .collect();
        let accessible = Server::query()
            .filter(Server::id.is_in(&ids) & (Server::user_id.eq(self.owner_id) | Server::id.is_in(&subuser_servers)))
            .count()
            .await?;

        if accessible as usize != ids.len() {
            return Err(field.reject(self.message));
        }
        Ok(())
    }
}

/// The rules that depend on the key's type and owner, added to the declared ones.
fn typed_rules(rules: Rules, kind: &str, owner: Option<&User>, owner_message: &'static str) -> Rules {
    let mut rules = rules
        .each_value(
            "permissions",
            [Rule::one_of(
                api_permission_registry::allowed_input_permissions_for_type(kind),
            )],
        )
        .field("rate_limit", [Rule::max_value(Api::current().max_custom_rate_limit)]);
    if kind == ApiKey::TYPE_CLIENT
        && let Some(owner) = owner.filter(|owner| !owner.is_admin)
    {
        rules = rules.field(
            "allowed_servers",
            [Rule::custom(AccessibleServers {
                owner_id: owner.id,
                message: owner_message,
            })],
        );
    }
    rules
}

/// `StoreApiKeyRequest`.
#[laravel::input]
pub struct StoreApiKey {
    #[validate(required, min_length(1), max_length(120))]
    pub name: String,
    #[validate(required, min_items(1))]
    pub permissions: Vec<String>,
    #[validate(min_items(1), max_items(50), each(required, ValidIpOrCidr))]
    pub allowed_ips: Option<Vec<String>>,
    #[validate(min_items(1), max_items(250), each(required, exists(Server::id)))]
    pub allowed_servers: Option<Vec<i64>>,
    #[validate(min_value(1))]
    pub rate_limit: Option<i64>,
    #[validate(FutureDate)]
    pub expires_at: Option<String>,
}

impl ValidatesRequest for StoreApiKey {
    async fn authorize(_request: &Request) -> laravel::Result<bool> {
        Ok(true)
    }

    /// The type is the authenticating key's (`client` on the Client API, `application` on the
    /// Application API), and the owner is the key's user.
    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let auth = request.extension::<ApiAuth>();
        let kind = auth.map_or(ApiKey::TYPE_CLIENT, |auth| auth.key.kind.as_str());
        Ok(typed_rules(
            rules,
            kind,
            auth.map(|auth| &auth.user),
            "You can only scope an API key to servers you have access to.",
        ))
    }
}

impl StoreApiKey {
    /// The settings as the delegation checks read them; on create every setting counts as sent.
    pub fn attributes(&self) -> ApiKeyChanges {
        ApiKeyChanges {
            name: Some(self.name.clone()),
            permissions: Some(self.permissions.clone()),
            allowed_ips: Some(self.allowed_ips.clone()),
            allowed_servers: Some(self.allowed_servers.clone()),
            rate_limit: Some(self.rate_limit),
            expires_at: Some(self.expires_at.as_deref().and_then(parse_date)),
            revoked: None,
        }
    }

    /// The key to issue, below `parent_id` when an API key creates it.
    pub fn into_new_key(self, parent_id: Option<i64>) -> NewApiKey {
        let expires_at = self.expires_at.as_deref().and_then(parse_date);
        NewApiKey {
            name: self.name,
            permissions: self.permissions,
            parent_id,
            allowed_ips: self.allowed_ips,
            allowed_servers: self.allowed_servers,
            rate_limit: self.rate_limit,
            expires_at,
        }
    }
}

/// `UpdateApiKeyRequest`: every field may be left out, which keeps the key's setting.
#[laravel::input]
pub struct UpdateApiKey {
    #[validate(required, min_length(1), max_length(120))]
    pub name: Sometimes<String>,
    #[validate(required, min_items(1))]
    pub permissions: Sometimes<Vec<String>>,
    #[validate(min_items(1), max_items(50), each(required, ValidIpOrCidr))]
    pub allowed_ips: Sometimes<Option<Vec<String>>>,
    #[validate(min_items(1), max_items(250), each(required, exists(Server::id)))]
    pub allowed_servers: Sometimes<Option<Vec<i64>>>,
    #[validate(min_value(1))]
    pub rate_limit: Sometimes<Option<i64>>,
    #[validate(FutureDate)]
    pub expires_at: Sometimes<Option<String>>,
    pub revoked: Sometimes<bool>,
}

impl ValidatesRequest for UpdateApiKey {
    async fn authorize(_request: &Request) -> laravel::Result<bool> {
        Ok(true)
    }

    /// The type and owner are the target key's (the `{apiKey}` route parameter).
    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let key: ApiKey = request.model("apiKey").await?;
        let owner = User::find(key.user_id).await?;
        Ok(typed_rules(
            rules,
            &key.r#type,
            owner.as_ref(),
            "You can only scope an API key to servers the key owner can access.",
        ))
    }
}

fn sent<T: Clone>(field: &Sometimes<T>) -> Option<T> {
    field.present().cloned()
}

impl UpdateApiKey {
    /// The settings the request sent.
    pub fn changes(&self) -> ApiKeyChanges {
        ApiKeyChanges {
            name: sent(&self.name),
            permissions: sent(&self.permissions),
            allowed_ips: sent(&self.allowed_ips),
            allowed_servers: sent(&self.allowed_servers),
            rate_limit: sent(&self.rate_limit),
            expires_at: sent(&self.expires_at).map(|expires_at| expires_at.as_deref().and_then(parse_date)),
            revoked: sent(&self.revoked),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates_parse_in_the_formats_clients_send() {
        let expected: laravel::time::Timestamp = "2030-01-02T03:04:05Z".parse().unwrap();
        assert_eq!(super::parse_date("2030-01-02T03:04:05+00:00"), Some(expected));
        assert_eq!(super::parse_date("2030-01-02T05:04:05+02:00"), Some(expected));
        assert_eq!(super::parse_date("2030-01-02 03:04:05"), Some(expected));
        assert_eq!(super::parse_date("2030-01-02T03:04:05"), Some(expected));
        assert_eq!(
            super::parse_date("2030-01-02"),
            Some("2030-01-02T00:00:00Z".parse().unwrap())
        );
        assert_eq!(super::parse_date("tomorrow-ish"), None);
    }
}
