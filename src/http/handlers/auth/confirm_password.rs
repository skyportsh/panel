use laravel::auth::{Auth, Authenticated};
use laravel::hash::Password;
use laravel::inertia;
use laravel::prelude::*;
use laravel::session::Session;
use laravel::validation::ValidRequest;

use crate::http::handlers::invalid;
use crate::models::User;
use crate::support::hashing::verify_password;

/// Where the time of the last password confirmation is kept, as Laravel names it.
pub const CONFIRMED_AT: &str = "auth.password_confirmed_at";

pub async fn show() -> Response {
    inertia::render("auth/confirm-password", ()).into_response()
}

#[laravel::input]
#[validate(authenticated)]
pub struct ConfirmPassword {
    #[validate(required)]
    password: Password,
}

pub async fn store(
    user: Authenticated<User>,
    session: Session,
    input: ValidRequest<ConfirmPassword>,
) -> laravel::Result<Response> {
    if !verify_password(input.password.as_str(), user.password.as_str()).await {
        return Err(invalid("password", "The provided password was incorrect."));
    }
    session.put(CONFIRMED_AT, laravel::now().timestamp().as_second());

    if input.request().wants_json() {
        return Ok((StatusCode::CREATED, "").into_response());
    }

    Ok(Redirect::intended(crate::http::handlers::home::index, ()).into_response())
}

/// Whether the password was confirmed within the timeout.
pub fn recently_confirmed(session: &Session, timeout_seconds: u64) -> bool {
    let confirmed_at: i64 = session.get(CONFIRMED_AT).unwrap_or(0);
    let elapsed = laravel::now().timestamp().as_second() - confirmed_at;
    elapsed >= 0 && elapsed < i64::try_from(timeout_seconds).unwrap_or(i64::MAX)
}

#[laravel::query]
pub struct StatusQuery {
    #[serde(default)]
    seconds: Option<u64>,
}

pub async fn status(_auth: Auth<User>, session: Session, query: Query<StatusQuery>) -> Json<serde_json::Value> {
    let timeout = query
        .seconds
        .unwrap_or_else(|| crate::config::Skyport::current().password_timeout);
    Json(serde_json::json!({ "confirmed": recently_confirmed(&session, timeout) }))
}
