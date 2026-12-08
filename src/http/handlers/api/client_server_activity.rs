//! The Client API's per-server activity log and filtered export (`/api/v1/client/servers/{server}/activity`).

use laravel::prelude::*;

use super::server_access::authorize_server_access;
use super::support::{collection_response, error_response, paginate_query, query_param};
use crate::models::Server;
use crate::services::api_key_authentication::ApiAuth;
use crate::services::server_activity::{
    ActivityFilterParams, ExportFormat, export_entries, filtered_query, normalize_filters, render_export,
    serialize_api_entry,
};

fn filters_from_request(request: &Request) -> ActivityFilterParams {
    ActivityFilterParams {
        source: query_param(request, "source"),
        search: query_param(request, "search"),
        actor: query_param(request, "actor"),
        event: query_param(request, "event"),
        range: query_param(request, "range"),
        from: query_param(request, "from"),
        to: query_param(request, "to"),
    }
}

/// `GET /api/v1/client/servers/{server}/activity`: paginated newest-first activity log with
/// shared filters. IP addresses are visible and searchable only for administrators.
pub async fn index(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "activity.read").await?;

    let filters = normalize_filters(&filters_from_request(&request));
    let show_ip = auth.user.is_admin;
    let page = paginate_query(filtered_query(server.id, &filters, show_ip), &request).await?;

    Ok(collection_response(
        page,
        "server_activity",
        |entry| serialize_api_entry(entry, show_ip),
        None,
    ))
}

/// `GET /api/v1/client/servers/{server}/activity/export`: downloads up to 10,000 filtered rows as
/// CSV or JSON (`?format=csv|json`, defaulting to `json`).
pub async fn export(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "activity.read").await?;

    let format = match ExportFormat::parse(query_param(&request, "format").as_deref()) {
        Ok(format) => format,
        Err(message) => {
            return Ok(error_response(
                "ValidationError",
                StatusCode::UNPROCESSABLE_ENTITY,
                message,
                Some("format"),
            ));
        }
    };

    let filters = normalize_filters(&filters_from_request(&request));
    let show_ip = auth.user.is_admin;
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
