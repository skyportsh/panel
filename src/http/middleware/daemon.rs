//! The PHP panel's `daemon` rate limiter (d241d7b): 300 requests a minute per node for requests
//! with a valid daemon secret, and 60 a minute per IP address for the rest, so random bearer
//! tokens share one bucket.

use laravel::http::middleware::Throttle;
use laravel::http::{Next, Request, Response, middleware};

use crate::services::node_configuration;

#[middleware]
pub async fn throttle_daemon(request: Request, next: Next) -> laravel::Result<Response> {
    let credential = match request.bearer_token() {
        Some(token) if !token.is_empty() => node_configuration::credential_for_secret(token).await?,
        _ => None,
    };

    let throttle = match credential {
        Some(credential) => Throttle::per_minute(300).by(format!("daemon-node:{}", credential.node_id)),
        None => Throttle::per_minute(60).by(format!("daemon-ip:{}", request.ip())),
    };

    throttle.bucket("daemon").handle(request, next).await
}
