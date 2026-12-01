# Server Subuser Privacy & Permissions

Enforces non-enumerating subuser additions, granular `ServerUser` permission checks, and admin-only subuser audit logging.

## When this applies

- Modifying `ServerUser`, `StoreServerUserRequest`, `UpdateServerUserRequest`, `Client\ServerUsersController`, `AuthorizesServerAccess`, `RecordUserActivity`, `Admin\AuditLogController`, `Settings\ActivityController`, `resources/js/pages/server/users.tsx`, or `resources/js/pages/admin/activity.tsx`.

## Rules

- **CRITICAL**: NEVER validate `email` with `exists:users,email`, expose `user.name` or `user.id`, or vary flash/error/UI output based on whether a target email exists in `users` on `Client\ServerUsersController::{index,store}` or `resources/js/pages/server/users.tsx`.
- **CRITICAL**: ALWAYS store normalized lowercase `email` with nullable `user_id` on `server_users`, NEVER auto-link `user_id = null` rows on unverified registration, and ALWAYS strip `admin_audit`, `target_user_id`, and `account_matched` from `Settings\ActivityController::edit()`.
- **CRITICAL**: ALWAYS enforce granular `ServerUser::PERMISSION_*` checks on client endpoints, `ServerPowerController` (per-signal, reinstall owner/admin only, never falling back to a weaker permission), `ServerWebsocketController` (`["*"]` for owner/admin, otherwise granular keys via `ServerWebsocketTokenService::daemonPermissions()`; NEVER the legacy `'power'` umbrella), and `SftpAuthController` (`file.sftp`), while retaining `LEGACY_PERMISSION_MAP` compatibility.
- **ALWAYS** attach structured `audit_context` (`server_id`, `server_name`, `target_email`, `permissions`, `outcome`, `admin_audit`) in `ServerUsersController::{store,update,destroy}` so `RecordUserActivity` logs all subuser changes for `Admin\AuditLogController`.
- **ALWAYS** cover non-enumeration (identical redirect, flash, and Inertia subuser card structure for existing vs unknown emails), `/settings/activity` redaction, granular permission enforcement, and `/admin/activity` subuser audit logging in `tests/Feature/ServerUsersTest.php`, `tests/Feature/ServerSubuserPermissionsTest.php`, and `tests/Feature/Admin/AdminActivityTest.php`.
