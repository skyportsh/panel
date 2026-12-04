//! `POST /api/daemon/servers/{server}/backups/{backup}/upload`: skyportd made an archive for a
//! backup kept in S3 and asks where to upload it. The panel starts a multipart upload and answers
//! with a presigned URL per part, and the URLs that complete or abort it.

use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::ValidRequest;
use serde_json::json;

use super::{authenticated_node, daemon_secret, message};
use crate::models::{Backup, Server};
use crate::services::app_settings;
use crate::services::s3::{self, SigningTime};
use crate::services::server_backups::S3_NOT_CONFIGURED;

/// How long the node has to upload every part and complete the upload.
const UPLOAD_URL_SECONDS: u64 = 12 * 60 * 60;

#[laravel::input]
#[validate(anyone)]
pub struct BackupUpload {
    #[validate(required, uuid)]
    pub uuid: String,
    #[validate(required, max_length(50))]
    pub version: String,
    #[validate(required, min_value(1))]
    pub protocol_version: i64,
    /// Bytes of the archive; S3 takes at most 10,000 parts of 5 GiB.
    #[validate(required, min_value(0), max_value(50_000_000_000_000_i64))]
    pub size: i64,
}

pub async fn store(
    server: Server,
    laravel::routing::Params((_, backup_uuid)): laravel::routing::Params<(i64, String)>,
    input: ValidRequest<BackupUpload>,
) -> laravel::Result<Response> {
    let secret = daemon_secret(input.request());
    let (input, _) = input.into_parts();
    let node = match authenticated_node(secret, &input.uuid, input.protocol_version).await? {
        Ok(node) => node,
        Err(response) => return Ok(response),
    };
    if server.node_id != node.id {
        return Ok(message(
            StatusCode::FORBIDDEN,
            "The server does not belong to this node.",
        ));
    }

    let backup = Backup::query()
        .filter(Backup::server_id.eq(server.id))
        .get()
        .await?
        .into_iter()
        .find(|backup| backup.uuid.to_string().eq_ignore_ascii_case(&backup_uuid));
    let Some(mut backup) = backup else {
        return Ok(message(StatusCode::NOT_FOUND, "Backup not found."));
    };
    if backup.disk != "s3" || backup.status != "creating" {
        return Ok(message(
            StatusCode::CONFLICT,
            "This backup is not waiting for an upload to S3.",
        ));
    }

    let settings = app_settings::current().await?;
    let Some(config) = settings.s3_config() else {
        return Ok(message(StatusCode::UNPROCESSABLE_ENTITY, S3_NOT_CONFIGURED));
    };
    let key = settings.s3_object_key(server.id, &backup.uuid.to_string());

    // A retried upload replaces the one started before.
    if let Some(previous) = backup.upload_id.clone() {
        let _ = config.abort_multipart_upload(&key, &previous).await;
    }
    let upload_id = match config.create_multipart_upload(&key).await {
        Ok(upload_id) => upload_id,
        Err(error) => return Ok(message(StatusCode::BAD_GATEWAY, &error)),
    };
    update!(backup {
        upload_id: Some(upload_id.clone())
    })
    .await?;

    let size = u64::try_from(input.size).unwrap_or_default();
    let part_size = s3::part_size_for(size);
    let time = SigningTime::now();
    let presign = |method: &str, query: &[(&str, &str)]| config.presign(method, &key, query, UPLOAD_URL_SECONDS, &time);

    let mut parts = Vec::new();
    for number in 1..=s3::part_count(size, part_size) {
        let number = number.to_string();
        match presign("PUT", &[("partNumber", &number), ("uploadId", &upload_id)]) {
            Ok(url) => parts.push(url),
            Err(error) => return Ok(message(StatusCode::UNPROCESSABLE_ENTITY, &error)),
        }
    }
    let (Ok(complete_url), Ok(abort_url)) = (
        presign("POST", &[("uploadId", &upload_id)]),
        presign("DELETE", &[("uploadId", &upload_id)]),
    ) else {
        return Ok(message(StatusCode::UNPROCESSABLE_ENTITY, "The S3 endpoint is invalid."));
    };

    Ok(Json(json!({
        "part_size": part_size,
        "parts": parts,
        "complete_url": complete_url,
        "abort_url": abort_url,
    }))
    .into_response())
}
