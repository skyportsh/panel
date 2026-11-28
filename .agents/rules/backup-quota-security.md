# Backup Quota Security

Enforces backup quota integrity and lifecycle locking so users cannot bypass `servers.backup_limit` via status transitions or concurrent requests.

## When this applies

- Modifying `Backup`, `Client\ServerBackupsController`, `ServerRuntimeUpdateService`, `resources/js/pages/server/backups.tsx`, or any endpoint/job that creates, restores, deletes, or counts server backups.

## Rules

- **CRITICAL**: ALWAYS count all `Backup::QUOTA_STATUSES` (`creating`, `completed`, `restoring`) against `servers.backup_limit` in both backend quota checks and frontend UI counters (`backups.tsx`). NEVER exclude `restoring` backups from quota calculations.
- **CRITICAL**: ALWAYS wrap `ServerBackupsController::store()` quota verification and row creation in `DB::transaction()` with `Server::query()->lockForUpdate()->findOrFail($server->id)` as the first query inside the transaction, and dispatch daemon HTTP calls outside the transaction.
- **CRITICAL**: ALWAYS lock the `Backup` row with `Backup::query()->lockForUpdate()->findOrFail($backup->id)` inside `DB::transaction()` in `restore()` and `destroy()`.
- **ALWAYS** block `destroy()` on active `creating` or `restoring` backups (HTTP 422) unless `updated_at` is older than `STALE_IN_PROGRESS_MINUTES` (30 minutes) for daemon-crash recovery.
- **ALWAYS** keep `failed` backups excluded from `Backup::QUOTA_STATUSES` and deletable immediately.
- **ALWAYS** cover restoring-status quota enforcement, restore-then-create bypass prevention, active-backup delete protection, and stale-backup cleanup in `tests/Feature/ServerBackupsTest.php`.
