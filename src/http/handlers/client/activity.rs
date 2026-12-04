//! The server's activity page: what people did on it through the panel, the API, the console
//! and SFTP, newest first.

use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::models::{Server, ServerActivity, User};
use crate::services::{server_access, server_activity};
use crate::support::time::iso8601_opt;

#[laravel::query]
pub struct ActivityFilters {
    /// `panel`, `console` or `sftp`.
    source: Option<String>,
}

fn source_of(event: &str) -> &'static str {
    if event.starts_with("server:sftp.") {
        "sftp"
    } else if event.starts_with("server:") {
        "console"
    } else if event.starts_with("api.") {
        "api"
    } else {
        "panel"
    }
}

pub async fn index(
    user: Authenticated<User>,
    server: Server,
    Query(filters): Query<ActivityFilters>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("activity.read")).await?;

    let source = filters
        .source
        .as_deref()
        .filter(|source| ["panel", "api", "console", "sftp"].contains(source));
    let source_filter = source.map(|source| match source {
        "sftp" => ServerActivity::event.starts_with("server:sftp."),
        "console" => ServerActivity::event.starts_with("server:") & !ServerActivity::event.starts_with("server:sftp."),
        "api" => ServerActivity::event.starts_with("api."),
        _ => !ServerActivity::event.starts_with("server:") & !ServerActivity::event.starts_with("api."),
    });
    // Only admins see addresses, as in Pterodactyl.
    let show_ip = user.is_admin;

    let activity = ServerActivity::query()
        .with(ServerActivity::user)
        .filter(ServerActivity::server_id.eq(server.id))
        .filter(source_filter)
        .order_by(ServerActivity::id.desc())
        .paginate(25)
        .await?
        .with_query_string()
        .map(|entry: ServerActivity| -> Value {
            let properties = entry.properties.clone().unwrap_or_else(|| json!({}));
            json!({
                "id": entry.id,
                "event": entry.event,
                "source": source_of(&entry.event),
                "description": server_activity::describe(&entry.event, &properties),
                "properties": public_properties(&properties),
                "ip": if show_ip { entry.ip.clone() } else { None },
                "user": entry.user.as_ref().map(|user: &User| json!({ "id": user.id, "name": user.name, "email": user.email })),
                "created_at": iso8601_opt(entry.created_at.as_ref()),
            })
        });

    Ok(inertia::render(
        "server/activity",
        props! {
            server => json!({ "id": server.id, "name": server.name }),
            activity => activity,
            filters => json!({ "source": source.unwrap_or("all") }),
        },
    )
    .into_response())
}

/// The details worth showing: files, commands and the like, without bookkeeping keys.
fn public_properties(properties: &Value) -> Value {
    match properties {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| !matches!(key.as_str(), "description" | "impersonator_id" | "api_key_identifier"))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        ),
        _ => json!({}),
    }
}
