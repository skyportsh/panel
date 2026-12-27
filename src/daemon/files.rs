//! The server filesystem on skyportd. Downloads stream raw bytes, other calls return JSON.

use laravel::http::Method;
use laravel::http::UploadedFile;
use laravel::http::client::StreamedResponse;
use laravel::time::ToSpan;
use serde_json::{Map, Value, json};

use super::{DaemonClient, DaemonError};
use crate::models::Server;

/// What a file manager call returns: the daemon's JSON object, or a message for a `422`.
pub type FilesResult = laravel::Result<Result<Map<String, Value>, String>>;

const FAILED: &str = "The daemon could not complete the filesystem request.";
const NOT_AVAILABLE: &str = "The filesystem is not available for this server yet.";
const TRANSFERRING: &str = "This server is being transferred to another node. Filesystem actions are unavailable until the transfer completes.";
const UPLOAD_FAILED: &str = "The file could not be uploaded to the server.";

async fn daemon_for(server: &Server) -> laravel::Result<Result<DaemonClient, String>> {
    if server.is_transferring() {
        return Ok(Err(TRANSFERRING.to_owned()));
    }
    match DaemonClient::for_server(server).await {
        Ok(daemon) => Ok(Ok(daemon)),
        Err(DaemonError::Other(error)) => Err(error),
        Err(DaemonError::InvalidUrl(message)) => Ok(Err(message.to_owned())),
        Err(_) => Ok(Err(NOT_AVAILABLE.to_owned())),
    }
}

fn path_for(server: &Server, path: &str) -> String {
    format!("/api/daemon/servers/{}{path}", server.id)
}

async fn call(server: &Server, method: Method, path: &str, fields: Value) -> FilesResult {
    call_with_timeout(server, method, path, fields, 60).await
}

async fn call_with_timeout(server: &Server, method: Method, path: &str, fields: Value, seconds: i64) -> FilesResult {
    let daemon = match daemon_for(server).await? {
        Ok(daemon) => daemon,
        Err(message) => return Ok(Err(message)),
    };
    let request = match daemon.request(method.clone(), &path_for(server, path)) {
        Ok(request) => request.timeout(seconds.seconds()),
        Err(error) => return Ok(Err(error.to_string())),
    };
    let request = if method == Method::GET {
        request.query(daemon.with_identity(fields))
    } else {
        request.json(daemon.with_identity(fields))
    };

    match DaemonClient::send(request).await {
        Ok(response) => Ok(DaemonClient::json_object(&response)
            .map_err(|_| "The daemon returned an invalid filesystem response.".to_owned())),
        Err(DaemonError::Other(error)) => Err(error),
        Err(error) => Ok(Err(error.message_or(FAILED))),
    }
}

pub async fn list_directory(server: &Server, path: &str) -> FilesResult {
    call(server, Method::GET, "/files", json!({ "path": path })).await
}

pub async fn read_file(server: &Server, path: &str) -> FilesResult {
    call(server, Method::GET, "/files/contents", json!({ "path": path })).await
}

/// Open the original bytes, including files too large or unsuitable for the text editor.
pub async fn download(server: &Server, path: &str) -> laravel::Result<Result<StreamedResponse, String>> {
    let daemon = match daemon_for(server).await? {
        Ok(daemon) => daemon,
        Err(message) => return Ok(Err(message)),
    };
    let request = match daemon.request(Method::GET, &path_for(server, "/files/download")) {
        Ok(request) => request,
        Err(error) => return Ok(Err(error.to_string())),
    };
    let result = request
        .timeout(60.seconds())
        .query(daemon.with_identity(json!({ "path": path })))
        .stream()
        .await;

    Ok(match result {
        Ok(response) if response.status() == 200 => Ok(response),
        Ok(_) | Err(laravel::http::client::Error::Status(_)) => {
            Err("Could not download the file from the daemon.".to_owned())
        }
        Err(_) => Err("Could not connect to the daemon.".to_owned()),
    })
}

pub async fn write_file(server: &Server, path: &str, contents: &str) -> FilesResult {
    call(
        server,
        Method::PUT,
        "/files/contents",
        json!({ "path": path, "contents": contents }),
    )
    .await
}

pub async fn create_file(server: &Server, path: &str, name: &str) -> FilesResult {
    call(server, Method::POST, "/files", json!({ "path": path, "name": name })).await
}

pub async fn create_directory(server: &Server, path: &str, name: &str) -> FilesResult {
    call(
        server,
        Method::POST,
        "/files/directories",
        json!({ "path": path, "name": name }),
    )
    .await
}

pub async fn delete_files(server: &Server, paths: &[String]) -> FilesResult {
    call(server, Method::DELETE, "/files", json!({ "paths": paths })).await
}

pub async fn rename_file(server: &Server, path: &str, name: &str) -> FilesResult {
    call(
        server,
        Method::PATCH,
        "/files/rename",
        json!({ "path": path, "name": name }),
    )
    .await
}

pub async fn move_files(server: &Server, paths: &[String], destination: &str) -> FilesResult {
    call(
        server,
        Method::POST,
        "/files/move",
        json!({ "paths": paths, "destination": destination }),
    )
    .await
}

pub async fn copy_files(server: &Server, paths: &[String], destination: &str) -> FilesResult {
    call(
        server,
        Method::POST,
        "/files/copy",
        json!({ "paths": paths, "destination": destination }),
    )
    .await
}

pub async fn update_permissions(server: &Server, paths: &[String], permissions: &str) -> FilesResult {
    call(
        server,
        Method::PATCH,
        "/files/permissions",
        json!({ "paths": paths, "permissions": permissions }),
    )
    .await
}

pub async fn create_archive(server: &Server, paths: &[String], path: &str, name: &str) -> FilesResult {
    call(
        server,
        Method::POST,
        "/files/archive",
        json!({ "paths": paths, "path": path, "name": name }),
    )
    .await
}

pub async fn extract_archive(server: &Server, path: &str, destination: &str) -> FilesResult {
    call(
        server,
        Method::POST,
        "/files/extract",
        json!({ "path": path, "destination": destination }),
    )
    .await
}

/// Has the daemon download `url` into `path`, named `name` or after the URL. The daemon refuses
/// private addresses and caps a pull at 15 minutes, so the panel waits a little longer than that.
pub async fn pull_file(server: &Server, url: &str, path: &str, name: Option<&str>, overwrite: bool) -> FilesResult {
    call_with_timeout(
        server,
        Method::POST,
        "/files/pull",
        json!({ "url": url, "path": path, "name": name, "overwrite": overwrite }),
        16 * 60,
    )
    .await
}

/// Streams an uploaded file to `path` as the request body; `overwrite` lets it replace an
/// existing file (only for users who may update files).
pub async fn upload_file(server: &Server, path: &str, file: &UploadedFile, overwrite: bool) -> FilesResult {
    let daemon = match daemon_for(server).await? {
        Ok(daemon) => daemon,
        Err(message) => return Ok(Err(message)),
    };
    let request = match daemon.request(Method::POST, &path_for(server, "/files/upload")) {
        Ok(request) => request,
        Err(error) => return Ok(Err(error.to_string())),
    };

    let name = if file.client_name().is_empty() {
        file.path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        file.client_name().to_owned()
    };
    let mut query = json!({ "name": name, "path": path });
    if overwrite {
        query["overwrite"] = json!("true");
    }
    let content_type = file.content_type().unwrap_or("application/octet-stream").to_owned();
    let request = request
        .timeout(300.seconds())
        .query(daemon.with_identity(query))
        .body_file(file.path(), content_type);

    match DaemonClient::send(request).await {
        Ok(response) => Ok(Ok(match DaemonClient::json_object(&response) {
            Ok(object) if !object.is_empty() => object,
            _ => {
                let mut fallback = Map::new();
                fallback.insert("message".into(), json!("File uploaded successfully."));
                fallback.insert("ok".into(), json!(true));
                fallback
            }
        })),
        Err(DaemonError::Other(error)) => Err(error),
        Err(error) => Ok(Err(error.message_or(UPLOAD_FAILED))),
    }
}
