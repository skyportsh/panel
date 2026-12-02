use laravel::auth::Auth;
use laravel::hash::Password;
use laravel::inertia::{self, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::session::Session;

use crate::http::handlers::invalid;
use crate::models::User;
use crate::services::password_resets;

pub async fn request(session: Session) -> Response {
    inertia::render(
        "auth/forgot-password",
        props! { status => session.get::<String>("status") },
    )
    .into_response()
}

#[laravel::input]
#[validate(anyone)]
pub struct ForgotPassword {
    #[validate(required, email)]
    email: String,
}

pub async fn email(Valid(input): Valid<ForgotPassword>) -> laravel::Result<Redirect> {
    match password_resets::send_reset_link(&input.email).await? {
        Ok(()) => Ok(Redirect::back().with("status", password_resets::SENT)),
        Err(failure) => Err(invalid("email", failure.message())),
    }
}

#[laravel::query]
pub struct ResetQuery {
    #[serde(default)]
    email: Option<String>,
}

#[laravel::auth::page(reset_password)]
pub async fn reset(Params(token): Params<String>, query: Query<ResetQuery>) -> Response {
    inertia::render(
        "auth/reset-password",
        props! { email => query.email.clone(), token => token },
    )
    .into_response()
}

#[laravel::input]
#[validate(anyone)]
pub struct ResetPassword {
    #[validate(required)]
    token: String,
    #[validate(required, email)]
    email: String,
    #[validate(required, password, confirmed)]
    password: Password,
}

/// Fortify's `NewPasswordController@store` with the PHP panel's `ResetUserPassword`.
pub async fn update(_auth: Auth<User>, Valid(input): Valid<ResetPassword>) -> laravel::Result<Redirect> {
    let mut user = match password_resets::user_for_reset(&input.email, &input.token).await? {
        Ok(user) => user,
        Err(failure) => return Err(invalid("email", failure.message())),
    };

    update!(user {
        password: input.password
    })
    .await?;
    password_resets::complete_reset(&user).await?;

    Ok(redirect!(super::login::create).with("status", password_resets::RESET))
}
