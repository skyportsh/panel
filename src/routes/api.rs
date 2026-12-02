//! The routes under `/api`: the daemon API skyportd calls and the public API (`/api/v1`).

use laravel::routing::Router;

use crate::http::handlers::api::{account, account_api_keys, client, docs};
use crate::http::handlers::daemon;
use crate::http::middleware::{
    AuthenticateApiKey, RequireApiPermission, api_security_headers, throttle_api_docs, throttle_daemon,
};
use crate::http::middleware::record_api_activity;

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
            .middleware(record_api_activity)
            .group(|route| {
                route.get("/permissions", client::permissions);
                route
                    .get("/account", client::account)
                    .middleware(RequireApiPermission::any(&["account.read"]));
                route
                    .patch("/account", account::update)
                    .middleware(RequireApiPermission::any(&["account.update"]));
                route
                    .put("/account/password", account::update_password)
                    .middleware(RequireApiPermission::any(&["account.password"]));
                route
                    .get("/account/activity", account::activity)
                    .middleware(RequireApiPermission::any(&["account.activity.read"]));
                route
                    .get("/account/sessions", account::sessions)
                    .middleware(RequireApiPermission::any(&["account.sessions.read"]));
                route
                    .delete("/account/sessions/{session}", account::destroy_session)
                    .middleware(RequireApiPermission::any(&["account.sessions.delete"]));

                route
                    .get("/account/api-keys", account_api_keys::index)
                    .middleware(RequireApiPermission::any(&["account.api_keys.read"]));
                route
                    .post("/account/api-keys", account_api_keys::store)
                    .middleware(RequireApiPermission::any(&["account.api_keys.create"]));
                route
                    .get("/account/api-keys/{apiKey}", account_api_keys::show)
                    .middleware(RequireApiPermission::any(&["account.api_keys.read"]));
                route
                    .patch("/account/api-keys/{apiKey}", account_api_keys::update)
                    .middleware(RequireApiPermission::any(&["account.api_keys.update"]));
                route
                    .delete("/account/api-keys/{apiKey}", account_api_keys::destroy)
                    .middleware(RequireApiPermission::any(&["account.api_keys.delete"]));
            });

        // The Application API (`/api/v1/application/*`): admin keys, recorded like the Client API.
        route
            .prefix("/application")
            .middleware(AuthenticateApiKey::application())
            .middleware(record_api_activity)
            .group(|_route| {});
    });
}
