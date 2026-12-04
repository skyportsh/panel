//! The account settings pages under `/settings` (the PHP panel's `Settings` controllers).

pub mod activity;
pub mod api_keys;
pub mod passkey_credential;
pub mod passkeys;
pub mod profile;
pub mod security;
pub mod sessions;
pub mod ssh_keys;

use laravel::inertia;
use laravel::prelude::*;

/// `/settings` redirects to the profile page, as `Route::redirect` does for every method.
pub async fn index() -> Redirect {
    Redirect::to("/settings/profile")
}

pub async fn preferences() -> Response {
    inertia::render("settings/preferences", ()).into_response()
}
