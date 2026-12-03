//! API keys (the PHP panel's `ApiKeyService` and the logic of its `ApiKey` model): issuing,
//! updating, revoking and deleting keys with their descendants, token parsing, the effective
//! permissions, server and IP scopes, and the verification cache.

use std::collections::HashSet;
use std::net::IpAddr;

use laravel::cache;
use laravel::db;
use laravel::model::create;
use laravel::time::Timestamp;
use serde_json::Value;

use crate::config::api::Api;
use crate::models::{ApiKey, User};
use crate::services::api_permission_registry;
use crate::support::hashing::sha256_hex;
use crate::support::random;

/// The cache entry for a key whose secret verified, as the PHP panel names it.
pub fn verified_cache_key(kind: &str, identifier: &str, token_hash: &str) -> String {
    format!("api_key:v1:{kind}:{identifier}:{token_hash}")
}

/// The cache entry recording that no key has this identifier.
pub fn negative_cache_key(kind: &str, identifier: &str) -> String {
    format!("api_key:miss:v1:{kind}:{identifier}")
}

pub async fn flush_cache_for_key(key: &ApiKey) -> laravel::Result<()> {
    if !key.token_hash.is_empty() {
        cache::forget(&verified_cache_key(&key.r#type, &key.identifier, &key.token_hash)).await?;
    }
    cache::forget(&negative_cache_key(&key.r#type, &key.identifier)).await?;

    Ok(())
}

/// Forgets the cached verification of every key the user owns and every key derived from them, so
/// a revoked credential can't keep authenticating from the cache.
pub async fn flush_cache_for_user(user_id: i64) -> laravel::Result<()> {
    let keys = ApiKey::query().filter(ApiKey::user_id.eq(user_id)).get().await?;
    if keys.is_empty() {
        return Ok(());
    }

    let root_ids: Vec<i64> = keys.iter().map(|key| key.id).collect();
    let descendants = descendant_keys(&root_ids).await?;
    for key in keys.iter().chain(&descendants) {
        flush_cache_for_key(key).await?;
    }

    Ok(())
}

/// Every key below the given ones in the parent/child tree, each once, even if the tree has a
/// cycle.
pub async fn descendant_keys(parent_ids: &[i64]) -> laravel::Result<Vec<ApiKey>> {
    let mut visited: HashSet<i64> = parent_ids.iter().copied().collect();
    let mut frontier = parent_ids.to_vec();
    let mut descendants = Vec::new();

    while !frontier.is_empty() {
        let children = ApiKey::query().filter(ApiKey::parent_id.is_in(&frontier)).get().await?;
        frontier = Vec::new();
        for child in children {
            if visited.insert(child.id) {
                frontier.push(child.id);
                descendants.push(child);
            }
        }
    }

    Ok(descendants)
}

/// The parts of a plain-text token `skp_c_<identifier>_<secret>` or `skp_a_<identifier>_<secret>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedToken {
    pub kind: &'static str,
    pub identifier: String,
    pub secret: String,
}

/// Parses a plain-text token, or `None` when it isn't one.
pub fn parse_token(raw: &str) -> Option<ParsedToken> {
    let raw = raw.trim();
    let (kind, rest) = if let Some(rest) = raw.strip_prefix(ApiKey::PREFIX_CLIENT) {
        (ApiKey::TYPE_CLIENT, rest)
    } else {
        let rest = raw.strip_prefix(ApiKey::PREFIX_APPLICATION)?;
        (ApiKey::TYPE_APPLICATION, rest)
    };
    let (identifier, secret) = rest.split_once('_')?;
    let alphanumeric =
        |part: &str, length: usize| part.len() == length && part.bytes().all(|byte| byte.is_ascii_alphanumeric());
    if !alphanumeric(identifier, ApiKey::IDENTIFIER_LENGTH) || !alphanumeric(secret, ApiKey::SECRET_LENGTH) {
        return None;
    }

    Some(ParsedToken {
        kind,
        identifier: identifier.to_owned(),
        secret: secret.to_owned(),
    })
}

/// The strings of a JSON list, ignoring anything else (PHP's `array_filter($list, 'is_string')`).
pub fn string_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

/// The server IDs of a JSON list, as PHP's `array_map('intval', ..)` reads them.
pub fn id_list(value: &Value) -> Vec<i64> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| match item {
                    Value::Number(number) => number
                        .as_i64()
                        .or_else(|| number.as_f64().map(|float| float as i64))
                        .unwrap_or(0),
                    Value::String(text) => php_intval(text),
                    Value::Bool(true) => 1,
                    _ => 0,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// PHP's `intval` of a string: the leading integer, or 0.
fn php_intval(text: &str) -> i64 {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().map(|value| sign * value).unwrap_or(0)
}

/// Whether `ip` matches an allowlist entry: an address or a CIDR range of the same family
/// (Symfony's `IpUtils::checkIp`).
pub fn ip_matches(ip: IpAddr, entry: &str) -> bool {
    let (address, prefix) = match entry.split_once('/') {
        Some((address, prefix)) => (address, Some(prefix)),
        None => (entry, None),
    };
    let Ok(network) = address.trim().parse::<IpAddr>() else {
        return false;
    };
    let bits = if network.is_ipv4() { 32 } else { 128 };
    let prefix = match prefix {
        None => bits,
        Some(prefix) => match prefix.trim().parse::<u32>() {
            Ok(prefix) if prefix <= bits => prefix,
            _ => return false,
        },
    };

    match (ip, network) {
        (IpAddr::V4(ip), IpAddr::V4(network)) => {
            let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
            u32::from(ip) & mask == u32::from(network) & mask
        }
        (IpAddr::V6(ip), IpAddr::V6(network)) => {
            let mask = if prefix == 0 { 0 } else { u128::MAX << (128 - prefix) };
            u128::from(ip) & mask == u128::from(network) & mask
        }
        _ => false,
    }
}

/// The requests a minute a key may make: its own limit (capped) or its type's default.
pub fn effective_rate_limit(kind: &str, rate_limit: Option<i64>) -> i64 {
    let config = Api::current();
    match rate_limit {
        Some(limit) => limit.min(config.max_custom_rate_limit).max(1),
        None if kind == ApiKey::TYPE_APPLICATION => config.application_rate_limit.max(1),
        None => config.client_rate_limit.max(1),
    }
}

impl ApiKey {
    pub fn prefix(&self) -> &'static str {
        if self.r#type == Self::TYPE_APPLICATION {
            Self::PREFIX_APPLICATION
        } else {
            Self::PREFIX_CLIENT
        }
    }

    /// The token as the panel shows it after creation.
    pub fn masked_token(&self) -> String {
        format!("{}{}_••••••••", self.prefix(), self.identifier)
    }

    pub fn is_expired(&self) -> bool {
        self.expires_at
            .is_some_and(|expires_at| expires_at < laravel::now().timestamp())
    }

    pub const fn is_revoked(&self) -> bool {
        self.revoked_at.is_some()
    }

    pub fn is_active(&self) -> bool {
        !self.is_revoked() && !self.is_expired()
    }

    pub fn permission_list(&self) -> Vec<String> {
        string_list(&self.permissions)
    }

    pub fn has_permission(&self, permission: &str) -> bool {
        api_permission_registry::permissions_satisfy(&self.permission_list(), permission)
    }

    pub fn effective_rate_limit(&self) -> i64 {
        effective_rate_limit(&self.r#type, self.rate_limit)
    }
}

/// A new key's settings.
#[derive(Debug, Clone, Default)]
pub struct NewApiKey {
    pub name: String,
    pub permissions: Vec<String>,
    pub parent_id: Option<i64>,
    pub allowed_ips: Option<Vec<String>>,
    pub allowed_servers: Option<Vec<i64>>,
    pub rate_limit: Option<i64>,
    pub expires_at: Option<Timestamp>,
}

/// The settings an update changes; `None` leaves a setting as it is.
#[derive(Debug, Clone, Default)]
pub struct ApiKeyChanges {
    pub name: Option<String>,
    pub permissions: Option<Vec<String>>,
    pub allowed_ips: Option<Option<Vec<String>>>,
    pub allowed_servers: Option<Option<Vec<i64>>>,
    pub rate_limit: Option<Option<i64>>,
    pub expires_at: Option<Option<Timestamp>>,
    pub revoked: Option<bool>,
}

/// A key created from a form's changes: unset fields are empty, and it has no parent.
impl From<ApiKeyChanges> for NewApiKey {
    fn from(changes: ApiKeyChanges) -> Self {
        Self {
            name: changes.name.unwrap_or_default(),
            permissions: changes.permissions.unwrap_or_default(),
            parent_id: None,
            allowed_ips: changes.allowed_ips.flatten(),
            allowed_servers: changes.allowed_servers.flatten(),
            rate_limit: changes.rate_limit.flatten(),
            expires_at: changes.expires_at.flatten(),
        }
    }
}

/// Issues a key for `user`, returning it with its plain-text token, which is never stored. The
/// inner error is why the settings were refused.
pub async fn create(
    user: &User,
    kind: &str,
    attributes: NewApiKey,
) -> laravel::Result<Result<(ApiKey, String), String>> {
    if kind != ApiKey::TYPE_CLIENT && kind != ApiKey::TYPE_APPLICATION {
        return Ok(Err("Invalid API key type.".to_owned()));
    }
    if kind == ApiKey::TYPE_APPLICATION && !user.is_admin {
        return Ok(Err(
            "Application API keys may only be issued for administrator accounts.".to_owned(),
        ));
    }
    let permissions = match normalize_permissions(kind, &attributes.permissions) {
        Ok(permissions) => permissions,
        Err(message) => return Ok(Err(message)),
    };
    let allowed_ips = attributes.allowed_ips.as_deref().map(normalize_allowed_ips);
    let allowed_servers = if kind == ApiKey::TYPE_CLIENT {
        attributes.allowed_servers.as_deref().map(normalize_allowed_servers)
    } else {
        None
    };

    let identifier = random::alphanumeric(ApiKey::IDENTIFIER_LENGTH);
    let secret = random::alphanumeric(ApiKey::SECRET_LENGTH);
    let prefix = if kind == ApiKey::TYPE_APPLICATION {
        ApiKey::PREFIX_APPLICATION
    } else {
        ApiKey::PREFIX_CLIENT
    };
    let token = format!("{prefix}{identifier}_{secret}");

    let key = create!(ApiKey {
        user: user,
        parent_id: attributes.parent_id,
        r#type: kind,
        identifier: identifier.as_str(),
        token_hash: sha256_hex(secret.as_bytes()),
        name: attributes.name.trim(),
        permissions: serde_json::json!(permissions),
        allowed_ips: allowed_ips.map(|ips| serde_json::json!(ips)),
        allowed_servers: allowed_servers.map(|servers| serde_json::json!(servers)),
        rate_limit: attributes.rate_limit,
        expires_at: attributes.expires_at,
    })
    .await?;
    cache::forget(&negative_cache_key(kind, &identifier)).await?;

    Ok(Ok((key, token)))
}

/// Changes a key; revoking it revokes its descendants too. The inner error is why the changes
/// were refused.
pub async fn update(key: &ApiKey, changes: ApiKeyChanges) -> laravel::Result<Result<ApiKey, String>> {
    let permissions = match changes
        .permissions
        .as_deref()
        .map(|permissions| normalize_permissions(&key.r#type, permissions))
    {
        Some(Err(message)) => return Ok(Err(message)),
        Some(Ok(permissions)) => Some(permissions),
        None => None,
    };
    let revoked_at = changes
        .revoked
        .map(|revoked| revoked.then(|| key.revoked_at.unwrap_or_else(|| laravel::now().timestamp())));
    let descendants = descendant_keys(&[key.id]).await?;
    let key_id = key.id;
    let kind = key.r#type.clone();

    db::transaction(async |_| {
        let mut builder = ApiKey::query().filter(ApiKey::id.eq(key_id)).update();
        if let Some(name) = &changes.name {
            builder = builder.name(name.trim());
        }
        if let Some(permissions) = &permissions {
            builder = builder.permissions(serde_json::json!(permissions));
        }
        if let Some(allowed_ips) = &changes.allowed_ips {
            builder = builder.allowed_ips(
                allowed_ips
                    .as_deref()
                    .map(|ips| serde_json::json!(normalize_allowed_ips(ips))),
            );
        }
        if kind == ApiKey::TYPE_CLIENT
            && let Some(allowed_servers) = &changes.allowed_servers
        {
            builder = builder.allowed_servers(
                allowed_servers
                    .as_deref()
                    .map(|servers| serde_json::json!(normalize_allowed_servers(servers))),
            );
        }
        if let Some(rate_limit) = changes.rate_limit {
            builder = builder.rate_limit(rate_limit);
        }
        if let Some(expires_at) = changes.expires_at {
            builder = builder.expires_at(expires_at);
        }
        if let Some(revoked_at) = revoked_at {
            builder = builder.revoked_at(revoked_at);
        }
        builder.await?;

        if let Some(Some(revoked_at)) = revoked_at
            && !descendants.is_empty()
        {
            let ids: Vec<i64> = descendants.iter().map(|child| child.id).collect();
            ApiKey::query()
                .filter(ApiKey::id.is_in(&ids) & ApiKey::revoked_at.is_null())
                .update()
                .revoked_at(Some(revoked_at))
                .await?;
        }

        Ok(())
    })
    .await?;

    flush_cache_for_key(key).await?;
    for child in &descendants {
        flush_cache_for_key(child).await?;
    }

    Ok(Ok(ApiKey::find_or_fail(key.id).await?))
}

/// Deletes a key with every key derived from it.
pub async fn delete(key: &ApiKey) -> laravel::Result<()> {
    let descendants = descendant_keys(&[key.id]).await?;
    let mut ids: Vec<i64> = descendants.iter().rev().map(|child| child.id).collect();
    ids.push(key.id);

    db::transaction(async |_| {
        for id in &ids {
            ApiKey::query().filter(ApiKey::id.eq(*id)).delete().await?;
        }
        Ok(())
    })
    .await?;

    flush_cache_for_key(key).await?;
    for child in &descendants {
        flush_cache_for_key(child).await?;
    }

    Ok(())
}

/// Deletes the keys with these IDs (only `owner`'s, when given) and their descendants, and returns
/// how many of the listed keys were deleted.
pub async fn bulk_delete(ids: &[i64], owner: Option<&User>) -> laravel::Result<u64> {
    let mut unique: Vec<i64> = Vec::new();
    for id in ids {
        if !unique.contains(id) {
            unique.push(*id);
        }
    }
    if unique.is_empty() {
        return Ok(0);
    }

    let mut condition = ApiKey::id.is_in(&unique);
    if let Some(owner) = owner {
        condition &= ApiKey::user_id.eq(owner.id);
    }
    let roots = ApiKey::query().filter(condition).get().await?;
    if roots.is_empty() {
        return Ok(0);
    }

    let root_ids: Vec<i64> = roots.iter().map(|key| key.id).collect();
    let descendants = descendant_keys(&root_ids).await?;
    let descendant_ids: Vec<i64> = descendants
        .iter()
        .rev()
        .map(|child| child.id)
        .filter(|id| !root_ids.contains(id))
        .collect();

    let deleted = db::transaction(async |_| {
        for id in &descendant_ids {
            ApiKey::query().filter(ApiKey::id.eq(*id)).delete().await?;
        }
        ApiKey::query().filter(ApiKey::id.is_in(&root_ids)).delete().await
    })
    .await?;

    for key in roots.iter().chain(&descendants) {
        flush_cache_for_key(key).await?;
    }

    Ok(deleted)
}

/// Forgets the cached verification of a key and every key derived from it.
pub async fn flush_cache_tree(key: &ApiKey) -> laravel::Result<()> {
    flush_cache_for_key(key).await?;
    for child in descendant_keys(&[key.id]).await? {
        flush_cache_for_key(&child).await?;
    }

    Ok(())
}

/// Keeps the listed permissions a key of this type may hold, each once.
fn normalize_permissions(kind: &str, permissions: &[String]) -> Result<Vec<String>, String> {
    let allowed = api_permission_registry::allowed_input_permissions_for_type(kind);
    let mut normalized: Vec<String> = Vec::new();
    for permission in permissions {
        if allowed.contains(permission) && !normalized.contains(permission) {
            normalized.push(permission.clone());
        }
    }

    if normalized.is_empty() {
        return Err("At least one valid permission must be selected.".to_owned());
    }

    Ok(normalized)
}

/// Trimmed, non-empty and unique; an empty list stays empty, so it allows no address.
fn normalize_allowed_ips(ips: &[String]) -> Vec<String> {
    let mut clean: Vec<String> = Vec::new();
    for ip in ips.iter().map(|ip| ip.trim()).filter(|ip| !ip.is_empty()) {
        if !clean.iter().any(|existing| existing == ip) {
            clean.push(ip.to_owned());
        }
    }
    clean
}

/// Positive and unique.
fn normalize_allowed_servers(servers: &[i64]) -> Vec<i64> {
    let mut clean: Vec<i64> = Vec::new();
    for id in servers.iter().copied().filter(|id| *id > 0) {
        if !clean.contains(&id) {
            clean.push(id);
        }
    }
    clean
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_parse_strictly() {
        let identifier = "A".repeat(16);
        let secret = "b".repeat(48);
        assert_eq!(
            parse_token(&format!(" skp_c_{identifier}_{secret} ")),
            Some(ParsedToken {
                kind: ApiKey::TYPE_CLIENT,
                identifier: identifier.clone(),
                secret: secret.clone(),
            })
        );
        assert_eq!(
            parse_token(&format!("skp_a_{identifier}_{secret}")).map(|token| token.kind),
            Some(ApiKey::TYPE_APPLICATION)
        );
        for bad in [
            format!("skp_x_{identifier}_{secret}"),
            format!("skp_c_{identifier}{secret}"),
            format!("skp_c_{}_{secret}", "A".repeat(15)),
            format!("skp_c_{identifier}_{}", "b".repeat(49)),
            format!("skp_c_{identifier}_{}-", "b".repeat(47)),
            String::new(),
        ] {
            assert_eq!(parse_token(&bad), None, "{bad}");
        }
    }

    #[test]
    fn ip_entries_match_addresses_and_ranges() {
        let ip: IpAddr = "203.0.113.9".parse().unwrap();
        assert!(ip_matches(ip, "203.0.113.9"));
        assert!(ip_matches(ip, "203.0.113.0/24"));
        assert!(ip_matches(ip, "0.0.0.0/0"));
        assert!(!ip_matches(ip, "203.0.114.0/24"));
        assert!(!ip_matches(ip, "203.0.113.0/33"));
        assert!(!ip_matches(ip, "nope"));
        assert!(!ip_matches(ip, "::/0"));
        let ip6: IpAddr = "2001:db8::1".parse().unwrap();
        assert!(ip_matches(ip6, "2001:db8::/32"));
        assert!(!ip_matches(ip6, "2001:db9::/32"));
        assert!(!ip_matches(ip6, "0.0.0.0/0"));
    }

    #[test]
    fn lists_read_like_php() {
        assert_eq!(string_list(&serde_json::json!(["a", 1, "b"])), vec!["a", "b"]);
        assert_eq!(string_list(&serde_json::json!("a")), Vec::<String>::new());
        assert_eq!(
            id_list(&serde_json::json!([1, "2", "3x", "x", true, null])),
            vec![1, 2, 3, 0, 1, 0]
        );
        assert_eq!(normalize_allowed_servers(&[3, 0, -1, 3, 4]), vec![3, 4]);
        assert_eq!(
            normalize_allowed_ips(&[" 1.2.3.4 ".to_owned(), String::new(), "1.2.3.4".to_owned()]),
            vec!["1.2.3.4"]
        );
    }
}
