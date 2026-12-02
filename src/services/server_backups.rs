//! Server backups (PHP's `ServerBackupService`): the panel keeps the record and quota, skyportd
//! makes, restores and deletes the archives.

use laravel::db;
use laravel::model::{create, update};
use laravel::time::{Dates, ToSpan};

use crate::daemon;
use crate::http::handlers::invalid;
use crate::models::{Backup, Server};

/// How long a backup may sit in `creating` or `restoring` before it can be deleted anyway.
pub const STALE_IN_PROGRESS_MINUTES: i64 = 30;

/// The statuses that count towards a server's backup limit (`Backup::QUOTA_STATUSES`).
pub const QUOTA_STATUSES: [&str; 3] = ["creating", "completed", "restoring"];

pub const FOREIGN_BACKUP: &str = "This backup does not belong to this server.";

async fn locked_backup(id: i64) -> laravel::Result<Backup> {
    Backup::query()
        .filter(Backup::id.eq(id))
        .lock_for_update()
        .first()
        .await?
        .ok_or_else(|| laravel::abort(404))
}

/// Records a new backup within the server's limit and asks the daemon to make it. A full quota
/// is a validation error on `name`.
pub async fn create(server: &Server, name: &str) -> laravel::Result<Backup> {
    let result = db::transaction(async |_tx| {
        let locked = Server::query()
            .filter(Server::id.eq(server.id))
            .lock_for_update()
            .first()
            .await?
            .ok_or_else(|| laravel::abort(404))?;
        if locked.backup_limit <= 0 {
            return Ok(Err("Backups are disabled for this server.".to_owned()));
        }
        let active = Backup::query()
            .filter(Backup::server_id.eq(locked.id) & Backup::status.is_in(QUOTA_STATUSES))
            .count()
            .await?;
        if i64::try_from(active).unwrap_or(i64::MAX) >= locked.backup_limit {
            return Ok(Err(format!(
                "You have reached the backup limit of {}.",
                locked.backup_limit
            )));
        }

        let backup = create!(Backup {
            server_id: locked.id,
            name: name,
            uuid: laravel::str::uuid(),
            status: "creating",
        })
        .await?;
        Ok(Ok(backup))
    })
    .await?;

    let backup = result.map_err(|message| invalid("name", &message))?;
    daemon::backups::dispatch(server, &backup, "create").await?;

    Ok(backup)
}

/// Marks a completed backup as restoring and asks the daemon to restore it.
pub async fn restore(server: &Server, backup_id: i64) -> laravel::Result<Backup> {
    let backup = db::transaction(async |_tx| {
        let mut backup = locked_backup(backup_id).await?;
        if backup.server_id != server.id {
            return Err(laravel::abort_with(422, FOREIGN_BACKUP));
        }
        if backup.status != "completed" {
            return Err(laravel::abort_with(422, "This backup is not in a completed state."));
        }
        update!(backup { status: "restoring" }).await?;
        Ok(backup)
    })
    .await?;

    daemon::backups::dispatch(server, &backup, "restore").await?;

    Ok(backup)
}

/// Deletes a backup that isn't being made or restored (unless that has stalled), and asks the
/// daemon to delete its archive.
pub async fn delete(server: &Server, backup_id: i64) -> laravel::Result<()> {
    let backup = db::transaction(async |_tx| {
        let backup = locked_backup(backup_id).await?;
        if backup.server_id != server.id {
            return Err(laravel::abort_with(422, FOREIGN_BACKUP));
        }
        let in_progress = matches!(backup.status.as_str(), "creating" | "restoring");
        let stale = backup
            .updated_at
            .as_ref()
            .is_some_and(|updated| updated.plus(STALE_IN_PROGRESS_MINUTES.minutes()).is_past());
        if in_progress && !stale {
            return Err(laravel::abort_with(
                422,
                "Cannot delete a backup while it is being created or restored.",
            ));
        }
        backup.clone().delete().await?;
        Ok(backup)
    })
    .await?;

    daemon::backups::dispatch(server, &backup, "delete").await
}
