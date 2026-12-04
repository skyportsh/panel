//! Account routes that need more than the foundation's settings pages: API keys and passkeys
//! (the PHP panel's `routes/settings.php` and the passkey login in `routes/web.php`).

use laravel::auth::{Authenticate, RedirectIfAuthenticated};
use laravel::http::middleware::Throttle;
use laravel::routing::Router;

use crate::http::handlers::auth::passkeys as passkey_login;
use crate::http::handlers::settings::{api_keys, passkeys, ssh_keys};
use crate::http::middleware::{
    forbid_api_keys_while_impersonating, forbid_passkeys_while_impersonating, forbid_ssh_keys_while_impersonating,
    require_password_confirmation,
};

pub fn routes(route: &mut Router) {
    route.middleware(RedirectIfAuthenticated).group(|route| {
        route.get("/login/passkeys/options", passkey_login::create);
        route
            .middleware(Throttle::per_minute(5).bucket("passkeys"))
            .group(|route| {
                route.post("/login/passkeys", passkey_login::store);
            });
    });

    route
        .middleware(Authenticate)
        .middleware(forbid_passkeys_while_impersonating)
        .middleware(require_password_confirmation)
        .group(|route| {
            route.get("/settings/passkeys/options", passkeys::create);
            route.post("/settings/passkeys", passkeys::store);
            route.delete("/settings/passkeys/{passkey}", passkeys::destroy);
        });

    route
        .middleware(Authenticate)
        .middleware(Throttle::per_minute(20).bucket("ssh-keys"))
        .middleware(forbid_ssh_keys_while_impersonating)
        .middleware(require_password_confirmation)
        .group(|route| {
            route.post("/settings/ssh-keys", ssh_keys::store);
            route.delete("/settings/ssh-keys/{sshKey}", ssh_keys::destroy);
        });

    route.middleware(Authenticate).group(|route| {
        route.get("/settings/api-keys", api_keys::index);

        let throttled = || Throttle::per_minute(20).bucket("api-keys");
        route
            .middleware(throttled())
            .middleware(forbid_api_keys_while_impersonating)
            .middleware(require_password_confirmation)
            .group(|route| {
                route.post("/settings/api-keys", api_keys::store);
                route.middleware(api_keys::ensure_own_client_key).group(|route| {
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
