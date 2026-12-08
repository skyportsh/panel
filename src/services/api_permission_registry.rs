//! The API key permissions (the PHP panel's `ApiPermissionRegistry`): the permission groups of
//! Client and Application keys, the wildcards keys may hold, and how granted permissions expand.
//!
//! The groups (keys, labels and descriptions) are `api_permission_registry/permission_groups.json`,
//! first dumped from the PHP registry and now edited directly.

use std::collections::HashSet;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::models::ApiKey;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permission {
    pub key: String,
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionGroup {
    pub id: String,
    pub label: String,
    pub description: String,
    pub permissions: Vec<Permission>,
}

#[derive(Debug, Deserialize)]
struct Groups {
    client: Vec<PermissionGroup>,
    application: Vec<PermissionGroup>,
}

static GROUPS: LazyLock<Groups> = LazyLock::new(|| {
    serde_json::from_str(include_str!("api_permission_registry/permission_groups.json"))
        .expect("the permission groups are valid JSON")
});

/// The Client API permission groups: account and server overview, the subuser groups, and
/// workflows and interconnects.
pub fn client_permission_groups() -> &'static [PermissionGroup] {
    &GROUPS.client
}

/// The Application (admin) API permission groups.
pub fn application_permission_groups() -> &'static [PermissionGroup] {
    &GROUPS.application
}

pub fn groups_for_type(kind: &str) -> &'static [PermissionGroup] {
    if kind == ApiKey::TYPE_APPLICATION {
        application_permission_groups()
    } else {
        client_permission_groups()
    }
}

/// Every permission key of a key type, in group order.
pub fn available_permissions_for_type(kind: &str) -> Vec<&'static str> {
    groups_for_type(kind)
        .iter()
        .flat_map(|group| group.permissions.iter().map(|permission| permission.key.as_str()))
        .collect()
}

/// `*` and the group wildcards (`backup.*`, `admin.servers.*`) a key type may hold.
pub fn wildcard_tokens_for_type(kind: &str) -> Vec<String> {
    let mut wildcards = vec!["*".to_owned()];
    for key in available_permissions_for_type(kind) {
        if let Some((group, _)) = key.rsplit_once('.') {
            let wildcard = format!("{group}.*");
            if !wildcards.contains(&wildcard) {
                wildcards.push(wildcard);
            }
        }
    }
    wildcards
}

/// The permissions a new or updated key of this type may list.
pub fn allowed_input_permissions_for_type(kind: &str) -> Vec<String> {
    let mut allowed: Vec<String> = Vec::new();
    for permission in available_permissions_for_type(kind)
        .into_iter()
        .map(str::to_owned)
        .chain(wildcard_tokens_for_type(kind))
    {
        if !allowed.contains(&permission) {
            allowed.push(permission);
        }
    }
    allowed
}

/// Whether `granted` satisfies `required`: `*`, the permission itself, or a wildcard of one of its
/// parents (`admin.*` and `admin.servers.*` for `admin.servers.read`).
pub fn permissions_satisfy(granted: &[String], required: &str) -> bool {
    if granted
        .iter()
        .any(|permission| permission == "*" || permission == required)
    {
        return true;
    }

    let mut parts: Vec<&str> = required.split('.').collect();
    if parts.len() < 2 {
        return false;
    }
    parts.pop();
    while !parts.is_empty() {
        let wildcard = format!("{}.*", parts.join("."));
        if granted.contains(&wildcard) {
            return true;
        }
        parts.pop();
    }

    false
}

/// The canonical permission keys that `granted` (with wildcards) covers for a key type.
pub fn expand_granted_permissions(kind: &str, granted: &[String]) -> Vec<String> {
    available_permissions_for_type(kind)
        .into_iter()
        .filter(|permission| permissions_satisfy(granted, permission))
        .map(str::to_owned)
        .collect()
}

/// Whether every requested permission is covered by the parent key's, so a key can't create or
/// widen a key beyond its own permissions.
pub fn is_subset_of(kind: &str, requested: &[String], parent_granted: &[String]) -> bool {
    if parent_granted.iter().any(|permission| permission == "*") {
        return true;
    }

    let parent: HashSet<String> = expand_granted_permissions(kind, parent_granted).into_iter().collect();
    let requested = expand_granted_permissions(kind, requested);

    !requested.is_empty() && requested.iter().all(|permission| parent.contains(permission))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn wildcards_cover_their_group_and_descendants() {
        assert!(permissions_satisfy(&strings(&["*"]), "file.read"));
        assert!(permissions_satisfy(&strings(&["file.read"]), "file.read"));
        assert!(permissions_satisfy(&strings(&["file.*"]), "file.read"));
        assert!(permissions_satisfy(&strings(&["admin.*"]), "admin.servers.read"));
        assert!(permissions_satisfy(
            &strings(&["admin.servers.*"]),
            "admin.servers.read"
        ));
        assert!(!permissions_satisfy(&strings(&["admin.*"]), "root.manage_admins"));
        assert!(!permissions_satisfy(&strings(&["file.read"]), "file.update"));
        assert!(!permissions_satisfy(&strings(&["file"]), "file.read"));
        assert!(!permissions_satisfy(&[], "file.read"));
    }

    #[test]
    fn groups_load_and_list_wildcards() {
        let client = available_permissions_for_type(ApiKey::TYPE_CLIENT);
        assert!(client.contains(&"account.read"));
        assert!(client.contains(&"control.reinstall"));
        assert!(client.contains(&"user.create"));
        assert!(client.contains(&"activity.read"));
        assert!(!client.contains(&"admin.users.read"));

        let application = available_permissions_for_type(ApiKey::TYPE_APPLICATION);
        assert!(application.contains(&"root.manage_admins"));

        let wildcards = wildcard_tokens_for_type(ApiKey::TYPE_CLIENT);
        assert_eq!(wildcards[0], "*");
        assert!(wildcards.contains(&"file.*".to_owned()));
        assert!(wildcards.contains(&"account.api_keys.*".to_owned()));
        assert_eq!(
            wildcards.len(),
            wildcards.iter().collect::<HashSet<_>>().len(),
            "no duplicates"
        );

        let allowed = allowed_input_permissions_for_type(ApiKey::TYPE_APPLICATION);
        assert!(allowed.contains(&"admin.users.*".to_owned()));
        assert!(!allowed.contains(&"admin.*".to_owned()));
        assert!(allowed.contains(&"admin.users.read".to_owned()));
    }

    #[test]
    fn expansion_and_subsets() {
        let expanded = expand_granted_permissions(ApiKey::TYPE_CLIENT, &strings(&["file.*", "nope"]));
        assert_eq!(
            expanded,
            strings(&["file.read", "file.create", "file.update", "file.delete", "file.sftp"])
        );

        assert!(is_subset_of(
            ApiKey::TYPE_CLIENT,
            &strings(&["file.read"]),
            &strings(&["*"])
        ));
        assert!(is_subset_of(
            ApiKey::TYPE_CLIENT,
            &strings(&["file.read"]),
            &strings(&["file.*"])
        ));
        assert!(!is_subset_of(
            ApiKey::TYPE_CLIENT,
            &strings(&["file.*"]),
            &strings(&["file.read"])
        ));
        assert!(!is_subset_of(
            ApiKey::TYPE_CLIENT,
            &strings(&["bogus"]),
            &strings(&["file.read"])
        ));
    }
}
