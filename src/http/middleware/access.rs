//! Route middleware for who may reach a route: admins, recent password confirmation, and the
//! PHP panel's guard against changing credentials while impersonating.

use laravel::auth::Auth;
use laravel::http::{Next, Request, Response, middleware};
use laravel::prelude::*;
use serde_json::json;

use crate::http::handlers::auth::confirm_password::{self, recently_confirmed};
use crate::models::User;

/// Lets only admins through (the PHP panel's admin route group); others get a `403`.
#[middleware]
pub async fn ensure_admin(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    let admin = auth.user().await?.is_some_and(|user| user.is_admin);
    laravel::abort_unless(admin, 403)?;

    Ok(next.run(request).await)
}

/// Laravel's `password.confirm`: requests without a password confirmation in the last
/// `AUTH_PASSWORD_TIMEOUT` seconds get a `423` (JSON) or go to the confirmation page.
#[middleware]
pub async fn require_password_confirmation(request: Request, next: Next) -> laravel::Result<Response> {
    let session = request.session()?.clone();
    if recently_confirmed(&session, crate::config::Skyport::current().password_timeout) {
        return Ok(next.run(request).await);
    }

    if request.wants_json() {
        return Ok((
            StatusCode::LOCKED,
            Json(json!({ "message": "Password confirmation required." })),
        )
            .into_response());
    }

    session.put("url.intended", request.full_url());
    Ok(redirect!(confirm_password::show).into_response())
}

/// Passkeys bypass both the password and TOTP, so they can't be managed while impersonating.
#[middleware]
pub async fn forbid_passkeys_while_impersonating(request: Request, next: Next) -> laravel::Result<Response> {
    if request.session()?.has("impersonator_id") {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({ "message": "Passkeys cannot be managed while impersonating another user." })),
        )
            .into_response());
    }

    Ok(next.run(request).await)
}

/// SSH keys grant SFTP access without the password, so they can't be managed while impersonating.
#[middleware]
pub async fn forbid_ssh_keys_while_impersonating(request: Request, next: Next) -> laravel::Result<Response> {
    if request.session()?.has("impersonator_id") {
        let message = "SSH keys cannot be added or removed while impersonating another user.";
        let mut errors = laravel::validation::InvalidInput::new();
        errors.add("public_key", message);
        return Ok(Redirect::back()
            .with("warning", message)
            .with_errors(errors)
            .into_response());
    }

    Ok(next.run(request).await)
}

/// API keys can't be created or changed while impersonating.
#[middleware]
pub async fn forbid_api_keys_while_impersonating(request: Request, next: Next) -> laravel::Result<Response> {
    if request.session()?.has("impersonator_id") {
        let message = "API keys cannot be created or changed while impersonating another user.";
        let mut errors = laravel::validation::InvalidInput::new();
        errors.add("api_key", message);
        return Ok(Redirect::back()
            .with("warning", message)
            .with_errors(errors)
            .into_response());
    }

    Ok(next.run(request).await)
}
