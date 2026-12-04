//! The Client API's server backups (the PHP panel's `Api\V1\Client\ServerBackupController`), over
//! `services::server_backups` and `daemon::backups`.

use laravel::http::Download;
use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::{Map, json};

use super::resource;
use super::resources::backup_attributes;
use super::server_access::authorize_server_access;
use super::support::{collection_response, empty_response, error_response, not_found, paginate_query, query_filled};
use crate::daemon;
use crate::models::{Backup, Server};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::server_backups;

pub const NOT_FOUND: &str = "The requested backup could not be found.";

/// The `{backup}` of the route: a `404` when it doesn't exist.
async fn find(id: i64) -> laravel::Result<Backup> {
    Backup::find(id).await?.ok_or_else(|| laravel::abort(404))
}

/// The `404` PHP gives for another server's backup.
fn ensure_owned(server: &Server, backup: &Backup) -> laravel::Result<()> {
    if backup.server_id == server.id {
        Ok(())
    } else {
        Err(not_found(NOT_FOUND))
    }
}

/// `GET /api/v1/client/servers/{server}/backups`: newest first, filtered by `?status=`, with the
/// server's `backup_limit` in `meta`.
pub async fn index(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "backup.read").await?;

    let mut query = Backup::query().filter(Backup::server_id.eq(server.id));
    if let Some(status) = query_filled(&request, "status") {
        query = query.filter(Backup::status.eq(status));
    }
    let page = paginate_query(query.order_by(Backup::id.desc()), &request).await?;
    let mut meta = Map::new();
    meta.insert("backup_limit".into(), json!(server.backup_limit));

    Ok(collection_response(page, "backup", backup_attributes, Some(meta)))
}

#[laravel::input]
#[validate(anyone)]
pub struct StoreBackup {
    #[validate(required, max_length(255))]
    name: String,
}

/// `POST /api/v1/client/servers/{server}/backups`: records the backup and asks skyportd to make it.
pub async fn store(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "backup.create").await?;
    let input: StoreBackup = request.validate().await?;

    let backup = server_backups::create(&server, &input.name).await?;

    Ok(resource(
        "backup",
        backup_attributes(&backup),
        StatusCode::CREATED,
        None,
    ))
}

/// `GET /api/v1/client/servers/{server}/backups/{backup}`.
pub async fn show(auth: ApiAuth, server: Server, Params((_, backup)): Params<(i64, i64)>) -> laravel::Result<Response> {
    let backup = find(backup).await?;
    authorize_server_access(&auth, &server, "backup.read").await?;
    ensure_owned(&server, &backup)?;

    Ok(resource("backup", backup_attributes(&backup), StatusCode::OK, None))
}

/// `GET /api/v1/client/servers/{server}/backups/{backup}/download`: streams the archive from
/// skyportd as `{name}.tar.gz` (or redirects to S3 for a backup kept there), or a `502` when the
/// archive can't be reached.
pub async fn download(
    auth: ApiAuth,
    server: Server,
    Params((_, backup)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let backup = find(backup).await?;
    authorize_server_access(&auth, &server, "backup.download").await?;
    ensure_owned(&server, &backup)?;
    if backup.status != "completed" {
        return Err(laravel::abort_with(422, "This backup is not ready for download."));
    }
    // An S3 archive is downloaded from the bucket through a short-lived link.
    if backup.disk == "s3" {
        return Ok(
            match server_backups::s3_download_url(&backup, server_backups::DOWNLOAD_URL_SECONDS).await? {
                Ok(url) => Redirect::to(url).into_response(),
                Err(message) => error_response("StorageUnavailable", StatusCode::BAD_GATEWAY, &message, None),
            },
        );
    }

    Ok(match daemon::backups::download(&server, &backup).await? {
        Ok(stream) => Download::try_stream(format!("{}.tar.gz", backup.name), stream.chunks())
            .content_type("application/gzip")
            .with_header("x-content-type-options", "nosniff")
            .into_response(),
        Err(message) => error_response("DaemonUnavailable", StatusCode::BAD_GATEWAY, message, None),
    })
}

/// `POST /api/v1/client/servers/{server}/backups/{backup}/restore`: the backup, now restoring.
pub async fn restore(
    auth: ApiAuth,
    server: Server,
    Params((_, backup)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let backup = find(backup).await?;
    authorize_server_access(&auth, &server, "backup.restore").await?;
    ensure_owned(&server, &backup)?;

    let restoring = server_backups::restore(&server, backup.id).await?;

    Ok(resource("backup", backup_attributes(&restoring), StatusCode::OK, None))
}

/// `DELETE /api/v1/client/servers/{server}/backups/{backup}`.
pub async fn destroy(
    auth: ApiAuth,
    server: Server,
    Params((_, backup)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let backup = find(backup).await?;
    authorize_server_access(&auth, &server, "backup.delete").await?;
    ensure_owned(&server, &backup)?;

    server_backups::delete(&server, backup.id).await?;

    Ok(empty_response())
}
