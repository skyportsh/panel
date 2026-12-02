//! The API reference page (`/docs/api`), a web route outside the `/api` prefix.

use laravel::routing::Router;

use crate::http::handlers::api::docs;
use crate::http::middleware::throttle_api_docs;

pub fn routes(route: &mut Router) {
    route.get("/docs/api", docs::show).middleware(throttle_api_docs);
}
