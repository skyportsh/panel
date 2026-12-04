//! The Client API's file manager (the PHP panel's `Api\V1\Client\ServerFileController`): every
//! endpoint proxies to skyportd through `daemon::files`, and a daemon failure is a `422` with the
//! `DaemonFilesystemError` code.
//!
//! The endpoints with a PHP form request authorize it first, as `authorize()` does: the key must
//! reach the server and hold the permission, and the user must hold it too, or the answer is a
//! `403` ("This action is unauthorized.") before the input is looked at.

use laravel::http::UploadedFile;
use laravel::prelude::*;
use laravel::validation::{Field, InputValue, RuleError, ValidationRule};
use serde_json::{Map, Value};

use super::client_servers::{UNAUTHORIZED_ACTION, may};
use super::resource;
use super::server_access::{authorize_server_access, has_effective_server_permission};
use super::support::{error_response, query_param};
use crate::daemon::files;
use crate::models::Server;
use crate::services::api_key_authentication::ApiAuth;

/// A form request's `authorizeClientServerPermission`, as a `403` when it refuses.
async fn authorize_form(auth: &ApiAuth, server: &Server, permission: &str) -> laravel::Result<()> {
    if may(auth, server, permission).await? {
        Ok(())
    } else {
        Err(laravel::abort_with(403, UNAUTHORIZED_ACTION))
    }
}

/// `runFilesystemCall`: the daemon's answer as `object`, or its message as a `422`.
fn respond(object: &str, result: Result<Map<String, Value>, String>, status: StatusCode) -> Response {
    match result {
        Ok(attributes) => resource(object, Value::Object(attributes), status, None),
        Err(message) => error_response(
            "DaemonFilesystemError",
            StatusCode::UNPROCESSABLE_ENTITY,
            &message,
            None,
        ),
    }
}

/// A file or directory name: no `/` or `\`, with the request's own message.
struct BareName(&'static str);

impl ValidationRule for BareName {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match field.value.and_then(InputValue::as_str) {
            Some(name) if name.contains(['/', '\\']) => Err(field.reject(self.0)),
            _ => Ok(()),
        }
    }
}

/// `UpdateServerFilePermissionsRequest`'s mode: three octal digits after any leading zeros.
struct OctalMode;

/// Whether `mode` is an octal mode such as `644` or `0755` (leading zeros are ignored).
pub fn valid_mode(mode: &str) -> bool {
    let normalized = mode.trim_start_matches('0');
    let normalized = if normalized.is_empty() { "0" } else { normalized };

    normalized.len() == 3 && normalized.bytes().all(|byte| (b'0'..=b'7').contains(&byte))
}

impl ValidationRule for OctalMode {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match field.value.and_then(InputValue::as_str) {
            Some(mode) if !valid_mode(mode) => {
                Err(field.reject("Please enter a valid permission mode such as 644 or 755."))
            }
            _ => Ok(()),
        }
    }
}

/// `GET /api/v1/client/servers/{server}/files/list?path=`: a directory's entries.
pub async fn index(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "file.read").await?;
    let path = query_param(&request, "path").unwrap_or_default();
    let path = path.trim_matches('/');

    Ok(respond(
        "directory_listing",
        files::list_directory(&server, path).await?,
        StatusCode::OK,
    ))
}

/// `GET /api/v1/client/servers/{server}/files/contents?path=`: a file's contents.
pub async fn contents(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.read").await?;
    let path = query_param(&request, "path")
        .map(|path| path.trim().to_owned())
        .filter(|path| !path.is_empty());
    let Some(path) = path else {
        return Err(crate::http::handlers::invalid("path", "Please choose a file to open."));
    };
    if path.chars().count() > 4096 {
        return Err(crate::http::handlers::invalid(
            "path",
            "The path field must not be greater than 4096 characters.",
        ));
    }

    Ok(respond(
        "file_contents",
        files::read_file(&server, &path).await?,
        StatusCode::OK,
    ))
}

/// `UpdateServerFileContentsRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct UpdateContents {
    #[validate(required.message("Please choose a file to save."), max_length(4096))]
    path: String,
    #[validate(required.message("The file contents cannot be empty."))]
    contents: String,
}

/// `PUT /api/v1/client/servers/{server}/files/contents`: writes a file.
pub async fn update_contents(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.update").await?;
    let input: UpdateContents = request.validate().await?;

    Ok(respond(
        "file_write",
        files::write_file(&server, &input.path, &input.contents).await?,
        StatusCode::OK,
    ))
}

/// `StoreServerFileRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct StoreFile {
    #[validate(max_length(4096))]
    path: Option<String>,
    #[validate(
        required.message("Please enter a file name."),
        max_length(255),
        BareName("The file name cannot contain path separators.")
    )]
    name: String,
}

/// `POST /api/v1/client/servers/{server}/files/create-file`.
pub async fn store_file(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.create").await?;
    let input: StoreFile = request.validate().await?;
    let path = input.path.unwrap_or_default();

    Ok(respond(
        "file_entry",
        files::create_file(&server, &path, &input.name).await?,
        StatusCode::CREATED,
    ))
}

/// `StoreServerDirectoryRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct StoreDirectory {
    #[validate(max_length(4096))]
    path: Option<String>,
    #[validate(
        required.message("Please enter a directory name."),
        max_length(255),
        BareName("The directory name cannot contain path separators.")
    )]
    name: String,
}

/// `POST /api/v1/client/servers/{server}/files/create-folder`.
pub async fn store_directory(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.create").await?;
    let input: StoreDirectory = request.validate().await?;
    let path = input.path.unwrap_or_default();

    Ok(respond(
        "file_entry",
        files::create_directory(&server, &path, &input.name).await?,
        StatusCode::CREATED,
    ))
}

/// `DestroyServerFilesRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct DestroyFiles {
    #[validate(
        required.message("Please select at least one file or directory."),
        min_items(1).message("Please select at least one file or directory."),
        each(required, max_length(4096))
    )]
    paths: Vec<String>,
}

/// `DELETE /api/v1/client/servers/{server}/files/delete`.
pub async fn destroy(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.delete").await?;
    let input: DestroyFiles = request.validate().await?;

    Ok(respond(
        "file_delete",
        files::delete_files(&server, &input.paths).await?,
        StatusCode::OK,
    ))
}

/// `RenameServerFileRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct RenameFile {
    #[validate(required.message("Please choose a file or directory to rename."), max_length(4096))]
    path: String,
    #[validate(
        required.message("Please enter a new name."),
        max_length(255),
        BareName("The file or directory name cannot contain path separators.")
    )]
    name: String,
}

/// `PATCH /api/v1/client/servers/{server}/files/rename`.
pub async fn rename(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.update").await?;
    let input: RenameFile = request.validate().await?;

    Ok(respond(
        "file_rename",
        files::rename_file(&server, &input.path, &input.name).await?,
        StatusCode::OK,
    ))
}

/// `MoveServerFilesRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct MoveFiles {
    #[validate(
        required.message("Please choose at least one file or directory to move."),
        min_items(1).message("Please choose at least one file or directory to move."),
        each(required, max_length(4096))
    )]
    paths: Vec<String>,
    #[validate(required.message("Please choose a destination directory."), max_length(4096))]
    destination: String,
}

/// `POST /api/v1/client/servers/{server}/files/move`.
pub async fn r#move(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.update").await?;
    let input: MoveFiles = request.validate().await?;

    Ok(respond(
        "file_move",
        files::move_files(&server, &input.paths, &input.destination).await?,
        StatusCode::OK,
    ))
}

/// `CopyServerFilesRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct CopyFiles {
    #[validate(
        required.message("Please choose at least one file or directory to copy."),
        min_items(1).message("Please choose at least one file or directory to copy."),
        each(required, max_length(4096))
    )]
    paths: Vec<String>,
    #[validate(required.message("Please choose a destination directory."), max_length(4096))]
    destination: String,
}

/// `POST /api/v1/client/servers/{server}/files/copy`.
pub async fn copy(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.create").await?;
    let input: CopyFiles = request.validate().await?;

    Ok(respond(
        "file_copy",
        files::copy_files(&server, &input.paths, &input.destination).await?,
        StatusCode::OK,
    ))
}

/// `UpdateServerFilePermissionsRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct UpdatePermissions {
    #[validate(
        required.message("Please choose at least one file or directory."),
        min_items(1).message("Please choose at least one file or directory."),
        each(required, max_length(4096))
    )]
    paths: Vec<String>,
    #[validate(required.message("Please enter a permission mode."), OctalMode)]
    permissions: String,
}

/// `PATCH /api/v1/client/servers/{server}/files/permissions`.
pub async fn update_permissions(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.update").await?;
    let input: UpdatePermissions = request.validate().await?;

    Ok(respond(
        "file_permissions",
        files::update_permissions(&server, &input.paths, &input.permissions).await?,
        StatusCode::OK,
    ))
}

/// `ArchiveServerFilesRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct ArchiveFiles {
    #[validate(
        required.message("Please choose at least one file or directory to archive."),
        min_items(1).message("Please choose at least one file or directory to archive."),
        each(required, max_length(4096))
    )]
    paths: Vec<String>,
    #[validate(max_length(4096))]
    path: Option<String>,
    #[validate(
        required.message("Please enter an archive name."),
        max_length(255),
        BareName("The archive name cannot contain path separators.")
    )]
    name: String,
}

/// `POST /api/v1/client/servers/{server}/files/archive`.
pub async fn archive(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.create").await?;
    let input: ArchiveFiles = request.validate().await?;
    let path = input.path.unwrap_or_default();

    Ok(respond(
        "file_archive",
        files::create_archive(&server, &input.paths, &path, &input.name).await?,
        StatusCode::OK,
    ))
}

/// `ExtractServerArchiveRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct ExtractArchive {
    #[validate(required.message("Please choose an archive to extract."), max_length(4096))]
    path: String,
    #[validate(max_length(4096))]
    destination: Option<String>,
}

/// `POST /api/v1/client/servers/{server}/files/extract`.
pub async fn extract(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.create").await?;
    let input: ExtractArchive = request.validate().await?;
    let destination = input.destination.unwrap_or_default();

    Ok(respond(
        "file_extract",
        files::extract_archive(&server, &input.path, &destination).await?,
        StatusCode::OK,
    ))
}

/// Body of the pull endpoint.
#[laravel::input]
#[validate(anyone)]
pub struct PullFile {
    #[validate(
        required.message("Please enter the URL to download."),
        max_length(2048),
        regex(r"^(?i)https?://\S+$").message("The URL must start with http:// or https://.")
    )]
    url: String,
    #[validate(max_length(4096))]
    path: Option<String>,
    #[validate(max_length(255), BareName("The file name cannot contain path separators."))]
    name: Option<String>,
}

/// `POST /api/v1/client/servers/{server}/files/pull`: the daemon downloads `url` into `path`. It
/// may replace an existing file only when the key and the user also hold `file.update`.
pub async fn pull(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.create").await?;
    let input: PullFile = request.validate().await?;
    let overwrite = has_effective_server_permission(&auth, &server, "file.update").await?;
    let path = input.path.unwrap_or_default();
    let name = input.name.as_deref().map(str::trim).filter(|name| !name.is_empty());

    Ok(respond(
        "file_pull",
        files::pull_file(&server, input.url.trim(), &path, name, overwrite).await?,
        StatusCode::CREATED,
    ))
}

/// `UploadServerFileRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct UploadFile {
    #[validate(max_length(4096))]
    path: Option<String>,
    #[validate(
        required.message("Please choose a file to upload."),
        file,
        max_kilobytes(102400).message("Uploaded files may not be larger than 100 MB.")
    )]
    file: UploadedFile,
}

/// `POST /api/v1/client/servers/{server}/files/upload` (multipart, field `file`): streams the file
/// to the daemon. It may replace an existing file only when the key and the user also hold
/// `file.update`.
pub async fn upload(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form(&auth, &server, "file.create").await?;
    let input: UploadFile = request.validate().await?;
    let overwrite = has_effective_server_permission(&auth, &server, "file.update").await?;
    let path = input.path.unwrap_or_default();

    Ok(respond(
        "file_upload",
        files::upload_file(&server, &path, &input.file, overwrite).await?,
        StatusCode::CREATED,
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn accepts_octal_modes() {
        for mode in ["644", "0755", "00644", "777", "100"] {
            assert!(super::valid_mode(mode), "{mode}");
        }
        for mode in ["", "0", "000", "64", "1777", "888", "abc", "6444", "64a"] {
            assert!(!super::valid_mode(mode), "{mode}");
        }
    }
}
