//! Issuing and managing API keys from the web panel: the PHP panel's `ApiKeyService` (`create`,
//! `update`, `delete`, `bulkDelete`), the checks of its `StoreApiKeyRequest`/`UpdateApiKeyRequest`
//! and `ApiKeyResource::transform`. Cache flushing lives in [`api_keys`](super::api_keys).

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr};

use laravel::db;
use laravel::model::{create, update};
use laravel::time::Timestamp;
use laravel::validation::InvalidInput;
use serde_json::{Value, json};

use crate::models::{ApiKey, Server, ServerUser, User};
use crate::services::{api_keys, api_permissions};
use crate::support::hashing::sha256_hex;
use crate::support::random::alphanumeric;
use crate::support::time::iso8601_opt;

/// `api.limits.max_allowed_ips`.
pub const MAX_ALLOWED_IPS: usize = 50;
/// `api.limits.max_allowed_servers`.
pub const MAX_ALLOWED_SERVERS: usize = 250;
/// `api.rate_limits.max_custom`.
pub const MAX_RATE_LIMIT: i64 = 2000;
/// `api.rate_limits.client`.
pub const CLIENT_RATE_LIMIT: i64 = 120;
/// `api.rate_limits.application`.
pub const APPLICATION_RATE_LIMIT: i64 = 300;
/// `api.limits.max_keys_per_user`.
pub const MAX_KEYS_PER_USER: i64 = 50;

/// The fields a create or update sets; `None` leaves a field out (only an update may).
#[derive(Debug, Clone, Default)]
pub struct KeyChanges {
    pub name: Option<String>,
    pub permissions: Option<Vec<String>>,
    pub allowed_ips: Option<Option<Vec<String>>>,
    pub allowed_servers: Option<Option<Vec<i64>>>,
    pub rate_limit: Option<Option<i64>>,
    pub expires_at: Option<Option<Timestamp>>,
    pub revoked: Option<bool>,
}

/// A freshly issued key and the token, which is shown once.
#[derive(Debug)]
pub struct IssuedKey {
    pub key: ApiKey,
    pub plain_text_token: String,
}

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

/// PHP's `ValidIpOrCidr::isValid`: an IPv4/IPv6 address or a CIDR range of one, at most 49
/// characters, without whitespace.
pub fn is_valid_ip_or_cidr(value: &str) -> bool {
    if value.is_empty() || value.len() > 49 || value.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((address, prefix)) = value.split_once('/') else {
        return parse_ip(value).is_some();
    };
    let canonical = prefix == "0"
        || (!prefix.is_empty()
            && prefix.len() <= 3
            && !prefix.starts_with('0')
            && prefix.bytes().all(|byte| byte.is_ascii_digit()));
    if !canonical {
        return false;
    }
    let prefix: u32 = prefix.parse().unwrap_or(u32::MAX);

    match parse_ip(address) {
        Some(IpAddr::V4(_)) => prefix <= 32,
        Some(IpAddr::V6(_)) => prefix <= 128,
        None => false,
    }
}

/// PHP's `FILTER_VALIDATE_IP`: dotted IPv4 without leading zeros, or IPv6 (without a zone).
fn parse_ip(value: &str) -> Option<IpAddr> {
    if let Ok(address) = value.parse::<Ipv4Addr>() {
        return Some(IpAddr::V4(address));
    }
    if value.contains(':') && !value.contains('%') {
        return value.parse::<IpAddr>().ok();
    }
    None
}

fn attribute(field: &str) -> String {
    field.replace('_', " ")
}

/// The form requests' checks of `changes` for a key of `kind` owned by `owner`: known permissions,
/// valid IPs, existing servers the owner can reach (unless an admin), a rate limit in range and an
/// expiry in the future. Each failure is keyed like Laravel's (`permissions.2`, `allowed_ips`).
pub async fn validate(kind: &str, owner: &User, changes: &KeyChanges, scope_message: &str) -> laravel::Result<()> {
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
        let allowed = api_permissions::allowed_input_permissions_for_type(kind);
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
            if !is_valid_ip_or_cidr(ip) {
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

    if let Some(Some(rate_limit)) = changes.rate_limit {
        if rate_limit < 1 {
            errors.add("rate_limit", "The rate limit field must be at least 1.");
        } else if rate_limit > MAX_RATE_LIMIT {
            errors.add(
                "rate_limit",
                format!("The rate limit field must not be greater than {MAX_RATE_LIMIT}."),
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

/// `normalizePermissions`: the allowed permissions, deduplicated in order.
fn normalize_permissions(kind: &str, permissions: &[String]) -> laravel::Result<Vec<String>> {
    let allowed = api_permissions::allowed_input_permissions_for_type(kind);
    let mut normalized: Vec<String> = Vec::new();
    for permission in permissions {
        if allowed.contains(permission) && !normalized.contains(permission) {
            normalized.push(permission.clone());
        }
    }
    if normalized.is_empty() {
        return Err(crate::http::handlers::invalid(
            "permissions",
            "At least one valid permission must be selected.",
        ));
    }
    Ok(normalized)
}

/// `normalizeAllowedIps`: trimmed and deduplicated. An emptied list stays `[]`, which allows no IP,
/// rather than becoming `null`, which allows any.
fn normalize_allowed_ips(ips: Option<&Vec<String>>) -> Option<Value> {
    let ips = ips?;
    let mut clean: Vec<String> = Vec::new();
    for ip in ips.iter().map(|ip| ip.trim()).filter(|ip| !ip.is_empty()) {
        if !clean.iter().any(|existing| existing == ip) {
            clean.push(ip.to_owned());
        }
    }
    Some(json!(clean))
}

/// `normalizeAllowedServers`: positive, deduplicated IDs.
fn normalize_allowed_servers(servers: Option<&Vec<i64>>) -> Option<Value> {
    let servers = servers?;
    let mut clean: Vec<i64> = Vec::new();
    for id in servers.iter().copied().filter(|id| *id > 0) {
        if !clean.contains(&id) {
            clean.push(id);
        }
    }
    Some(json!(clean))
}

/// `ApiKeyService::create`: issues a key of `kind` for `user`. Application keys are for admins only.
pub async fn create(user: &User, kind: &str, changes: KeyChanges) -> laravel::Result<IssuedKey> {
    if kind != ApiKey::TYPE_CLIENT && kind != ApiKey::TYPE_APPLICATION {
        return Err(laravel::Error::msg("Invalid API key type."));
    }
    if kind == ApiKey::TYPE_APPLICATION && !user.is_admin {
        return Err(laravel::Error::msg(
            "Application API keys may only be issued for administrator accounts.",
        ));
    }

    let permissions = normalize_permissions(kind, changes.permissions.as_deref().unwrap_or_default())?;
    let allowed_ips = normalize_allowed_ips(changes.allowed_ips.flatten().as_ref());
    let allowed_servers = if kind == ApiKey::TYPE_CLIENT {
        normalize_allowed_servers(changes.allowed_servers.flatten().as_ref())
    } else {
        None
    };

    let identifier = alphanumeric(ApiKey::IDENTIFIER_LENGTH);
    let secret = alphanumeric(ApiKey::SECRET_LENGTH);
    let prefix = if kind == ApiKey::TYPE_APPLICATION {
        ApiKey::PREFIX_APPLICATION
    } else {
        ApiKey::PREFIX_CLIENT
    };
    let plain_text_token = format!("{prefix}{identifier}_{secret}");

    let key = create!(ApiKey {
        user_id: user.id,
        r#type: kind,
        identifier: identifier.clone(),
        token_hash: sha256_hex(secret.as_bytes()),
        name: changes.name.unwrap_or_default().trim().to_owned(),
        permissions: json!(permissions),
        allowed_ips: allowed_ips,
        allowed_servers: allowed_servers,
        rate_limit: changes.rate_limit.flatten(),
        expires_at: changes.expires_at.flatten(),
    })
    .await?;
    laravel::cache::forget(&api_keys::negative_cache_key(kind, &identifier)).await?;

    Ok(IssuedKey { key, plain_text_token })
}

/// `ApiKeyService::update`: changes the given fields. Revoking a key revokes every key derived
/// from it too, and the caches of the whole tree are flushed.
pub async fn update(mut key: ApiKey, changes: KeyChanges) -> laravel::Result<ApiKey> {
    let descendants = api_keys::descendant_keys(&[key.id]).await?;
    let kind = key.r#type.clone();
    let permissions = match &changes.permissions {
        Some(permissions) => Some(json!(normalize_permissions(&kind, permissions)?)),
        None => None,
    };
    let revoked_at = changes
        .revoked
        .map(|revoked| revoked.then(|| key.revoked_at.unwrap_or_else(now_in_seconds)));

    db::transaction(async |_tx| {
        if let Some(name) = &changes.name {
            update!(key {
                name: name.trim().to_owned()
            })
            .await?;
        }
        if let Some(permissions) = permissions.clone() {
            update!(key {
                permissions: permissions
            })
            .await?;
        }
        if let Some(ips) = &changes.allowed_ips {
            update!(key {
                allowed_ips: normalize_allowed_ips(ips.as_ref())
            })
            .await?;
        }
        if kind == ApiKey::TYPE_CLIENT
            && let Some(servers) = &changes.allowed_servers
        {
            update!(key {
                allowed_servers: normalize_allowed_servers(servers.as_ref())
            })
            .await?;
        }
        if let Some(rate_limit) = changes.rate_limit {
            update!(key { rate_limit: rate_limit }).await?;
        }
        if let Some(expires_at) = changes.expires_at {
            update!(key { expires_at: expires_at }).await?;
        }
        if let Some(revoked_at) = revoked_at {
            update!(key { revoked_at: revoked_at }).await?;
            if let Some(revoked_at) = revoked_at
                && !descendants.is_empty()
            {
                let ids: Vec<i64> = descendants.iter().map(|child| child.id).collect();
                ApiKey::query()
                    .filter(ApiKey::id.is_in(&ids))
                    .filter(ApiKey::revoked_at.is_null())
                    .update()
                    .revoked_at(Some(revoked_at))
                    .await?;
            }
        }
        Ok(())
    })
    .await?;

    api_keys::flush_cache_for_key(&key).await?;
    for child in &descendants {
        api_keys::flush_cache_for_key(child).await?;
    }

    Ok(key)
}

/// The current time to the second, as the database stores it.
fn now_in_seconds() -> Timestamp {
    Timestamp::from_second(laravel::now().timestamp().as_second()).unwrap_or(Timestamp::UNIX_EPOCH)
}

/// `ApiKeyService::delete`: deletes the key and every key derived from it.
pub async fn delete(key: &ApiKey) -> laravel::Result<()> {
    let descendants = api_keys::descendant_keys(&[key.id]).await?;
    let mut ids: Vec<i64> = descendants.iter().rev().map(|child| child.id).collect();
    ids.push(key.id);
    ApiKey::query().filter(ApiKey::id.is_in(&ids)).delete().await?;

    api_keys::flush_cache_for_key(key).await?;
    for child in &descendants {
        api_keys::flush_cache_for_key(child).await?;
    }
    Ok(())
}

/// `ApiKeyService::bulkDelete`: deletes the keys with these IDs (only `scoped_user`'s, when given)
/// and their descendants, returning how many of the named keys were deleted.
pub async fn bulk_delete(ids: &[i64], scoped_user: Option<i64>) -> laravel::Result<u64> {
    let ids: Vec<i64> = ids.iter().copied().collect::<BTreeSet<_>>().into_iter().collect();
    if ids.is_empty() {
        return Ok(0);
    }
    let roots = ApiKey::query()
        .filter(ApiKey::id.is_in(&ids))
        .filter(scoped_user.map(|user_id| ApiKey::user_id.eq(user_id)))
        .get()
        .await?;
    if roots.is_empty() {
        return Ok(0);
    }
    let root_ids: Vec<i64> = roots.iter().map(|key| key.id).collect();
    let descendants = api_keys::descendant_keys(&root_ids).await?;
    let descendant_ids: Vec<i64> = descendants
        .iter()
        .rev()
        .map(|child| child.id)
        .filter(|id| !root_ids.contains(id))
        .collect();

    let deleted = db::transaction(async |_tx| {
        if !descendant_ids.is_empty() {
            ApiKey::query()
                .filter(ApiKey::id.is_in(&descendant_ids))
                .delete()
                .await?;
        }
        ApiKey::query().filter(ApiKey::id.is_in(&root_ids)).delete().await
    })
    .await?;

    for key in roots.iter().chain(&descendants) {
        api_keys::flush_cache_for_key(key).await?;
    }
    Ok(deleted)
}

/// `ApiKey::maskedToken()`: the prefix and identifier, never the secret.
pub fn masked_token(key: &ApiKey) -> String {
    let prefix = if key.r#type == ApiKey::TYPE_APPLICATION {
        ApiKey::PREFIX_APPLICATION
    } else {
        ApiKey::PREFIX_CLIENT
    };
    format!("{prefix}{}_••••••••", key.identifier)
}

/// `ApiKey::permissionList()`: the string permissions.
pub fn permission_list(key: &ApiKey) -> Vec<String> {
    key.permissions
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|permission| permission.as_str().map(str::to_owned))
        .collect()
}

/// `ApiKeyResource::transform`, with the owner when `owner` is given.
pub fn resource(key: &ApiKey, owner: Option<&User>) -> Value {
    let now = laravel::now().timestamp();
    let is_expired = key.expires_at.is_some_and(|expires_at| expires_at < now);
    let is_revoked = key.revoked_at.is_some();
    let mut payload = json!({
        "id": key.id,
        "type": key.r#type,
        "identifier": key.identifier,
        "masked_token": masked_token(key),
        "name": key.name,
        "permissions": permission_list(key),
        "allowed_ips": key.allowed_ips,
        "allowed_servers": if key.r#type == ApiKey::TYPE_CLIENT { key.allowed_servers.clone() } else { None },
        "rate_limit": key.rate_limit,
        "is_active": !is_revoked && !is_expired,
        "is_expired": is_expired,
        "is_revoked": is_revoked,
        "expires_at": iso8601_opt(key.expires_at.as_ref()),
        "last_used_at": iso8601_opt(key.last_used_at.as_ref()),
        "last_used_ip": key.last_used_ip,
        "revoked_at": iso8601_opt(key.revoked_at.as_ref()),
        "created_at": iso8601_opt(key.created_at.as_ref()),
        "updated_at": iso8601_opt(key.updated_at.as_ref()),
    });
    if let Some(owner) = owner {
        payload["user"] = json!({
            "id": owner.id,
            "name": owner.name,
            "email": owner.email,
            "is_admin": owner.is_admin,
        });
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ips_and_ranges_follow_valid_ip_or_cidr() {
        for valid in [
            "10.0.0.1",
            "10.0.0.0/8",
            "0.0.0.0/0",
            "::1",
            "2001:db8::/32",
            "2001:db8::1/128",
        ] {
            assert!(is_valid_ip_or_cidr(valid), "{valid}");
        }
        for invalid in [
            "",
            "10.0.0.1/33",
            "::1/129",
            "10.0.0.0/08",
            "10.0.0.0/",
            "10.0.0.0/8/8",
            "010.0.0.1",
            "example.com",
            "10.0.0.1 ",
            "fe80::1%eth0",
            &"1".repeat(50),
        ] {
            assert!(!is_valid_ip_or_cidr(invalid), "{invalid}");
        }
    }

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
        assert_eq!(normalize_allowed_ips(Some(&vec![" ".to_owned()])), Some(json!([])));
        assert_eq!(
            normalize_allowed_servers(Some(&vec![3, 3, 0, -1, 4])),
            Some(json!([3, 4]))
        );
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
