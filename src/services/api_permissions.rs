//! The PHP panel's `ApiPermissionRegistry`: the permission groups API keys are scoped with.
//!
//! `api_permissions.json` is the registry's output (`clientPermissionGroups()`, which embeds
//! `ServerUser::permissionGroups()`, and `applicationPermissionGroups()`), generated from the PHP
//! sources so labels and descriptions match exactly.

use std::sync::LazyLock;

use serde_json::Value;

use crate::models::ApiKey;

static GROUPS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("api_permissions.json")).expect("api_permissions.json should be valid JSON")
});

/// `clientPermissionGroups()`.
pub fn client_permission_groups() -> &'static Value {
    &GROUPS["client"]
}

/// `applicationPermissionGroups()`.
pub fn application_permission_groups() -> &'static Value {
    &GROUPS["application"]
}

/// `groupsForType()`: application groups for application keys, client groups otherwise.
pub fn groups_for_type(kind: &str) -> &'static Value {
    if kind == ApiKey::TYPE_APPLICATION {
        application_permission_groups()
    } else {
        client_permission_groups()
    }
}

/// `availablePermissionsForType()`: every permission key, in group order.
pub fn available_permissions_for_type(kind: &str) -> Vec<String> {
    groups_for_type(kind)
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|group| group["permissions"].as_array().into_iter().flatten())
        .filter_map(|permission| permission["key"].as_str().map(str::to_owned))
        .collect()
}

/// `wildcardTokensForType()`: `*` and each permission's `prefix.*`.
pub fn wildcard_tokens_for_type(kind: &str) -> Vec<String> {
    let mut wildcards = vec!["*".to_owned()];
    for permission in available_permissions_for_type(kind) {
        if let Some((prefix, _)) = permission.rsplit_once('.') {
            let wildcard = format!("{prefix}.*");
            if !wildcards.contains(&wildcard) {
                wildcards.push(wildcard);
            }
        }
    }
    wildcards
}

/// `allowedInputPermissionsForType()`: the permissions and wildcards a key may be given.
pub fn allowed_input_permissions_for_type(kind: &str) -> Vec<String> {
    let mut allowed = available_permissions_for_type(kind);
    for wildcard in wildcard_tokens_for_type(kind) {
        if !allowed.contains(&wildcard) {
            allowed.push(wildcard);
        }
    }
    allowed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_matches_the_php_panel() {
        let client = available_permissions_for_type(ApiKey::TYPE_CLIENT);
        let application = available_permissions_for_type(ApiKey::TYPE_APPLICATION);

        assert_eq!(client.len(), 54);
        assert_eq!(application.len(), 48);
        assert!(client.contains(&"control.reinstall".to_owned()));
        assert!(client.contains(&"user.create".to_owned()));
        assert!(client.contains(&"account.api_keys.create".to_owned()));
        assert!(application.contains(&"admin.api_keys.create".to_owned()));

        let wildcards = wildcard_tokens_for_type(ApiKey::TYPE_CLIENT);
        assert_eq!(wildcards[0], "*");
        assert!(wildcards.contains(&"account.api_keys.*".to_owned()));
        assert!(wildcards.contains(&"control.*".to_owned()));

        let allowed = allowed_input_permissions_for_type(ApiKey::TYPE_APPLICATION);
        assert!(allowed.contains(&"*".to_owned()));
        assert!(!allowed.contains(&"control.console".to_owned()));
        assert_eq!(groups_for_type("other"), client_permission_groups());
    }
}
