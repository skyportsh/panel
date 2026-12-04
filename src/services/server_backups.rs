//! Server backups (PHP's `ServerBackupService`): the panel keeps the record and quota, skyportd
//! makes, restores and deletes the archives. With the S3 driver skyportd uploads each archive
//! through presigned URLs and the panel deletes it from the bucket itself.

use laravel::db;
use laravel::model::{create, update};
use laravel::time::{Dates, ToSpan};

use crate::daemon;
use crate::http::handlers::invalid;
use crate::models::{Backup, Server};
use crate::services::app_settings;
use crate::services::s3::SigningTime;

/// How long a node has to download an archive it restores.
const RESTORE_URL_SECONDS: u64 = 6 * 60 * 60;
/// How long a browser download link stays valid.
pub const DOWNLOAD_URL_SECONDS: u64 = 5 * 60;
pub const S3_NOT_CONFIGURED: &str =
    "Backups are stored in S3, but the S3 settings are incomplete. An administrator must finish them first.";

/// A presigned link to a backup in S3, for a browser or a node to download it.
pub async fn s3_download_url(backup: &Backup, expires_seconds: u64) -> laravel::Result<Result<String, String>> {
    let settings = app_settings::current().await?;
    let Some(config) = settings.s3_config() else {
        return Ok(Err(S3_NOT_CONFIGURED.to_owned()));
    };
    let key = settings.s3_object_key(backup.server_id, &backup.uuid.to_string());

    Ok(config.presign("GET", &key, &[], expires_seconds, &SigningTime::now()))
}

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
    let settings = app_settings::current().await?;
    let disk = settings.backup_driver();
    if disk == "s3" && settings.s3_config().is_none() {
        return Err(invalid("name", S3_NOT_CONFIGURED));
    }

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
            disk: disk,
        })
        .await?;
        Ok(Ok(backup))
    })
    .await?;

    let backup = result.map_err(|message| invalid("name", &message))?;
    daemon::backups::dispatch(server, &backup, "create", serde_json::json!({})).await?;

    Ok(backup)
}

/// Marks a completed backup as restoring and asks the daemon to restore it.
pub async fn restore(server: &Server, backup_id: i64) -> laravel::Result<Backup> {
    if let Some(backup) = Backup::find(backup_id).await?
        && backup.disk == "s3"
        && app_settings::current().await?.s3_config().is_none()
    {
        return Err(laravel::abort_with(422, S3_NOT_CONFIGURED));
    }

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

    let extra = if backup.disk == "s3" {
        match s3_download_url(&backup, RESTORE_URL_SECONDS).await? {
            Ok(url) => serde_json::json!({ "download_url": url }),
            Err(message) => return Err(laravel::abort_with(422, &message)),
        }
    } else {
        serde_json::json!({})
    };
    daemon::backups::dispatch(server, &backup, "restore", extra).await?;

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

    if backup.disk == "s3" {
        delete_from_s3(&backup).await?;
        return Ok(());
    }

    daemon::backups::dispatch(server, &backup, "delete", serde_json::json!({})).await
}

/// Removes a backup's archive (and an unfinished upload of it) from the bucket. The record is
/// already gone, so a failure is only logged.
async fn delete_from_s3(backup: &Backup) -> laravel::Result<()> {
    let settings = app_settings::current().await?;
    let Some(config) = settings.s3_config() else {
        tracing::warn!(backup = %backup.uuid, "an S3 backup was deleted while S3 is not configured; its archive was left in the bucket");
        return Ok(());
    };
    let key = settings.s3_object_key(backup.server_id, &backup.uuid.to_string());
    if let Some(upload_id) = &backup.upload_id
        && let Err(error) = config.abort_multipart_upload(&key, upload_id).await
    {
        tracing::warn!(backup = %backup.uuid, %error, "could not abort an S3 upload");
    }
    if let Err(error) = config.delete_object(&key).await {
        tracing::warn!(backup = %backup.uuid, %error, "could not delete a backup from S3");
    }

    Ok(())
}
