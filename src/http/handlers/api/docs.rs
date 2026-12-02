//! `/docs/api`, `/api/v1/health` and `/api/v1/openapi.json` (the PHP panel's `ApiDocsController`).

use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde_json::json;

use crate::config::api::{self, Api};
use crate::models::ApiKey;
use crate::services::{api_permission_registry, app_settings, openapi_specification, panel_version};

fn sha1_hex(bytes: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    hex::encode(Sha1::digest(bytes))
}

fn set_header(response: &mut Response, name: &'static str, value: &str) {
    if let Ok(value) = value.parse() {
        response.headers_mut().insert(name, value);
    }
}

/// The interactive API reference.
pub async fn show() -> laravel::Result<Response> {
    let config = Api::current();
    laravel::abort_unless(config.public_docs_enabled(), 404)?;

    let expose = config.expose_version();
    let version = if expose {
        json!(panel_version::current())
    } else {
        json!(api::VERSION)
    };
    let protocol = if expose {
        json!(panel_version::protocol())
    } else {
        json!(api::VERSION)
    };
    let mut response = inertia::render(
        "docs/api",
        props! {
            appName => app_settings::current().await?.app_name(),
            baseUrl => laravel::config().app.url.trim_end_matches('/').to_owned(),
            openApiUrl => "/api/v1/openapi.json",
            version => version,
            protocolVersion => protocol,
            rateLimits => config.rate_limits(),
            paginationConfig => json!({ "default_per_page": api::DEFAULT_PER_PAGE, "max_per_page": api::MAX_PER_PAGE }),
            endpoints => openapi_specification::catalog(),
            permissionGroups => json!({
                "client": api_permission_registry::client_permission_groups(),
                "application": api_permission_registry::application_permission_groups(),
            }),
            prefixes => json!({ "client": ApiKey::PREFIX_CLIENT, "application": ApiKey::PREFIX_APPLICATION }),
        },
    )
    .into_response();

    set_header(&mut response, "x-robots-tag", "noindex, nofollow");
    set_header(&mut response, "x-content-type-options", "nosniff");
    set_header(&mut response, "x-frame-options", "DENY");
    set_header(&mut response, "referrer-policy", "no-referrer");
    Ok(response)
}

/// The OpenAPI document, with an ETag and `304` for a matching `If-None-Match`.
pub async fn schema(request: Request) -> laravel::Result<Response> {
    let config = Api::current();
    laravel::abort_unless(config.public_docs_enabled(), 404)?;

    let document = openapi_specification::document(config.expose_version());
    let etag = format!("\"{}\"", sha1_hex(document.as_bytes()));
    let ttl = api::DOCS_CACHE_TTL_SECONDS;

    let mut response = if request.header("if-none-match") == Some(etag.as_str()) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        let mut response = (StatusCode::OK, document).into_response();
        set_header(&mut response, "content-type", "application/json");
        response
    };
    set_header(&mut response, "etag", &etag);
    set_header(&mut response, "cache-control", &format!("public, max-age={ttl}"));
    set_header(&mut response, "vary", "Accept-Encoding");
    set_header(&mut response, "x-robots-tag", "noindex, nofollow");
    Ok(response)
}

/// Readiness, with the panel and protocol versions when they're exposed.
pub async fn health() -> Response {
    let mut attributes = json!({ "status": "ok", "api_version": api::VERSION });
    if Api::current().expose_version() {
        attributes["panel_version"] = json!(panel_version::current());
        attributes["protocol_version"] = json!(panel_version::protocol());
    }

    Json(json!({ "object": "health", "attributes": attributes })).into_response()
}
