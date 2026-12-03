use laravel::auth::Auth;
use laravel::http::{Next, Request, Response, middleware};
use laravel::prelude::*;
use laravel::validation::InvalidInput;

use crate::http::handlers::admin::users::{IMPERSONATOR_KEY, IMPERSONATOR_TOKEN_KEY, is_valid_impersonator};
use crate::models::User;

pub const SUSPENDED_MESSAGE: &str = "This account is suspended.";

/// Signs out a suspended user, or anyone impersonating through an admin who is no longer an
/// active admin or whose credentials have been rotated, and sends them to the login page with the
/// PHP panel's error.
#[middleware]
pub async fn ensure_user_is_not_suspended(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    let Some(user) = auth.user().await? else {
        return Ok(next.run(request).await);
    };

    let session = request.session()?.clone();
    let impersonator_id: Option<i64> = session.get(IMPERSONATOR_KEY);

    if let Some(impersonator_id) = impersonator_id {
        let impersonator_token: Option<String> = session.get(IMPERSONATOR_TOKEN_KEY);
        let impersonator = User::find(impersonator_id).await?;
        if !impersonator.is_some_and(|impersonator| is_valid_impersonator(&impersonator, impersonator_token.as_deref()))
        {
            return signed_out(&session);
        }
    }

    if !user.is_suspended() {
        return Ok(next.run(request).await);
    }

    if impersonator_id.is_some() {
        // Only this device: the impersonated user's other sessions and remember cookies stay.
        return signed_out(&session);
    }

    auth.logout().await?;
    signed_out(&session)
}

fn signed_out(session: &laravel::session::Session) -> laravel::Result<Response> {
    session.invalidate()?;
    session.regenerate_token()?;
    let mut errors = InvalidInput::new();
    errors.add("email", SUSPENDED_MESSAGE);

    Ok(redirect!(crate::http::handlers::auth::login::create)
        .with_errors(errors)
        .into_response())
}
