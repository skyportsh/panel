//! The `web` routes. Each route keeps the PHP panel's URI and methods (see `manifest.rs`); group
//! middleware mirror `routes/web.php`, `routes/settings.php` and Fortify's routes.

use laravel::auth::{Authenticate, RedirectIfAuthenticated};
use laravel::http::middleware::Throttle;
use laravel::prelude::*;
use laravel::routing::Router;

use crate::http::handlers::auth::{confirm_password, login, password_reset, register, two_factor, verification};
use crate::http::handlers::{home, settings};
use crate::http::middleware::{ClientLimiter, require_password_confirmation, throttle_client};
use crate::models::User;

pub fn routes(route: &mut Router) {
    route.get("/", root);

    // Fortify: guests only.
    route.middleware(RedirectIfAuthenticated).group(|route| {
        route.get("/login", login::create);
        route.post("/login", login::store);
        route.get("/register", register::create);
        route.post("/register", register::store);
        route.get("/forgot-password", password_reset::request);
        route.post("/forgot-password", password_reset::email);
        route.get("/reset-password/{token}", password_reset::reset);
        route.post("/reset-password", password_reset::update);
        route.get("/two-factor-challenge", two_factor::challenge);
        route.post("/two-factor-challenge", two_factor::verify);
    });

    route.middleware(Authenticate).group(|route| {
        route.post("/logout", login::destroy);

        route.get("/email/verify", verification::notice);
        route
            .middleware(Throttle::per_minute(6).bucket("verification"))
            .group(|route| {
                route.post("/email/verification-notification", verification::send);
                route.get("/email/verify/{id}/{hash}", verification::verify);
            });

        route.get("/user/confirm-password", confirm_password::show);
        route.post("/user/confirm-password", confirm_password::store);
        route.get("/user/confirmed-password-status", confirm_password::status);

        route.middleware(require_password_confirmation).group(|route| {
            route.post("/user/two-factor-authentication", two_factor::enable);
            route.delete("/user/two-factor-authentication", two_factor::disable);
            route.post("/user/confirmed-two-factor-authentication", two_factor::confirm);
            route.get("/user/two-factor-qr-code", two_factor::qr_code);
            route.get("/user/two-factor-secret-key", two_factor::secret_key);
            route.get("/user/two-factor-recovery-codes", two_factor::recovery_codes);
            route.post("/user/two-factor-recovery-codes", two_factor::regenerate_recovery_codes);
        });

        route.any("/settings", settings::index);
        route.get("/settings/activity", settings::activity::edit);
        route.get("/settings/profile", settings::profile::edit);
        route.get("/settings/security", settings::security::edit);
        route.get("/settings/sessions", settings::sessions::edit);
        route.get("/settings/preferences", settings::preferences);
        route
            .middleware(Throttle::per_minute(6).bucket("profile"))
            .group(|route| {
                route.patch("/settings/profile", settings::profile::update);
                route.delete("/settings/profile", settings::profile::destroy);
                route.put("/settings/password", settings::security::update);
            });
        route
            .middleware(Throttle::per_minute(20).bucket("sessions"))
            .group(|route| {
                route.delete("/settings/sessions", settings::sessions::destroy_others);
                route.delete("/settings/sessions/{session}", settings::sessions::destroy);
            });
    });

    route
        .middleware(Authenticate)
        .middleware(throttle_client(ClientLimiter::Mutations))
        .group(|route| {
            route.get("/home", home::index);
            super::client::routes(route);
        });

    super::account::routes(route);
    super::admin::routes(route);

    route.fallback(async || laravel::abort(404));
}

/// `/` sends signed-in users home and guests to the login page.
async fn root(request: Request) -> laravel::Result<Redirect> {
    if request.user::<User>().await?.is_some() {
        return Ok(redirect!(home::index));
    }

    Ok(redirect!(login::create))
}
