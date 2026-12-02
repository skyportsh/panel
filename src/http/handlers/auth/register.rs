use laravel::auth::{Auth, EmailVerification};
use laravel::hash::Password;
use laravel::inertia;
use laravel::model::create;
use laravel::prelude::*;

use crate::models::User;

pub async fn create() -> Response {
    inertia::render("auth/register", ()).into_response()
}

/// The PHP panel's `CreateNewUser` rules.
#[laravel::input]
#[validate(anyone)]
pub struct Register {
    #[validate(required, max_length(255))]
    name: String,
    #[validate(required, email, max_length(255), unique(User::email))]
    #[transform(lowercase)]
    email: String,
    #[validate(required, password, confirmed)]
    password: Password,
}

pub async fn store(
    auth: Auth<User>,
    verification: EmailVerification<User>,
    Valid(input): Valid<Register>,
) -> laravel::Result<Redirect> {
    let user = create!(User {
        name: input.name,
        email: input.email,
        password: input.password
    })
    .await?;
    verification.send_link(&user).await?;
    auth.login(&user).await?;

    Ok(Redirect::intended(crate::http::handlers::home::index, ()))
}
