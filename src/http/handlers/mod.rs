//! Route handlers, one module per area, mirroring the PHP panel's controllers:
//! `auth` (Fortify's routes and passkey login), `settings` (the account pages), and later
//! `admin`, `client` and `api`.

pub mod admin;
pub mod api;
pub mod auth;
pub mod client;
pub mod daemon;
pub mod home;
pub mod settings;

use laravel::validation::InvalidInput;

/// A validation error on one field, which redirects back (or answers `422` to JSON requests) like
/// PHP's `ValidationException::withMessages`.
pub fn invalid(field: &str, message: &str) -> laravel::Error {
    let mut errors = InvalidInput::new();
    errors.add(field, message);
    errors.into()
}
