//! The file manager page and its JSON endpoints (`ServerFilesController`). Daemon failures are
//! `422` responses with the message the file manager shows.

use laravel::auth::Authenticated;
use laravel::http::{Download, UploadedFile};
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde_json::{Map, Value, json};

use super::console::unprocessable;
use crate::authorize_server_request;
use crate::daemon::files;
use crate::http::handlers::invalid;
use crate::models::{Cargo, Node, Server, User};
use crate::services::server_access;
use crate::services::server_configuration::node_online;

#[laravel::query]
pub struct DirectoryQuery {
    #[serde(default)]
    path: Option<String>,
}

pub async fn show(
    user: Authenticated<User>,
    server: Server,
    query: Query<DirectoryQuery>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.read")).await?;

    let cargo = Cargo::find_or_fail(server.cargo_id).await?;
    let node = Node::find_or_fail(server.node_id).await?;
    let path = query.path.as_deref().unwrap_or_default().trim_matches('/').to_owned();
    let (directory, error) = match files::list_directory(&server, &path).await? {
        Ok(directory) => (Some(Value::Object(directory)), None),
        Err(message) => (None, Some(message)),
    };

    Ok(inertia::render(
        "server/files",
        props! {
            directory => directory,
            directoryError => error,
            server => json!({
                "cargo": { "id": cargo.id, "name": cargo.name },
                "id": server.id,
                "name": server.name,
                "node": { "id": node.id, "name": node.name, "online": node_online(&node) },
                "status": server.status,
            }),
        },
    )
    .into_response())
}

/// The daemon's answer as JSON with `status`, or its message as a `422`.
fn respond(result: Result<Map<String, Value>, String>, status: StatusCode) -> Response {
    match result {
        Ok(body) => (status, Json(Value::Object(body))).into_response(),
        Err(message) => unprocessable(&message),
    }
}

#[laravel::query]
pub struct ContentsQuery {
    #[serde(default)]
    path: Option<String>,
}

pub async fn contents(
    user: Authenticated<User>,
    server: Server,
    query: Query<ContentsQuery>,
) -> laravel::Result<Response> {
    if !server_access::has_permission(&user, &server, "file.read").await? {
        return Err(laravel::abort_with(403, "This action is unauthorized."));
    }
    let path = file_path(&query)?;
    Ok(respond(files::read_file(&server, path).await?, StatusCode::OK))
}

fn file_path(query: &ContentsQuery) -> laravel::Result<&str> {
    let Some(path) = query.path.as_deref().filter(|path| !path.is_empty()) else {
        return Err(invalid("path", "Please choose a file to open."));
    };
    if path.chars().count() > 4096 {
        return Err(invalid(
            "path",
            "The path field must not be greater than 4096 characters.",
        ));
    }

    Ok(path)
}

pub async fn download(
    user: Authenticated<User>,
    server: Server,
    query: Query<ContentsQuery>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.read")).await?;
    let path = file_path(&query)?;
    let stream = match files::download(&server, path).await? {
        Ok(stream) => stream,
        Err(message) => return Ok(Redirect::back().with("warning", message).into_response()),
    };

    let name = path.rsplit('/').next().unwrap_or(path);
    let length = stream
        .header("content-length")
        .and_then(|value| value.parse::<u64>().ok());
    let mut download = Download::try_stream(name, stream.chunks())
        .content_type("application/octet-stream")
        .with_header("x-content-type-options", "nosniff")
        .with_header("cache-control", "private, no-store");
    if let Some(length) = length {
        download = download.with_header("content-length", length.to_string());
    }
    Ok(download.into_response())
}

#[laravel::input]
pub struct StoreFile {
    #[validate(max_length(4096))]
    path: Option<String>,
    #[validate(
        required.message("Please enter a file name."),
        max_length(255),
        not_regex(r"[/\\]").message("The file name cannot contain path separators.")
    )]
    name: String,
}
authorize_server_request!(StoreFile, permission = "file.create");

pub async fn store_file(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<StoreFile>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.create")).await?;
    let path = input.path.unwrap_or_default();

    Ok(respond(
        files::create_file(&server, &path, &input.name).await?,
        StatusCode::CREATED,
    ))
}

#[laravel::input]
pub struct StoreDirectory {
    #[validate(max_length(4096))]
    path: Option<String>,
    #[validate(
        required.message("Please enter a directory name."),
        max_length(255),
        not_regex(r"[/\\]").message("The directory name cannot contain path separators.")
    )]
    name: String,
}
authorize_server_request!(StoreDirectory, permission = "file.create");

pub async fn store_directory(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<StoreDirectory>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.create")).await?;
    let path = input.path.unwrap_or_default();

    Ok(respond(
        files::create_directory(&server, &path, &input.name).await?,
        StatusCode::CREATED,
    ))
}

#[laravel::input]
pub struct UpdateContents {
    #[validate(required.message("Please choose a file to save."), max_length(4096))]
    path: String,
    #[validate(required.message("The file contents cannot be empty."))]
    contents: String,
}
authorize_server_request!(UpdateContents, permission = "file.update");

pub async fn update_contents(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<UpdateContents>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.update")).await?;

    Ok(respond(
        files::write_file(&server, &input.path, &input.contents).await?,
        StatusCode::OK,
    ))
}

#[laravel::input]
pub struct DestroyFiles {
    #[validate(
        required.message("Please select at least one file or directory."),
        min_items(1).message("Please select at least one file or directory."),
        each(required, max_length(4096))
    )]
    paths: Vec<String>,
}
authorize_server_request!(DestroyFiles, permission = "file.delete");

pub async fn destroy(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<DestroyFiles>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.delete")).await?;

    Ok(respond(
        files::delete_files(&server, &input.paths).await?,
        StatusCode::OK,
    ))
}

#[laravel::input]
pub struct RenameFile {
    #[validate(required.message("Please choose a file or directory to rename."), max_length(4096))]
    path: String,
    #[validate(
        required.message("Please enter a new name."),
        max_length(255),
        not_regex(r"[/\\]").message("The file or directory name cannot contain path separators.")
    )]
    name: String,
}
authorize_server_request!(RenameFile, permission = "file.update");

pub async fn rename(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<RenameFile>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.update")).await?;

    Ok(respond(
        files::rename_file(&server, &input.path, &input.name).await?,
        StatusCode::OK,
    ))
}

#[laravel::input]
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
authorize_server_request!(MoveFiles, permission = "file.update");

pub async fn r#move(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<MoveFiles>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.update")).await?;

    Ok(respond(
        files::move_files(&server, &input.paths, &input.destination).await?,
        StatusCode::OK,
    ))
}

#[laravel::input]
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
authorize_server_request!(CopyFiles, permission = "file.create");

pub async fn copy(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<CopyFiles>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.create")).await?;

    Ok(respond(
        files::copy_files(&server, &input.paths, &input.destination).await?,
        StatusCode::OK,
    ))
}

#[laravel::input]
pub struct UpdatePermissions {
    #[validate(
        required.message("Please choose at least one file or directory."),
        min_items(1).message("Please choose at least one file or directory."),
        each(required, max_length(4096))
    )]
    paths: Vec<String>,
    #[validate(required.message("Please enter a permission mode."))]
    permissions: String,
}
authorize_server_request!(UpdatePermissions, permission = "file.update");

/// Whether `mode` is an octal mode such as `644` or `0755` (leading zeros are ignored).
pub fn valid_mode(mode: &str) -> bool {
    let normalized = mode.trim_start_matches('0');
    let normalized = if normalized.is_empty() { "0" } else { normalized };

    normalized.len() == 3 && normalized.bytes().all(|byte| (b'0'..=b'7').contains(&byte))
}

pub async fn update_permissions(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<UpdatePermissions>,
) -> laravel::Result<Response> {
    if !valid_mode(&input.permissions) {
        return Err(invalid(
            "permissions",
            "Please enter a valid permission mode such as 644 or 755.",
        ));
    }
    server_access::authorize(&user, &server, Some("file.update")).await?;

    Ok(respond(
        files::update_permissions(&server, &input.paths, &input.permissions).await?,
        StatusCode::OK,
    ))
}

#[laravel::input]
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
        not_regex(r"[/\\]").message("The archive name cannot contain path separators.")
    )]
    name: String,
}
authorize_server_request!(ArchiveFiles, permission = "file.create");

pub async fn archive(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<ArchiveFiles>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.create")).await?;
    let path = input.path.unwrap_or_default();

    Ok(respond(
        files::create_archive(&server, &input.paths, &path, &input.name).await?,
        StatusCode::OK,
    ))
}

#[laravel::input]
pub struct ExtractArchive {
    #[validate(required.message("Please choose an archive to extract."), max_length(4096))]
    path: String,
    #[validate(max_length(4096))]
    destination: Option<String>,
}
authorize_server_request!(ExtractArchive, permission = "file.create");

pub async fn extract(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<ExtractArchive>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.create")).await?;
    let destination = input.destination.unwrap_or_default();

    Ok(respond(
        files::extract_archive(&server, &input.path, &destination).await?,
        StatusCode::OK,
    ))
}

#[laravel::input]
pub struct PullFile {
    #[validate(
        required.message("Please enter the URL to download."),
        max_length(2048),
        regex(r"^(?i)https?://\S+$").message("The URL must start with http:// or https://.")
    )]
    url: String,
    #[validate(max_length(4096))]
    path: Option<String>,
    #[validate(
        max_length(255),
        not_regex(r"[/\\]").message("The file name cannot contain path separators.")
    )]
    name: Option<String>,
}
authorize_server_request!(PullFile, permission = "file.create");

/// Downloads a URL into the server (Pterodactyl's "pull"); it may replace an existing file only for
/// users who may also update files.
pub async fn pull(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<PullFile>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.create")).await?;
    let overwrite = server_access::has_permission(&user, &server, "file.update").await?;
    let path = input.path.unwrap_or_default();
    let name = input.name.as_deref().map(str::trim).filter(|name| !name.is_empty());

    Ok(respond(
        files::pull_file(&server, input.url.trim(), &path, name, overwrite).await?,
        StatusCode::CREATED,
    ))
}

#[laravel::input]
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
authorize_server_request!(UploadFile, permission = "file.create");

/// Uploads a file; it may replace an existing file only for users who may also update files.
pub async fn upload(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<UploadFile>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("file.create")).await?;
    let overwrite = server_access::has_permission(&user, &server, "file.update").await?;
    let path = input.path.unwrap_or_default();

    Ok(respond(
        files::upload_file(&server, &path, &input.file, overwrite).await?,
        StatusCode::CREATED,
    ))
}
