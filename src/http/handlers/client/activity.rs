//! The server's activity page and export: what people and skyportd did on it through the panel,
//! the API, the console, SFTP, and system lifecycle/workflow/backup events, newest first.

use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde_json::json;

use crate::models::{Server, ServerActivity, User};
use crate::services::server_access;
use crate::services::server_activity::{
    ActivityFilterParams, ExportFormat, export_entries, filter_options, filtered_query, normalize_filters,
    render_export, serialize_inertia_entry,
};

#[laravel::query]
pub struct ActivityFilters {
    /// `all`, `panel`, `api`, `console`, `sftp`, or `system`.
    source: Option<String>,
    search: Option<String>,
    actor: Option<String>,
    event: Option<String>,
    range: Option<String>,
    from: Option<String>,
    to: Option<String>,
    /// Export format (`csv` or `json`); used by `export`.
    format: Option<String>,
}

impl ActivityFilters {
    fn to_params(&self) -> ActivityFilterParams {
        ActivityFilterParams {
            source: self.source.clone(),
            search: self.search.clone(),
            actor: self.actor.clone(),
            event: self.event.clone(),
            range: self.range.clone(),
            from: self.from.clone(),
            to: self.to.clone(),
        }
    }
}

pub async fn index(
    user: Authenticated<User>,
    server: Server,
    Query(query): Query<ActivityFilters>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("activity.read")).await?;

    let filters = normalize_filters(&query.to_params());
    // Only admins see or search IP addresses, as in Pterodactyl.
    let show_ip = user.is_admin;

    let activity = filtered_query(server.id, &filters, show_ip)
        .paginate(25)
        .await?
        .with_query_string()
        .map(|entry: ServerActivity| serialize_inertia_entry(&entry, show_ip));

    let options = filter_options(server.id).await?;

    Ok(inertia::render(
        "server/activity",
        props! {
            server => json!({ "id": server.id, "name": server.name }),
            activity => activity,
            filters => filters,
            filterOptions => options,
            canSeeIp => show_ip,
        },
    )
    .into_response())
}

pub async fn export(
    user: Authenticated<User>,
    server: Server,
    Query(query): Query<ActivityFilters>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("activity.read")).await?;

    let format = ExportFormat::parse(query.format.as_deref()).map_err(|message| laravel::abort_with(422, message))?;
    let filters = normalize_filters(&query.to_params());
    let show_ip = user.is_admin;

    let entries = export_entries(server.id, &filters, show_ip).await?;
    let body = render_export(&entries, format, show_ip);
    let filename = format!("server-{}-activity.{}", server.id, format.extension());

    let mut response = (StatusCode::OK, body).into_response();
    if let Ok(value) = format.content_type().parse() {
        response.headers_mut().insert("content-type", value);
    }
    if let Ok(value) = format!("attachment; filename=\"{filename}\"").parse() {
        response.headers_mut().insert("content-disposition", value);
    }
    if let Ok(value) = "nosniff".parse() {
        response.headers_mut().insert("x-content-type-options", value);
    }
    Ok(response)
}
