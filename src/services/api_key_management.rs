//! The web panel's API key forms (`Settings\ApiKeysController` and `Admin\ApiKeysController`): the
//! checks of `StoreApiKeyRequest`/`UpdateApiKeyRequest` and how the panel's text inputs are read.
//! Issuing, updating and deleting keys is [`api_keys`](super::api_keys), shared with the API.

use std::collections::BTreeSet;

use laravel::time::Timestamp;
use laravel::validation::InvalidInput;
use serde_json::Value;

use crate::config::api::{Api, MAX_ALLOWED_IPS, MAX_ALLOWED_SERVERS};
use crate::models::{ApiKey, Server, ServerUser, User};
use crate::services::api_keys::ApiKeyChanges;
use crate::services::api_permission_registry;
use crate::support::ip_cidr;

/// The `allowed_ips` input: a list, or (from the panel's form) a string separated by commas or
/// whitespace, where a blank string means no restriction.
pub fn parse_allowed_ips(value: Option<&Value>) -> Option<Vec<String>> {
    match value? {
        Value::String(text) => {
            let ips: Vec<String> = text
                .split(|character: char| character == ',' || character.is_whitespace())
                .map(str::trim)
                .filter(|ip| !ip.is_empty())
                .map(str::to_owned)
                .collect();
            (!ips.is_empty()).then_some(ips)
        }
        Value::Array(items) => Some(
            items
                .iter()
                .map(|item| match item {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .collect(),
        ),
        _ => None,
    }
}

/// `expires_at` as the panel sends it (`2026-12-31T12:00` from a `datetime-local` field), an
/// RFC 3339 timestamp, or a date, read in UTC. `None` when it isn't a date.
pub fn parse_expires_at(value: &str) -> Option<Timestamp> {
    let value = value.trim();
    if let Ok(timestamp) = value.parse::<Timestamp>() {
        return Some(timestamp);
    }
    let utc = laravel::time::tz::TimeZone::UTC;
    if let Ok(datetime) = value.replace(' ', "T").parse::<laravel::time::civil::DateTime>() {
        return datetime.to_zoned_datetime(utc).ok().map(|zoned| zoned.timestamp());
    }
    if let Ok(date) = value.parse::<laravel::time::civil::Date>() {
        return date.to_zoned_datetime(utc).ok().map(|zoned| zoned.timestamp());
    }
    None
}

fn attribute(field: &str) -> String {
    field.replace('_', " ")
}

/// The form requests' checks of `changes` for a key of `kind` owned by `owner`: known permissions,
/// valid IPs, existing servers the owner can reach (unless an admin), a rate limit in range and an
/// expiry in the future. Each failure is keyed like Laravel's (`permissions.2`, `allowed_ips`).
pub async fn validate(kind: &str, owner: &User, changes: &ApiKeyChanges, scope_message: &str) -> laravel::Result<()> {
    let mut errors = InvalidInput::new();

    if let Some(name) = &changes.name {
        if name.trim().is_empty() {
            errors.add("name", "The name field is required.");
        } else if name.chars().count() > 120 {
            errors.add("name", "The name field must not be greater than 120 characters.");
        }
    }

    if let Some(permissions) = &changes.permissions {
        if permissions.is_empty() {
            errors.add("permissions", "The permissions field is required.");
        }
        let allowed = api_permission_registry::allowed_input_permissions_for_type(kind);
        for (index, permission) in permissions.iter().enumerate() {
            if !allowed.contains(permission) {
                errors.add(
                    format!("permissions.{index}"),
                    format!("The selected permissions.{index} is invalid."),
                );
            }
        }
    }

    if let Some(Some(ips)) = &changes.allowed_ips {
        if ips.len() > MAX_ALLOWED_IPS {
            errors.add(
                "allowed_ips",
                format!(
                    "The {} field must not have more than {MAX_ALLOWED_IPS} items.",
                    attribute("allowed_ips")
                ),
            );
        }
        for (index, ip) in ips.iter().enumerate() {
            if !ip_cidr::is_valid(ip) {
                errors.add(
                    format!("allowed_ips.{index}"),
                    format!("The allowed_ips.{index} must be a valid IPv4, IPv6, or CIDR address."),
                );
            }
        }
    }

    if let Some(Some(servers)) = &changes.allowed_servers {
        if servers.is_empty() {
            errors.add(
                "allowed_servers",
                "The allowed servers field must have at least 1 items.",
            );
        } else if servers.len() > MAX_ALLOWED_SERVERS {
            errors.add(
                "allowed_servers",
                format!("The allowed servers field must not have more than {MAX_ALLOWED_SERVERS} items."),
            );
        }
        let existing: BTreeSet<i64> = Server::query()
            .filter(Server::id.is_in(servers))
            .pluck(Server::id)
            .await?
            .into_iter()
            .collect();
        let mut all_exist = true;
        for (index, id) in servers.iter().enumerate() {
            if !existing.contains(id) {
                all_exist = false;
                errors.add(
                    format!("allowed_servers.{index}"),
                    format!("The selected allowed_servers.{index} is invalid."),
                );
            }
        }
        if all_exist && kind == ApiKey::TYPE_CLIENT && !owner.is_admin {
            let requested: BTreeSet<i64> = servers.iter().copied().collect();
            let accessible = accessible_server_ids(owner.id).await?;
            if !requested.is_subset(&accessible) {
                errors.add("allowed_servers", scope_message);
            }
        }
    }

    let max_rate_limit = Api::current().max_custom_rate_limit;
    if let Some(Some(rate_limit)) = changes.rate_limit {
        if rate_limit < 1 {
            errors.add("rate_limit", "The rate limit field must be at least 1.");
        } else if rate_limit > max_rate_limit {
            errors.add(
                "rate_limit",
                format!("The rate limit field must not be greater than {max_rate_limit}."),
            );
        }
    }

    if let Some(Some(expires_at)) = changes.expires_at
        && expires_at <= laravel::now().timestamp()
    {
        errors.add("expires_at", "The expires at field must be a date after now.");
    }

    if errors.is_empty() { Ok(()) } else { Err(errors.into()) }
}

/// The servers a user owns or is a subuser of.
pub async fn accessible_server_ids(user_id: i64) -> laravel::Result<BTreeSet<i64>> {
    let mut ids: BTreeSet<i64> = Server::query()
        .filter(Server::user_id.eq(user_id))
        .pluck(Server::id)
        .await?
        .into_iter()
        .collect();
    ids.extend(
        ServerUser::query()
            .filter(ServerUser::user_id.eq(user_id))
            .pluck(ServerUser::server_id)
            .await?,
    );
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn allowed_ips_come_from_lists_or_text() {
        assert_eq!(
            parse_allowed_ips(Some(&json!("10.0.0.1, 10.0.0.2\n10.0.0.3"))),
            Some(vec![
                "10.0.0.1".to_owned(),
                "10.0.0.2".to_owned(),
                "10.0.0.3".to_owned()
            ])
        );
        assert_eq!(parse_allowed_ips(Some(&json!("  "))), None);
        assert_eq!(
            parse_allowed_ips(Some(&json!(["::1", 5]))),
            Some(vec!["::1".to_owned(), "5".to_owned()])
        );
        assert_eq!(parse_allowed_ips(Some(&json!(null))), None);
        assert_eq!(parse_allowed_ips(None), None);
    }

    #[test]
    fn expiry_dates_parse_like_php() {
        assert!(parse_expires_at("2030-01-02T03:04").is_some());
        assert!(parse_expires_at("2030-01-02 03:04:05").is_some());
        assert!(parse_expires_at("2030-01-02").is_some());
        assert!(parse_expires_at("2030-01-02T03:04:05Z").is_some());
        assert!(parse_expires_at("soon").is_none());
    }
}
