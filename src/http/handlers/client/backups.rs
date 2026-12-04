//! The backups page and its actions (`ServerBackupsController`).

use laravel::auth::Authenticated;
use laravel::http::Download;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::{Value, json};

use crate::authorize_server_request;
use crate::daemon;
use crate::models::{Backup, Server, User};
use crate::services::{server_access, server_backups};
use crate::support::time::iso8601;

pub async fn index(user: Authenticated<User>, server: Server) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("backup.read")).await?;

    let backups: Vec<Value> = Backup::query()
        .filter(Backup::server_id.eq(server.id))
        .order_by(Backup::created_at.desc())
        .order_by(Backup::id.desc())
        .get()
        .await?
        .into_iter()
        .map(|backup| {
            json!({
                "id": backup.id,
                "name": backup.name,
                "uuid": backup.uuid.to_string(),
                "size_bytes": backup.size_bytes,
                "checksum": backup.checksum,
                "status": backup.status,
                "error": backup.error,
                "completed_at": backup.completed_at.as_ref().map(iso8601),
                "created_at": backup.created_at.as_ref().map(iso8601),
            })
        })
        .collect();

    Ok(inertia::render(
        "server/backups",
        props! {
            backups => backups,
            server => json!({
                "id": server.id,
                "name": server.name,
                "status": server.status,
                "backup_limit": server.backup_limit,
            }),
        },
    )
    .into_response())
}

#[laravel::input]
pub struct StoreBackup {
    #[validate(required.message("Please enter a backup name."), max_length(255))]
    name: String,
}
authorize_server_request!(StoreBackup, permission = "backup.create");

pub async fn store(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<StoreBackup>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("backup.create")).await?;
    server_backups::create(&server, &input.name).await?;

    Ok(Redirect::back()
        .with("success", "Backup is being created.")
        .into_response())
}

async fn find(id: i64) -> laravel::Result<Backup> {
    Backup::find(id).await?.ok_or_else(|| laravel::abort(404))
}

pub async fn restore(
    user: Authenticated<User>,
    server: Server,
    Params((_, backup)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    find(backup).await?;
    server_access::authorize(&user, &server, Some("backup.restore")).await?;
    server_backups::restore(&server, backup).await?;

    Ok(Redirect::back()
        .with("success", "Backup is being restored. Server files will be replaced.")
        .into_response())
}

/// Streams the archive from the daemon as `{name}.tar.gz`.
pub async fn download(
    user: Authenticated<User>,
    server: Server,
    Params((_, backup)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let backup = find(backup).await?;
    server_access::authorize(&user, &server, Some("backup.download")).await?;
    if backup.server_id != server.id {
        return Err(laravel::abort_with(422, server_backups::FOREIGN_BACKUP));
    }
    if backup.status != "completed" {
        return Err(laravel::abort_with(422, "This backup is not ready for download."));
    }
    if backup.disk == "s3" {
        return Ok(
            match server_backups::s3_download_url(&backup, server_backups::DOWNLOAD_URL_SECONDS).await? {
                Ok(url) => Redirect::to(url).into_response(),
                Err(message) => Redirect::back().with("warning", message).into_response(),
            },
        );
    }

    Ok(match daemon::backups::download(&server, &backup).await? {
        Ok(stream) => Download::try_stream(format!("{}.tar.gz", backup.name), stream.chunks())
            .content_type("application/gzip")
            .with_header("x-content-type-options", "nosniff")
            .into_response(),
        Err(message) => Redirect::back().with("warning", message).into_response(),
    })
}

pub async fn destroy(
    user: Authenticated<User>,
    server: Server,
    Params((_, backup)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    find(backup).await?;
    server_access::authorize(&user, &server, Some("backup.delete")).await?;
    server_backups::delete(&server, backup).await?;

    Ok(Redirect::back().with("success", "Backup deleted.").into_response())
}
