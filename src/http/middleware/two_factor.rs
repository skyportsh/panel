use laravel::http::{Next, Request, Response, middleware};
use laravel::prelude::*;

use crate::models::User;
use crate::services::app_settings;

pub const TWO_FACTOR_REQUIRED_MESSAGE: &str =
    "Your administrator requires two-factor authentication. Set it up to continue.";

/// Where an account that must set up two-factor authentication may still go: the security page
/// and Fortify's two-factor and password-confirmation routes it uses, email verification, and
/// signing out.
const ALLOWED_PATHS: [&str; 4] = ["/settings/security", "/user/", "/email/", "/logout"];

fn is_allowed(path: &str) -> bool {
    ALLOWED_PATHS
        .iter()
        .any(|allowed| path == *allowed || (allowed.ends_with('/') && path.starts_with(allowed)))
}

/// Whether `user` has to set up two-factor authentication before using the panel.
pub async fn must_set_up_two_factor(user: &User) -> laravel::Result<bool> {
    Ok(!user.has_enabled_two_factor() && app_settings::current().await?.requires_two_factor(user.is_admin))
}

/// Sends an account the panel's two-factor requirement covers, but that hasn't set it up, to the
/// security page until it has. Admins impersonating an account aren't held up by it.
#[middleware]
pub async fn require_two_factor(request: Request, next: Next) -> laravel::Result<Response> {
    let Some(user) = request.user::<User>().await? else {
        return Ok(next.run(request).await);
    };
    if is_allowed(request.path()) || request.session()?.has("impersonator_id") || !must_set_up_two_factor(&user).await?
    {
        return Ok(next.run(request).await);
    }

    if request.expects_json() && request.header("x-inertia").is_none() {
        laravel::abort!(403, TWO_FACTOR_REQUIRED_MESSAGE);
    }

    Ok(Redirect::to("/settings/security".to_owned())
        .with("warning", TWO_FACTOR_REQUIRED_MESSAGE)
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::is_allowed;

    #[test]
    fn only_the_setup_paths_are_allowed() {
        for path in [
            "/settings/security",
            "/user/two-factor-authentication",
            "/user/confirm-password",
            "/email/verify",
            "/logout",
        ] {
            assert!(is_allowed(path), "{path} should be allowed");
        }
        for path in [
            "/",
            "/home",
            "/settings/securityx",
            "/settings/profile",
            "/admin",
            "/server/1",
            "/logoutx",
            "/users/1",
        ] {
            assert!(!is_allowed(path), "{path} should not be allowed");
        }
    }
}
