//! Account routes that need more than the foundation's settings pages: API keys and passkeys
//! (the PHP panel's `routes/settings.php` and the passkey login in `routes/web.php`).

use laravel::auth::Authenticate;
use laravel::http::middleware::Throttle;
use laravel::routing::Router;

use crate::http::handlers::settings::api_keys;
use crate::http::middleware::{forbid_api_keys_while_impersonating, require_password_confirmation};

pub fn routes(route: &mut Router) {
    route.middleware(Authenticate).group(|route| {
        route.get("/settings/api-keys", api_keys::index);

        let throttled = || Throttle::per_minute(20).bucket("api-keys");
        route
            .middleware(throttled())
            .middleware(forbid_api_keys_while_impersonating)
            .middleware(require_password_confirmation)
            .group(|route| {
                route.post("/settings/api-keys", api_keys::store);
                route
                    .middleware(api_keys::ensure_own_client_key)
                    .group(|route| {
                        route.patch("/settings/api-keys/{apiKey}", api_keys::update);
                    });
            });
        route
            .middleware(throttled())
            .middleware(api_keys::ensure_own_client_key)
            .group(|route| {
                route.delete("/settings/api-keys/{apiKey}", api_keys::destroy);
            });
    });
}
