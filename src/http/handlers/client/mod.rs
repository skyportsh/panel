//! The client server pages under `/server/{server}` and their JSON endpoints under
//! `/api/client/servers/{server}` (the PHP panel's `Client` controllers). Every handler checks the
//! user's `ServerUser` permissions through `services::server_access` first.

pub mod console;
pub mod files;

use laravel::http::{Next, Request, Response, middleware};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::models::Server;

/// The `server` prop most pages share: its ID, name and status.
pub fn server_summary(server: &Server) -> Value {
    json!({ "id": server.id, "name": server.name, "status": server.status })
}

pub const SYNC_WARNING: &str = "skyportd could not be updated automatically. This server will need to be synced later.";

/// PHP's `ServerNotFound` handling: a browser visiting a server page for a server that no longer
/// exists goes home with a warning (`303` after `PUT`/`PATCH`/`DELETE`), and the server leaves
/// the switcher's recent list. JSON and `/api/*` requests still get the `404`.
#[middleware]
pub async fn redirect_missing_server(request: Request, next: Next) -> laravel::Result<Response> {
    let Some(server_id) = request.route("server").map(str::to_owned) else {
        return Ok(next.run(request).await);
    };
    let missing = match server_id.parse::<i64>() {
        Ok(id) => Server::find(id).await?.is_none(),
        Err(_) => true,
    };
    if !missing || !request.path().starts_with("/server/") || request.expects_json() {
        return Ok(next.run(request).await);
    }

    if let Ok(session) = request.session()
        && let Ok(id) = server_id.parse::<i64>()
    {
        let mut recent: Vec<i64> = session.get("recent_server_ids").unwrap_or_default();
        recent.retain(|recent_id| *recent_id != id);
        session.put("recent_server_ids", &recent);
    }
    let status = if matches!(request.method().as_str(), "PUT" | "PATCH" | "DELETE") {
        303
    } else {
        302
    };

    Ok(Redirect::to(crate::routes::path("home", &[]))
        .status(status)
        .with("warning", "Server not found or has been deleted.")
        .into_response())
}
