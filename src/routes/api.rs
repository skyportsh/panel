//! The routes under `/api`: the daemon API skyportd calls and the public API (`/api/v1`).

use laravel::routing::Router;

use crate::http::handlers::api::{client, docs};
use crate::http::handlers::daemon;
use crate::http::middleware::{
    AuthenticateApiKey, RequireApiPermission, api_security_headers, throttle_api_docs, throttle_daemon,
};

pub fn routes(route: &mut Router) {
    route.prefix("/daemon").middleware(throttle_daemon).group(|route| {
        route.post("/enroll", daemon::configuration::store);
        route.post("/heartbeat", daemon::heartbeat::store);
        route.post("/servers/{server}/runtime", daemon::server_runtime::store);
        route.get("/servers/{server}/sync", daemon::server_sync::show);
        route.post("/sftp/auth", daemon::sftp_auth::store);
    });

    route.prefix("/v1").middleware(api_security_headers).group(|route| {
        route.middleware(throttle_api_docs).group(|route| {
            route.get("/health", docs::health);
            route.get("/openapi.json", docs::schema);
        });

        route
            .prefix("/client")
            .middleware(AuthenticateApiKey::client())
            .group(|route| {
                route.get("/permissions", client::permissions);
                route
                    .get("/account", client::account)
                    .middleware(RequireApiPermission::any(&["account.read"]));
            });
    });
}
