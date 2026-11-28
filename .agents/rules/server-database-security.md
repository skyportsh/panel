# Server Database Security

Enforces host/server credential encryption, `servers.database_limit` quota locking, SSRF host validation, password redaction, and remote database cleanup.

## When this applies

- Modifying `DatabaseHost`, `ServerDatabase`, `PdoDatabaseProvisioner`, `ServerDatabaseCleanupService`, `Admin\DatabaseHostsController`, `Client\ServerDatabasesController`, `ServerUser` (`database.*`), or `resources/js/pages/{admin,server}/databases.tsx`.

## Rules

- **CRITICAL**: NEVER expose `DatabaseHost::$password` or `DatabaseHost::$username` to client server routes, and NEVER include `ServerDatabase::$password` in `Client\ServerDatabasesController::index()` unless the user is owner/admin or has `ServerUser::PERMISSION_DATABASE_VIEW_PASSWORD`.
- **CRITICAL**: ALWAYS wrap `Client\ServerDatabasesController::store()` quota/capacity checks and row creation in `DB::transaction()` with `Server::query()->lockForUpdate()` and `DatabaseHost::query()->lockForUpdate()`, rejecting `database_limit <= 0`, node mismatches, and over-capacity hosts; dispatch `DatabaseProvisioner::createDatabase()` outside the transaction and roll back the SQL row on failure.
- **CRITICAL**: ALWAYS validate `database_hosts.host` with `ValidNodeFqdn` (`max:253`) in Form Requests and fail-closed inside `PdoDatabaseProvisioner`, and strictly validate `database`, `username`, `remote`, and alphanumeric passwords before executing MySQL DDL.
- **ALWAYS** strip host/database passwords from `PDOException` messages and logs, keep `DatabaseHost::$password` and `ServerDatabase::$password` encrypted (`'encrypted'` cast + `#[Hidden(['password'])]`), and block `DatabaseHostsController::{destroy,bulkDestroy}` when active server databases exist.
- **ALWAYS** drop remote server databases via `ServerDatabaseCleanupService` outside `DB::transaction()` during `Admin\ServersController::{destroy,bulkDestroy}` and `UserDeletionService::deleteByIds()`.
- **ALWAYS** cover `database_limit = 0` blocking, transactional quota/capacity enforcement, `database.*` + `database.view_password` subuser isolation, SSRF host rejection, and server/user deletion cleanup in `tests/Feature/ServerDatabasesTest.php` and `tests/Feature/Admin/DatabaseHostsTest.php`.
