//! API key authentication (the PHP panel's `ApiKeyAuthenticationService`): verifies a bearer
//! token for a scope (`client` or `application`), resolves the key's effective constraints through
//! its ancestors, and caches the verified record.
//!
//! PHP caches the owner's attributes with the key for a minute; here the owner is read on every
//! request, so a suspension or demotion takes effect at once.

use std::net::IpAddr;

use laravel::cache;
use laravel::time::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::config::api::Api;
use crate::models::{ApiKey, User};
use crate::services::api_keys::{
    effective_rate_limit, id_list, ip_matches, negative_cache_key, parse_token, string_list, verified_cache_key,
};
use crate::services::api_permission_registry;
use crate::support::hashing::{hash_equals, sha256_hex};

const MAX_ANCESTOR_DEPTH: usize = 16;

/// A key as it authenticates: its own settings narrowed by every ancestor's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveKey {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub user_id: i64,
    pub kind: String,
    pub identifier: String,
    pub name: String,
    pub permissions: Vec<String>,
    pub allowed_ips: Option<Vec<String>>,
    pub ancestor_ip_allowlists: Vec<Vec<String>>,
    pub allowed_servers: Option<Vec<i64>>,
    pub rate_limit: Option<i64>,
    pub expires_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
}

impl EffectiveKey {
    pub fn has_permission(&self, permission: &str) -> bool {
        api_permission_registry::permissions_satisfy(&self.permissions, permission)
    }

    /// Whether a Client key may reach a server; Application keys reach every server.
    pub fn allows_server(&self, server_id: i64) -> bool {
        self.kind == ApiKey::TYPE_APPLICATION
            || self
                .allowed_servers
                .as_ref()
                .is_none_or(|servers| servers.contains(&server_id))
    }

    /// Whether the key's allowlist and every ancestor's admit `ip`; an empty list admits nothing.
    pub fn allows_ip(&self, ip: Option<IpAddr>) -> bool {
        let constraints: Vec<&Vec<String>> = self
            .allowed_ips
            .iter()
            .chain(self.ancestor_ip_allowlists.iter())
            .collect();
        if constraints.is_empty() {
            return true;
        }
        let Some(ip) = ip else {
            return false;
        };

        constraints
            .iter()
            .all(|list| list.iter().any(|entry| ip_matches(ip, entry)))
    }

    pub fn is_expired(&self) -> bool {
        self.expires_at
            .is_some_and(|expires_at| expires_at < laravel::now().timestamp())
    }

    pub const fn is_revoked(&self) -> bool {
        self.revoked_at.is_some()
    }

    pub fn effective_rate_limit(&self) -> i64 {
        effective_rate_limit(&self.kind, self.rate_limit)
    }

    fn from_model(key: &ApiKey) -> Self {
        Self {
            id: key.id,
            parent_id: key.parent_id,
            user_id: key.user_id,
            kind: key.r#type.clone(),
            identifier: key.identifier.clone(),
            name: key.name.clone(),
            permissions: key.permission_list(),
            allowed_ips: key.allowed_ips.as_ref().map(string_list),
            ancestor_ip_allowlists: Vec::new(),
            allowed_servers: key.allowed_servers.as_ref().map(id_list),
            rate_limit: key.rate_limit,
            expires_at: key.expires_at,
            revoked_at: key.revoked_at,
        }
    }
}

/// An authenticated request's key and its owner.
#[derive(Debug, Clone)]
pub struct ApiAuth {
    pub key: EffectiveKey,
    pub user: User,
}

/// Why a token was refused: the PHP status and message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub status: &'static str,
    pub message: String,
}

impl Failure {
    fn new(status: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    fn invalid() -> Self {
        Self::new("invalid", "Invalid API credentials.")
    }

    fn revoked() -> Self {
        Self::new("revoked", "This API key has been revoked.")
    }

    fn expired() -> Self {
        Self::new("expired", "This API key has expired.")
    }

    /// `401` for a missing or bad credential, `403` for a valid key that may not be used here.
    pub const fn is_forbidden(&self) -> bool {
        matches!(
            self.status.as_bytes(),
            b"scope_mismatch" | b"suspended" | b"forbidden_admin" | b"forbidden_ip"
        )
    }
}

/// Authenticates `bearer` for `scope` from `ip`.
pub async fn authenticate(
    bearer: Option<&str>,
    ip: Option<IpAddr>,
    scope: &str,
) -> laravel::Result<Result<ApiAuth, Failure>> {
    let Some(bearer) = bearer.filter(|bearer| !bearer.is_empty()) else {
        return Ok(Err(Failure::new("missing", "Missing Bearer API token.")));
    };
    let Some(parsed) = parse_token(bearer) else {
        return Ok(Err(Failure::new("invalid", "Invalid API token format.")));
    };
    if parsed.kind != scope {
        let article = if scope == ApiKey::TYPE_APPLICATION { "an" } else { "a" };
        return Ok(Err(Failure::new(
            "scope_mismatch",
            format!("This endpoint requires {article} {scope} API key."),
        )));
    }

    let config = Api::current();
    let presented_hash = sha256_hex(parsed.secret.as_bytes());
    let verified_key = verified_cache_key(scope, &parsed.identifier, &presented_hash);
    let negative_key = negative_cache_key(scope, &parsed.identifier);

    let record = match cache::get::<EffectiveKey>(&verified_key).await? {
        Some(record) => record,
        None => {
            if cache::get::<bool>(&negative_key).await? == Some(true) {
                return Ok(Err(Failure::invalid()));
            }

            let model = ApiKey::query()
                .filter(ApiKey::identifier.eq(&parsed.identifier) & ApiKey::r#type.eq(scope))
                .first()
                .await?;
            let Some(model) = model else {
                cache::put(&negative_key, true, config.negative_cache_ttl_seconds.max(1).seconds()).await?;
                return Ok(Err(Failure::invalid()));
            };
            if model.token_hash.is_empty() || !hash_equals(&model.token_hash, &presented_hash) {
                return Ok(Err(Failure::invalid()));
            }

            let record = match resolve_effective_record(&model).await? {
                Ok(record) => record,
                Err(failure) => return Ok(Err(failure)),
            };
            cache::put(&verified_key, &record, config.cache_ttl_seconds.max(1).seconds()).await?;
            record
        }
    };

    if record.kind != scope {
        return Ok(Err(Failure::invalid()));
    }
    let Some(user) = User::find(record.user_id).await? else {
        return Ok(Err(Failure::invalid()));
    };
    if record.is_revoked() {
        return Ok(Err(Failure::revoked()));
    }
    if record.is_expired() {
        return Ok(Err(Failure::expired()));
    }
    if user.is_suspended() {
        return Ok(Err(Failure::new(
            "suspended",
            "The account associated with this API key is suspended.",
        )));
    }
    if scope == ApiKey::TYPE_APPLICATION && !user.is_admin {
        return Ok(Err(Failure::new(
            "forbidden_admin",
            "Application API keys require an active administrator account.",
        )));
    }
    if !record.allows_ip(ip) {
        return Ok(Err(Failure::new(
            "forbidden_ip",
            "Requests from this IP address are not permitted for this API key.",
        )));
    }

    touch_last_used(record.id, ip, config.last_used_debounce_seconds).await?;

    Ok(Ok(ApiAuth { key: record, user }))
}

/// Records the key's use at most once per debounce window.
async fn touch_last_used(key_id: i64, ip: Option<IpAddr>, debounce_seconds: i64) -> laravel::Result<()> {
    let debounce = debounce_seconds.max(5);
    if !cache::add(&format!("api_key:touch:v1:{key_id}"), 1, debounce.seconds()).await? {
        return Ok(());
    }

    let now = laravel::now().timestamp();
    let threshold = (laravel::now() - debounce.seconds()).timestamp();
    let ip = ip.map(|ip| ip.to_string().chars().take(45).collect::<String>());
    ApiKey::query()
        .filter(ApiKey::id.eq(key_id) & (ApiKey::last_used_at.is_null() | ApiKey::last_used_at.lt(threshold)))
        .update()
        .last_used_at(Some(now))
        .last_used_ip(ip)
        .await?;

    Ok(())
}

/// Walks the key's ancestors: a revoked, missing, mistyped or cyclic chain revokes the key, an
/// expired ancestor expires it, and otherwise permissions, servers, IP allowlists, expiry and rate
/// limit narrow to what every ancestor allows.
async fn resolve_effective_record(model: &ApiKey) -> laravel::Result<Result<EffectiveKey, Failure>> {
    let mut ancestors: Vec<ApiKey> = Vec::new();
    let mut visited = vec![model.id];
    let mut parent_id = model.parent_id;

    while let Some(id) = parent_id {
        if ancestors.len() >= MAX_ANCESTOR_DEPTH || visited.contains(&id) {
            return Ok(Err(Failure::revoked()));
        }
        visited.push(id);

        let Some(parent) = ApiKey::find(id).await? else {
            return Ok(Err(Failure::revoked()));
        };
        if parent.r#type != model.r#type || parent.is_revoked() {
            return Ok(Err(Failure::revoked()));
        }
        if parent.is_expired() {
            return Ok(Err(Failure::expired()));
        }

        parent_id = parent.parent_id;
        ancestors.push(parent);
    }

    let mut record = EffectiveKey::from_model(model);
    if ancestors.is_empty() {
        return Ok(Ok(record));
    }

    record.ancestor_ip_allowlists = ancestors
        .iter()
        .filter_map(|ancestor| ancestor.allowed_ips.as_ref().map(string_list))
        .collect();

    let wildcard = |permissions: &[String]| permissions.iter().any(|permission| permission == "*");
    let all_wildcard =
        wildcard(&record.permissions) && ancestors.iter().all(|ancestor| wildcard(&ancestor.permission_list()));
    if !all_wildcard {
        let mut effective = api_permission_registry::expand_granted_permissions(&model.r#type, &record.permissions);
        for ancestor in &ancestors {
            let granted = ancestor.permission_list();
            if wildcard(&granted) {
                continue;
            }
            let allowed = api_permission_registry::expand_granted_permissions(&model.r#type, &granted);
            effective.retain(|permission| allowed.contains(permission));
        }
        record.permissions = effective;
    }

    if model.r#type == ApiKey::TYPE_CLIENT {
        let mut servers = record.allowed_servers.clone();
        for ancestor in &ancestors {
            let Some(allowed) = ancestor.allowed_servers.as_ref().map(id_list) else {
                continue;
            };
            servers = Some(match servers {
                None => allowed,
                Some(mut current) => {
                    current.retain(|id| allowed.contains(id));
                    current
                }
            });
        }
        record.allowed_servers = servers;
    }

    for ancestor in &ancestors {
        if let Some(expires_at) = ancestor.expires_at
            && record.expires_at.is_none_or(|current| expires_at < current)
        {
            record.expires_at = Some(expires_at);
        }
    }

    let mut rate_limit = model.rate_limit;
    for ancestor in &ancestors {
        let cap = ancestor.effective_rate_limit();
        if let Some(current) = rate_limit {
            rate_limit = Some(current.min(cap));
        } else if ancestor.rate_limit.is_some() {
            rate_limit = Some(cap);
        }
    }
    record.rate_limit = rate_limit.map(|limit| limit.max(1));

    Ok(Ok(record))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> EffectiveKey {
        EffectiveKey {
            id: 1,
            parent_id: None,
            user_id: 1,
            kind: ApiKey::TYPE_CLIENT.to_owned(),
            identifier: "x".repeat(16),
            name: "key".to_owned(),
            permissions: vec!["file.*".to_owned()],
            allowed_ips: None,
            ancestor_ip_allowlists: Vec::new(),
            allowed_servers: None,
            rate_limit: None,
            expires_at: None,
            revoked_at: None,
        }
    }

    #[test]
    fn ip_allowlists_all_have_to_admit_the_address() {
        let ip: IpAddr = "10.0.0.5".parse().unwrap();
        let mut key = key();
        assert!(key.allows_ip(Some(ip)));
        assert!(key.allows_ip(None));

        key.allowed_ips = Some(vec!["10.0.0.0/8".to_owned()]);
        assert!(key.allows_ip(Some(ip)));
        assert!(!key.allows_ip(None));

        key.ancestor_ip_allowlists = vec![vec!["10.0.0.4".to_owned()]];
        assert!(!key.allows_ip(Some(ip)));

        key.ancestor_ip_allowlists = vec![Vec::new()];
        assert!(!key.allows_ip(Some(ip)));
    }

    #[test]
    fn server_scopes_apply_to_client_keys_only() {
        let mut key = key();
        assert!(key.allows_server(7));
        key.allowed_servers = Some(vec![3]);
        assert!(key.allows_server(3));
        assert!(!key.allows_server(7));
        key.kind = ApiKey::TYPE_APPLICATION.to_owned();
        assert!(key.allows_server(7));
        assert!(key.has_permission("file.read"));
        assert!(!key.has_permission("backup.read"));
    }

    #[test]
    fn failures_split_into_401_and_403() {
        assert!(!Failure::invalid().is_forbidden());
        assert!(!Failure::revoked().is_forbidden());
        assert!(Failure::new("forbidden_ip", "x").is_forbidden());
        assert!(Failure::new("scope_mismatch", "x").is_forbidden());
    }
}
