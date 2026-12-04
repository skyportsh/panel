//! Backup calls on skyportd (the daemon half of PHP's `ServerBackupService`).

use laravel::http::Method;
use laravel::http::client::StreamedResponse;
use laravel::time::ToSpan;
use serde_json::json;

use super::{DaemonClient, DaemonError};
use crate::models::{Backup, Server};

/// Tells the daemon to `create`, `restore` or `delete` a backup, with `extra` fields (the storage,
/// and a download URL for an S3 restore). Failures are ignored, as in PHP: the daemon picks pending
/// backups up when it's back.
pub async fn dispatch(server: &Server, backup: &Backup, action: &str, extra: serde_json::Value) -> laravel::Result<()> {
    let daemon = match DaemonClient::for_server(server).await {
        Ok(daemon) => daemon,
        Err(DaemonError::Other(error)) => return Err(error),
        Err(_) => return Ok(()),
    };
    let mut fields = json!({
        "action": action,
        "backup_id": backup.id,
        "backup_uuid": backup.uuid.to_string(),
        "backup_name": backup.name,
        "storage": backup.disk,
    });
    if let (Some(fields), serde_json::Value::Object(extra)) = (fields.as_object_mut(), extra) {
        fields.extend(extra);
    }
    let _ = daemon
        .post(&format!("/api/daemon/servers/{}/backups", server.id), fields)
        .await;

    Ok(())
}

/// Opens the backup archive's download stream, or says why it couldn't.
pub async fn download(server: &Server, backup: &Backup) -> laravel::Result<Result<StreamedResponse, &'static str>> {
    const UNREACHABLE: &str = "Could not connect to the daemon.";

    let daemon = match DaemonClient::for_server(server).await {
        Ok(daemon) => daemon,
        Err(DaemonError::Other(error)) => return Err(error),
        Err(_) => return Ok(Err(UNREACHABLE)),
    };
    let path = format!(
        "/api/daemon/servers/{}/backups/{}/download",
        server.id,
        crate::services::server_power::rawurlencode(&backup.uuid.to_string())
    );
    let Ok(request) = daemon.request(Method::GET, &path) else {
        return Ok(Err(UNREACHABLE));
    };

    Ok(
        match request.timeout(300.seconds()).query(daemon.identity()).stream().await {
            Ok(response) if response.successful() => Ok(response),
            Ok(_) | Err(laravel::http::client::Error::Status(_)) => {
                Err("Could not download the backup from the daemon.")
            }
            Err(_) => Err(UNREACHABLE),
        },
    )
}
