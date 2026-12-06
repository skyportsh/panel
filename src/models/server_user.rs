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
    "control.reinstall",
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
    "activity.read",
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

impl ServerUser {
    /// The permission groups the users page lists (PHP's `ServerUser::permissionGroups()`).
    pub fn permission_groups() -> serde_json::Value {
        serde_json::json!([
            {
                "id": "control",
                "label": "Console & Power",
                "description": "Live console output, commands, and power signals.",
                "permissions": [
                    { "key": "control.console", "label": "Console access", "description": "View console output, resource stats, and send commands." },
                    { "key": "control.start", "label": "Start server", "description": "Start the server when offline." },
                    { "key": "control.stop", "label": "Stop server", "description": "Gracefully stop a running server." },
                    { "key": "control.restart", "label": "Restart server", "description": "Restart the server process." },
                    { "key": "control.kill", "label": "Kill server", "description": "Forcibly terminate the server process." },
                    { "key": "control.reinstall", "label": "Reinstall server", "description": "Delete all server files and run the install script again." },
                ],
            },
            {
                "id": "file",
                "label": "Files & SFTP",
                "description": "File manager and SFTP operations.",
                "permissions": [
                    { "key": "file.read", "label": "Read files", "description": "Browse directories and read file contents." },
                    { "key": "file.create", "label": "Create & upload", "description": "Create files/folders, upload, copy, archive, and extract." },
                    { "key": "file.update", "label": "Edit & move", "description": "Edit contents, rename, move, and change file modes." },
                    { "key": "file.delete", "label": "Delete files", "description": "Permanently delete files and directories." },
                    { "key": "file.sftp", "label": "SFTP access", "description": "Connect to server files over SFTP." },
                ],
            },
            {
                "id": "backup",
                "label": "Backups",
                "description": "Server snapshot creation, restoration, and cleanup.",
                "permissions": [
                    { "key": "backup.read", "label": "View backups", "description": "List server backups and check their status." },
                    { "key": "backup.create", "label": "Create backups", "description": "Trigger new server backups." },
                    { "key": "backup.download", "label": "Download backups", "description": "Download completed backup archives." },
                    { "key": "backup.restore", "label": "Restore backups", "description": "Restore server files from a completed backup." },
                    { "key": "backup.delete", "label": "Delete backups", "description": "Delete server backups permanently." },
                ],
            },
            {
                "id": "database",
                "label": "Databases",
                "description": "Database creation, connection details, password rotation, and removal.",
                "permissions": [
                    { "key": "database.read", "label": "View databases", "description": "List server databases, hosts, usernames, and allowed connection hosts." },
                    { "key": "database.create", "label": "Create databases", "description": "Provision new databases within the server database limit." },
                    { "key": "database.update", "label": "Rotate passwords", "description": "Regenerate credentials for existing server databases." },
                    { "key": "database.delete", "label": "Delete databases", "description": "Permanently drop server databases and their users." },
                    { "key": "database.view_password", "label": "View passwords", "description": "Reveal and copy database passwords and full connection strings." },
                ],
            },
            {
                "id": "allocation",
                "label": "Allocations",
                "description": "Network IP and port allocation controls.",
                "permissions": [
                    { "key": "allocation.read", "label": "View allocations", "description": "View ports assigned to this server." },
                    { "key": "allocation.create", "label": "Add allocations", "description": "Claim extra port allocations for this server." },
                    { "key": "allocation.update", "label": "Set primary", "description": "Change the primary connection port." },
                    { "key": "allocation.delete", "label": "Release allocations", "description": "Remove extra allocations from this server." },
                ],
            },
            {
                "id": "firewall",
                "label": "Firewall",
                "description": "Inbound and outbound traffic filtering rules.",
                "permissions": [
                    { "key": "firewall.read", "label": "View rules", "description": "View configured firewall rules." },
                    { "key": "firewall.create", "label": "Create rules", "description": "Add new inbound or outbound firewall rules." },
                    { "key": "firewall.delete", "label": "Delete rules", "description": "Remove existing firewall rules." },
                ],
            },
            {
                "id": "settings",
                "label": "Settings & Access",
                "description": "Server configuration and subuser visibility.",
                "permissions": [
                    { "key": "settings.read", "label": "View settings", "description": "View server settings, SFTP info, and interconnects." },
                    { "key": "settings.rename", "label": "Rename server", "description": "Update the server display name." },
                    { "key": "settings.startup", "label": "Change Docker image", "description": "Update the runtime Docker image." },
                    { "key": "user.read", "label": "View subusers", "description": "View subusers assigned to this server." },
                    { "key": "activity.read", "label": "View activity", "description": "See what people did on this server: power actions, console commands, file and SFTP changes." },
                ],
            },
        ])
    }

    /// The permission a power signal needs; `reinstall` and unknown signals have none.
    pub fn permission_for_power_signal(signal: &str) -> Option<&'static str> {
        match signal {
            "start" => Some("control.start"),
            "stop" => Some("control.stop"),
            "restart" => Some("control.restart"),
            "kill" => Some("control.kill"),
            "reinstall" => Some("control.reinstall"),
            _ => None,
        }
    }

    /// Every granular permission, in the order of [`permission_groups`](Self::permission_groups).
    pub fn available_permissions() -> &'static [&'static str] {
        AVAILABLE_PERMISSIONS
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
