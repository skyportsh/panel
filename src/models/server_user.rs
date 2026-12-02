//! The `server_users` table.

use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::{Server, User};

#[model(table = "server_users")]
pub struct ServerUser {
    pub id: i64,
    pub server_id: i64,
    pub user_id: Option<i64>,
    pub email: String,
    pub permissions: serde_json::Value,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub server: BelongsTo<Server>,
    #[belongs_to]
    pub user: BelongsTo<Option<User>>,
}

#[factory(ServerUser)]
pub struct ServerUserFactory;

impl ServerUserFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<ServerUser> {
        // PHP copies the user's email; use `ServerUserFactory::for_user` to keep them in step.
        let permissions = serde_json::json!([]);
        create!(ServerUser {
            server: Server::factory(),
            user: User::factory(),
            email: fake.unique().email().to_lowercase(),
            permissions,
        })
    }
}

/// The granular permissions a subuser can hold, in the order the PHP panel's
/// `ServerUser::permissionGroups()` lists them. Area B ports the groups' labels with the users page.
pub const AVAILABLE_PERMISSIONS: &[&str] = &[
    "control.console",
    "control.start",
    "control.stop",
    "control.restart",
    "control.kill",
    "file.read",
    "file.create",
    "file.update",
    "file.delete",
    "file.sftp",
    "backup.read",
    "backup.create",
    "backup.download",
    "backup.restore",
    "backup.delete",
    "database.read",
    "database.create",
    "database.update",
    "database.delete",
    "database.view_password",
    "allocation.read",
    "allocation.create",
    "allocation.update",
    "allocation.delete",
    "firewall.read",
    "firewall.create",
    "firewall.delete",
    "settings.read",
    "settings.rename",
    "settings.startup",
    "user.read",
];

/// Umbrella permissions older panels stored, and the granular permissions each one grants.
const LEGACY_PERMISSIONS: &[(&str, &[&str])] = &[
    ("console", &["control.console"]),
    (
        "power",
        &["control.start", "control.stop", "control.restart", "control.kill"],
    ),
    (
        "files",
        &[
            "file.read",
            "file.create",
            "file.update",
            "file.delete",
            "file.sftp",
            "backup.read",
            "backup.create",
            "backup.download",
            "backup.restore",
            "backup.delete",
        ],
    ),
    (
        "allocations",
        &[
            "allocation.read",
            "allocation.create",
            "allocation.update",
            "allocation.delete",
        ],
    ),
    ("firewall", &["firewall.read", "firewall.create", "firewall.delete"]),
    ("settings", &["settings.read", "settings.rename", "settings.startup"]),
    ("users", &["user.read"]),
];

impl ServerUser {
    /// The stored permission strings; a JSON string column is decoded as PHP does.
    pub fn permission_list(&self) -> Vec<String> {
        let decoded;
        let value = match &self.permissions {
            serde_json::Value::String(raw) => {
                decoded = serde_json::from_str(raw).unwrap_or(serde_json::Value::Null);
                &decoded
            }
            other => other,
        };

        match value {
            serde_json::Value::Array(items) => items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect(),
            serde_json::Value::Object(items) => items
                .values()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn expanded_permissions(&self) -> Vec<String> {
        expand_permissions(&self.permission_list())
    }

    pub fn has_permission(&self, permission: &str) -> bool {
        let raw = self.permission_list();
        if raw.iter().any(|held| held == permission) {
            return true;
        }
        let expanded = expand_permissions(&raw);
        if expanded.iter().any(|held| held == permission) {
            return true;
        }

        LEGACY_PERMISSIONS
            .iter()
            .find(|(legacy, _)| *legacy == permission)
            .is_some_and(|(_, granular)| granular.iter().any(|g| expanded.iter().any(|held| held == g)))
    }
}

/// Expands legacy umbrella permissions into granular ones and drops unknown ones, keeping the first
/// occurrence order.
pub fn expand_permissions(permissions: &[String]) -> Vec<String> {
    let mut expanded: Vec<String> = Vec::new();
    let mut push = |permission: &str| {
        if !expanded.iter().any(|held| held == permission) {
            expanded.push(permission.to_owned());
        }
    };

    for permission in permissions {
        if let Some((_, granular)) = LEGACY_PERMISSIONS.iter().find(|(legacy, _)| legacy == permission) {
            granular.iter().for_each(|g| push(g));
        } else if AVAILABLE_PERMISSIONS.contains(&permission.as_str()) {
            push(permission);
        }
    }

    expanded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_legacy_permissions_and_drops_unknown_ones() {
        let expanded = expand_permissions(&[
            "power".to_owned(),
            "file.read".to_owned(),
            "bogus".to_owned(),
            "control.start".to_owned(),
        ]);
        assert_eq!(
            expanded,
            vec![
                "control.start",
                "control.stop",
                "control.restart",
                "control.kill",
                "file.read"
            ]
        );
    }
}
