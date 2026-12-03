//! The public API's middleware (`/api/v1`): the PHP panel's `ApiSecurityHeaders`,
//! `AuthenticateApiKey` (`api.auth`), `RequireApiPermission` (`api.permission`), its `api-v1` and
//! `api-docs` rate limiters, and the error format of its `api/v1/*` exception renderer.

use std::sync::OnceLock;

use laravel::axum::extract::FromRequestParts;
use laravel::http::middleware::Throttle;
use laravel::http::{Middleware, Next, Request, Response, middleware};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use regex::Regex;
use serde_json::{Value, json};

use crate::config::api::Api;
use crate::services::api_key_authentication::{self, ApiAuth};
use crate::services::api_keys::parse_token;

/// The request ID an API response carries (`api_request_id`).
#[derive(Debug, Clone)]
pub struct ApiRequestId(pub String);

/// A client-supplied `X-Request-Id` when it's 1 to 64 of `[A-Za-z0-9._-]`, else a new UUID.
fn resolve_request_id(request: &Request) -> String {
    static VALID: OnceLock<Regex> = OnceLock::new();
    let valid = VALID.get_or_init(|| Regex::new(r"\A[a-zA-Z0-9._-]{1,64}\z").expect("the pattern compiles"));

    request
        .header("x-request-id")
        .filter(|provided| valid.is_match(provided))
        .map_or_else(|| laravel::str::uuid().to_string(), str::to_owned)
}

fn set_header(response: &mut Response, name: &'static str, value: &str) {
    if let Ok(value) = value.parse() {
        response.headers_mut().insert(name, value);
    }
}

/// The API's error body: a message and a list of errors with a code, status and detail.
pub fn error_response(status: StatusCode, code: &str, detail: &str) -> Response {
    (
        status,
        Json(json!({
            "message": detail,
            "errors": [{ "code": code, "status": status.as_str(), "detail": detail }],
        })),
    )
        .into_response()
}

/// Rewrites an error response from a handler or the framework in the API's error format, as the
/// PHP panel's exception renderer does for `api/v1/*`.
async fn to_api_error(response: Response) -> Response {
    let status = response.status();
    let (parts, body) = response.into_http().into_parts();
    let bytes = laravel::axum::body::to_bytes(body, 1024 * 1024)
        .await
        .unwrap_or_default();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if body.get("errors").is_some_and(Value::is_array) {
        return Response::from_http(laravel::axum::http::Response::from_parts(parts, bytes.into()));
    }

    let message = body
        .get("message")
        .and_then(Value::as_str)
        .filter(|message| !message.is_empty())
        .map(str::to_owned);
    let mut converted = match status.as_u16() {
        // `abort(422, ..)` (an `HttpException`, no field errors) rather than a validation error.
        422 if !body.get("errors").is_some_and(Value::is_object) => {
            error_response(status, "HttpException", message.as_deref().unwrap_or("Request failed."))
        }
        422 => {
            let errors: Vec<Value> = body
                .get("errors")
                .and_then(Value::as_object)
                .map(|fields| {
                    fields
                        .iter()
                        .flat_map(|(field, messages)| {
                            let messages = match messages {
                                Value::Array(messages) => messages.clone(),
                                other => vec![other.clone()],
                            };
                            messages.into_iter().map(move |detail| {
                                json!({
                                    "code": "ValidationException",
                                    "status": "422",
                                    "detail": detail.as_str().map_or_else(|| detail.to_string(), str::to_owned),
                                    "source": { "field": field },
                                })
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            (
                status,
                Json(json!({
                    "message": message.unwrap_or_else(|| "The given data was invalid.".to_owned()),
                    "errors": errors,
                })),
            )
                .into_response()
        }
        401 => {
            let mut response = error_response(
                status,
                "AuthenticationException",
                message.as_deref().unwrap_or("Unauthenticated."),
            );
            set_header(&mut response, "www-authenticate", "Bearer realm=\"Skyport API\"");
            response
        }
        403 => error_response(
            status,
            "AuthorizationException",
            message
                .as_deref()
                .filter(|message| *message != "Forbidden")
                .unwrap_or("You are not authorized to perform this action."),
        ),
        404 => error_response(
            status,
            "NotFoundHttpException",
            message
                .as_deref()
                .filter(|message| *message != "Not Found")
                // A missing route model (`ModelNotFound`) reads as PHP's `ModelNotFoundException`.
                .filter(|message| !message.starts_with("No query results for model"))
                .unwrap_or("The requested resource could not be found."),
        ),
        405 => error_response(
            status,
            "MethodNotAllowedHttpException",
            "HTTP method not allowed for this endpoint.",
        ),
        429 => (
            status,
            Json(json!({
                "message": "Too many API requests. Please slow down and respect Retry-After.",
                "errors": [{
                    "code": "TooManyRequestsHttpException",
                    "status": "429",
                    "detail": "Rate limit exceeded for this API key.",
                }],
            })),
        )
            .into_response(),
        500.. => error_response(
            status,
            "InternalServerError",
            if laravel::config().app.debug {
                message
                    .as_deref()
                    .unwrap_or("An unexpected internal server error occurred.")
            } else {
                "An unexpected internal server error occurred."
            },
        ),
        _ => error_response(status, "HttpException", message.as_deref().unwrap_or("Request failed.")),
    };

    for name in ["retry-after", "allow", "x-ratelimit-limit", "x-ratelimit-remaining"] {
        if let Some(value) = parts.headers.get(name) {
            converted.headers_mut().insert(name, value.clone());
        }
    }
    converted
}

/// `ApiSecurityHeaders` and the API error format: every `/api/v1` response carries the request ID
/// and hardening headers, and errors use the API's error body.
#[middleware]
pub async fn api_security_headers(mut request: Request, next: Next) -> laravel::Result<Response> {
    let request_id = resolve_request_id(&request);
    let secure = request.is_secure();
    request.extensions_mut().insert(ApiRequestId(request_id.clone()));

    let mut response = next.run(request).await;
    if response.status().is_client_error() || response.status().is_server_error() {
        response = to_api_error(response).await;
        set_header(&mut response, "cache-control", "no-store, private");
    }

    set_header(&mut response, "x-request-id", &request_id);
    set_header(&mut response, "x-content-type-options", "nosniff");
    set_header(&mut response, "x-frame-options", "DENY");
    set_header(&mut response, "referrer-policy", "no-referrer");
    if !response.headers().contains_key("cache-control") {
        set_header(&mut response, "cache-control", "no-store, private");
    }
    if secure {
        set_header(
            &mut response,
            "strict-transport-security",
            "max-age=31536000; includeSubDomains",
        );
    }

    Ok(response)
}

/// `api.auth:{scope}` with the `api-v1` limiter after it: authenticates the bearer key for the
/// scope, throttles repeated failures per IP and identifier, and limits each key to its rate.
#[derive(Debug, Clone, Copy)]
pub struct AuthenticateApiKey {
    scope: &'static str,
}

impl AuthenticateApiKey {
    pub const fn client() -> Self {
        Self { scope: "client" }
    }

    pub const fn application() -> Self {
        Self { scope: "application" }
    }
}

fn limit(per_minute: i64) -> Limit {
    Limit::per_minute(u32::try_from(per_minute.max(1)).unwrap_or(u32::MAX))
}

impl Middleware for AuthenticateApiKey {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let config = Api::current();
        let ip = request.ip();
        let identifier = request
            .bearer_token()
            .and_then(parse_token)
            .map(|token| token.identifier);
        let ip_key = format!("api:auth_fail:ip:{ip}");
        let id_key = identifier
            .as_ref()
            .map(|identifier| format!("api:auth_fail:id:{identifier}"));
        let ip_limit = limit(config.auth_failures_per_ip);
        let id_limit = limit(config.auth_failures_per_identifier);

        let mut retry_after = None;
        if let Err(error) = rate_limit::check(&ip_key, ip_limit).await? {
            retry_after = Some(error.retry_after().as_secs());
        }
        if let Some(id_key) = &id_key
            && let Err(error) = rate_limit::check(id_key, id_limit).await?
        {
            retry_after = Some(retry_after.unwrap_or(0).max(error.retry_after().as_secs()));
        }
        if let Some(retry_after) = retry_after {
            tracing::warn!(ip = %ip, scope = self.scope, ?identifier, "API authentication throttled due to repeated failures.");
            let message = "Too many failed API authentication attempts. Please retry later.";
            let mut response = error_response(StatusCode::TOO_MANY_REQUESTS, "TooManyRequestsHttpException", message);
            set_header(&mut response, "retry-after", &retry_after.max(1).to_string());
            return Ok(response);
        }

        let bearer = request.bearer_token().map(str::to_owned);
        let auth = match api_key_authentication::authenticate(bearer.as_deref(), Some(ip), self.scope).await? {
            Ok(auth) => auth,
            Err(failure) => {
                rate_limit::hit(&ip_key, ip_limit).await?;
                if let Some(id_key) = &id_key {
                    rate_limit::hit(id_key, id_limit).await?;
                }
                tracing::warn!(ip = %ip, scope = self.scope, status = failure.status, ?identifier, "API authentication failed.");

                return Ok(if failure.is_forbidden() {
                    error_response(StatusCode::FORBIDDEN, "AuthorizationException", &failure.message)
                } else {
                    let mut response =
                        error_response(StatusCode::UNAUTHORIZED, "AuthenticationException", &failure.message);
                    set_header(&mut response, "www-authenticate", "Bearer realm=\"Skyport API\"");
                    response
                });
            }
        };

        let throttle = Throttle::per_minute(u32::try_from(auth.key.effective_rate_limit()).unwrap_or(u32::MAX))
            .bucket("api-v1")
            .by(format!("api-key:{}", auth.key.id));
        request.extensions_mut().insert(auth);

        throttle.handle(request, next).await
    }
}

/// `api.permission:a,b`: the key needs one of the permissions.
#[derive(Debug, Clone, Copy)]
pub struct RequireApiPermission {
    permissions: &'static [&'static str],
}

impl RequireApiPermission {
    pub const fn any(permissions: &'static [&'static str]) -> Self {
        Self { permissions }
    }
}

impl Middleware for RequireApiPermission {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let Some(auth) = request.extension::<ApiAuth>() else {
            return Ok(error_response(
                StatusCode::FORBIDDEN,
                "AuthorizationException",
                "API authentication context is missing.",
            ));
        };
        if self.permissions.is_empty()
            || self
                .permissions
                .iter()
                .any(|permission| auth.key.has_permission(permission))
        {
            return Ok(next.run(request).await);
        }

        Ok(error_response(
            StatusCode::FORBIDDEN,
            "AuthorizationException",
            &format!(
                "This API key does not have the required permission ({}).",
                self.permissions.join(" or ")
            ),
        ))
    }
}

/// The `api-docs` limiter: the docs endpoints per IP.
#[middleware]
pub async fn throttle_api_docs(request: Request, next: Next) -> laravel::Result<Response> {
    let per_minute = u32::try_from(Api::current().docs_rate_limit.max(1)).unwrap_or(u32::MAX);
    let ip = request.ip();
    Throttle::per_minute(per_minute)
        .bucket("api-docs")
        .by(format!("api-docs:{ip}"))
        .handle(request, next)
        .await
}

/// Handlers take the authenticated key and its owner as an `ApiAuth` argument.
impl<S: Send + Sync> FromRequestParts<S> for ApiAuth {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut laravel::axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        parts.extensions.get::<Self>().cloned().ok_or_else(|| {
            error_response(
                StatusCode::FORBIDDEN,
                "AuthorizationException",
                "API authentication context is missing.",
            )
        })
    }
}
