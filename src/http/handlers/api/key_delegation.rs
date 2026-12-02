//! Privilege-escalation checks for keys managed through the API (the PHP panel's
//! `Api\V1\Concerns\AuthorizesApiKeyDelegation`): a key may only create, change or delete keys
//! that stay inside its own envelope — its type, effective permissions, server scope, IP
//! allowlists (its own and every ancestor's), expiry and rate limit.
//!
//! The authenticating key is the [`EffectiveKey`] (already narrowed by its ancestors), as PHP's
//! `api_key` request attribute is. The requested settings travel as an [`ApiKeyChanges`], where
//! `None` means the request didn't send the setting (PHP's `array_key_exists`) and `Some(None)`
//! means it sent `null`.

use laravel::time::Timestamp;

use crate::models::ApiKey;
use crate::services::api_key_authentication::EffectiveKey;
use crate::services::api_keys::{ApiKeyChanges, id_list, string_list};
use crate::services::api_permission_registry;
use crate::support::ip_cidr;

use super::support::forbidden;

/// The IP allowlists that constrain the key: its own and each ancestor's.
fn ip_constraints(current: &EffectiveKey) -> Vec<&Vec<String>> {
    current
        .allowed_ips
        .iter()
        .chain(current.ancestor_ip_allowlists.iter())
        .collect()
}

/// Whether every server in `servers` is in `scope`.
fn servers_within(servers: &[i64], scope: &[i64]) -> bool {
    servers.iter().all(|server| scope.contains(server))
}

/// `validateDelegatedKeyEnvelope`: why the requested settings reach outside the authenticating
/// key's envelope, or `None` when they don't. On create, a setting the request leaves out counts as
/// unrestricted, so a constrained key must pass its constraints on.
pub fn validate_delegated_key_envelope(
    current: &EffectiveKey,
    expected_type: &str,
    attributes: &ApiKeyChanges,
    is_create: bool,
) -> Option<&'static str> {
    if let Some(permissions) = &attributes.permissions
        && !api_permission_registry::is_subset_of(expected_type, permissions, &current.permissions)
    {
        return Some("Cannot grant permissions beyond the authenticating API key.");
    }

    if expected_type == ApiKey::TYPE_CLIENT
        && let Some(scope) = &current.allowed_servers
        && (is_create || attributes.allowed_servers.is_some())
    {
        let requested = attributes.allowed_servers.clone().flatten();
        if !requested.is_some_and(|servers| servers_within(&servers, scope)) {
            return Some("Cannot scope an API key to servers outside the authenticating API key.");
        }
    }

    let constraints = ip_constraints(current);
    if !constraints.is_empty() {
        if constraints.iter().any(|list| list.is_empty()) {
            return Some("An API key with an empty IP allowlist cannot delegate IP access.");
        }
        if is_create || attributes.allowed_ips.is_some() {
            let requested = attributes.allowed_ips.clone().flatten().unwrap_or_default();
            if requested.is_empty()
                || !constraints
                    .iter()
                    .all(|parent| ip_cidr::is_list_contained(&requested, parent))
            {
                return Some("Cannot scope an API key outside the authenticating API key IP allowlist.");
            }
        }
    }

    if let Some(limit) = current.expires_at
        && (is_create || attributes.expires_at.is_some())
    {
        let requested: Option<Timestamp> = attributes.expires_at.flatten();
        if requested.is_none_or(|expires_at| expires_at > limit) {
            return Some("Cannot extend an API key beyond the expiration of the authenticating API key.");
        }
    }

    if is_create || attributes.rate_limit.is_some() {
        let requested = attributes.rate_limit.flatten();
        match current.rate_limit {
            Some(limit) => {
                if requested.is_none_or(|rate| rate > limit) {
                    return Some("Cannot exceed the rate limit of the authenticating API key.");
                }
            }
            None => {
                if requested.is_some_and(|rate| rate > current.effective_rate_limit()) {
                    return Some("Cannot exceed the effective rate limit of the authenticating API key.");
                }
            }
        }
    }

    None
}

/// `ensureTargetKeyWithinDelegationEnvelope`: a `403` unless the existing `target` key is of the
/// expected type and no broader than the authenticating key in permissions, server scope, IP
/// allowlist, lifetime and rate limit — so a narrow key can't change, un-revoke or delete a
/// broader sibling.
pub fn ensure_target_key_within_delegation_envelope(
    current: &EffectiveKey,
    target: &ApiKey,
    expected_type: &str,
) -> laravel::Result<()> {
    if target.r#type != expected_type {
        return Err(forbidden(format!(
            "This endpoint only permits managing {expected_type} API keys."
        )));
    }

    if !api_permission_registry::is_subset_of(expected_type, &target.permission_list(), &current.permissions) {
        return Err(forbidden(
            "Cannot modify or revoke an API key with broader permissions than the authenticating key.",
        ));
    }

    if expected_type == ApiKey::TYPE_CLIENT
        && let Some(scope) = &current.allowed_servers
        && !target
            .allowed_servers
            .as_ref()
            .is_some_and(|servers| servers_within(&id_list(servers), scope))
    {
        return Err(forbidden(
            "Cannot modify or revoke an API key scoped outside the authenticating key.",
        ));
    }

    let constraints = ip_constraints(current);
    if !constraints.is_empty() {
        let broader = "Cannot modify or revoke an API key with a broader IP allowlist than the authenticating key.";
        let target_ips = target.allowed_ips.as_ref().map(string_list);
        let Some(target_ips) = target_ips.filter(|ips| !ips.is_empty()) else {
            return Err(forbidden(broader));
        };
        if constraints.iter().any(|list| list.is_empty())
            || !constraints
                .iter()
                .all(|parent| ip_cidr::is_list_contained(&target_ips, parent))
        {
            return Err(forbidden(broader));
        }
    }

    if let Some(limit) = current.expires_at
        && target.expires_at.is_none_or(|expires_at| expires_at > limit)
    {
        return Err(forbidden(
            "Cannot modify or revoke an API key that outlives the authenticating key.",
        ));
    }

    if let Some(limit) = current.rate_limit
        && target.rate_limit.is_none_or(|rate| rate > limit)
    {
        return Err(forbidden(
            "Cannot modify or revoke an API key with a higher rate limit than the authenticating key.",
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    fn current() -> EffectiveKey {
        EffectiveKey {
            id: 1,
            parent_id: None,
            user_id: 1,
            kind: ApiKey::TYPE_CLIENT.to_owned(),
            identifier: "x".repeat(16),
            name: "key".to_owned(),
            permissions: strings(&["account.api_keys.*", "server.read"]),
            allowed_ips: None,
            ancestor_ip_allowlists: Vec::new(),
            allowed_servers: None,
            rate_limit: None,
            expires_at: None,
            revoked_at: None,
        }
    }

    fn changes() -> ApiKeyChanges {
        ApiKeyChanges {
            permissions: Some(strings(&["server.read"])),
            ..ApiKeyChanges::default()
        }
    }

    #[test]
    fn an_unconstrained_key_only_limits_permissions_and_its_default_rate() {
        let key = current();
        assert_eq!(validate_delegated_key_envelope(&key, "client", &changes(), true), None);

        let mut wider = changes();
        wider.permissions = Some(strings(&["backup.create"]));
        assert_eq!(
            validate_delegated_key_envelope(&key, "client", &wider, true),
            Some("Cannot grant permissions beyond the authenticating API key.")
        );

        let mut fast = changes();
        fast.rate_limit = Some(Some(key.effective_rate_limit() + 1));
        assert_eq!(
            validate_delegated_key_envelope(&key, "client", &fast, true),
            Some("Cannot exceed the effective rate limit of the authenticating API key.")
        );
        fast.rate_limit = Some(Some(key.effective_rate_limit()));
        assert_eq!(validate_delegated_key_envelope(&key, "client", &fast, true), None);
    }

    #[test]
    fn constraints_must_be_passed_on_when_creating_but_only_when_sent_on_update() {
        let mut key = current();
        key.allowed_servers = Some(vec![3]);
        key.allowed_ips = Some(strings(&["203.0.113.0/24"]));
        key.expires_at = Some("2030-01-01T00:00:00Z".parse().unwrap());
        key.rate_limit = Some(20);

        // Leaving everything out of an update changes nothing, so it passes.
        assert_eq!(validate_delegated_key_envelope(&key, "client", &changes(), false), None);
        // Leaving the server scope out of a create would widen it.
        assert_eq!(
            validate_delegated_key_envelope(&key, "client", &changes(), true),
            Some("Cannot scope an API key to servers outside the authenticating API key.")
        );

        let mut inside = changes();
        inside.allowed_servers = Some(Some(vec![3]));
        inside.allowed_ips = Some(Some(strings(&["203.0.113.128/25"])));
        inside.expires_at = Some(Some("2029-01-01T00:00:00Z".parse().unwrap()));
        inside.rate_limit = Some(Some(20));
        assert_eq!(validate_delegated_key_envelope(&key, "client", &inside, true), None);
        // Application keys have no server scope to check.
        let mut app_key = key.clone();
        app_key.kind = ApiKey::TYPE_APPLICATION.to_owned();
        let mut no_servers = inside.clone();
        no_servers.allowed_servers = None;
        no_servers.permissions = None;
        assert_eq!(
            validate_delegated_key_envelope(&app_key, "application", &no_servers, true),
            None
        );

        let mut servers = inside.clone();
        servers.allowed_servers = Some(Some(vec![3, 4]));
        assert!(validate_delegated_key_envelope(&key, "client", &servers, true).is_some());
        servers.allowed_servers = Some(None);
        assert!(validate_delegated_key_envelope(&key, "client", &servers, false).is_some());

        let mut ips = inside.clone();
        ips.allowed_ips = Some(Some(strings(&["203.0.114.5"])));
        assert_eq!(
            validate_delegated_key_envelope(&key, "client", &ips, true),
            Some("Cannot scope an API key outside the authenticating API key IP allowlist.")
        );
        ips.allowed_ips = Some(Some(Vec::new()));
        assert!(validate_delegated_key_envelope(&key, "client", &ips, true).is_some());
        ips.allowed_ips = Some(None);
        assert!(validate_delegated_key_envelope(&key, "client", &ips, false).is_some());

        let mut expiry = inside.clone();
        expiry.expires_at = Some(Some("2031-01-01T00:00:00Z".parse().unwrap()));
        assert_eq!(
            validate_delegated_key_envelope(&key, "client", &expiry, true),
            Some("Cannot extend an API key beyond the expiration of the authenticating API key.")
        );
        expiry.expires_at = Some(None);
        assert!(validate_delegated_key_envelope(&key, "client", &expiry, false).is_some());

        let mut rate = inside.clone();
        rate.rate_limit = Some(Some(21));
        assert_eq!(
            validate_delegated_key_envelope(&key, "client", &rate, true),
            Some("Cannot exceed the rate limit of the authenticating API key.")
        );
        rate.rate_limit = Some(None);
        assert!(validate_delegated_key_envelope(&key, "client", &rate, false).is_some());
    }

    #[test]
    fn ancestor_allowlists_constrain_and_empty_ones_forbid_delegation() {
        let mut key = current();
        key.ancestor_ip_allowlists = vec![strings(&["203.0.113.128/25"])];
        let mut request = changes();
        request.allowed_ips = Some(Some(strings(&["203.0.113.0/24"])));
        assert!(validate_delegated_key_envelope(&key, "client", &request, true).is_some());
        request.allowed_ips = Some(Some(strings(&["203.0.113.130"])));
        assert_eq!(validate_delegated_key_envelope(&key, "client", &request, true), None);

        key.ancestor_ip_allowlists = vec![Vec::new()];
        assert_eq!(
            validate_delegated_key_envelope(&key, "client", &request, false),
            Some("An API key with an empty IP allowlist cannot delegate IP access.")
        );
    }
}
