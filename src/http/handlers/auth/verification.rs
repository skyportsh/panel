use laravel::auth::{Authenticated, EmailVerification, InvalidVerificationLink, MustVerifyEmail};
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::session::Session;

use crate::http::handlers::home;
use crate::models::User;

#[laravel::auth::page(verification_notice)]
pub async fn notice(user: Authenticated<User>, session: Session) -> Response {
    if user.has_verified_email() {
        return Redirect::intended(home::index, ()).into_response();
    }

    inertia::render(
        "auth/verify-email",
        props! { status => session.get::<String>("status") },
    )
    .into_response()
}

pub async fn send(user: Authenticated<User>, verification: EmailVerification<User>) -> laravel::Result<Redirect> {
    if user.has_verified_email() {
        return Ok(Redirect::intended(home::index, ()));
    }
    verification.send_link(&user).await?;

    Ok(Redirect::back().with("status", "verification-link-sent"))
}

/// Verifies the email, then links server invitations sent to it, as the PHP panel's
/// `LinkPendingServerInvitations` listener does.
#[laravel::auth::page(verify_email)]
pub async fn verify(verification: EmailVerification<User>) -> laravel::Result<Redirect> {
    let user = match verification.verify().await {
        Ok(user) => user,
        Err(error) if error.is::<InvalidVerificationLink>() => return Err(laravel::abort(403)),
        Err(error) => return Err(error),
    };
    crate::services::server_subusers::link_pending_invitations(&user).await?;

    Ok(Redirect::to(format!("{}?verified=1", super::HOME)))
}
