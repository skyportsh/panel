use laravel::auth::{Auth, Authenticated, EmailVerification};
use laravel::hash::Password;
use laravel::inertia::{self, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::session::Session;

use crate::http::handlers::invalid;
use crate::models::User;
use crate::services::{user_deletion, user_sessions};
use crate::support::hashing::verify_password;

pub async fn edit(session: Session) -> Response {
    inertia::render(
        "settings/profile",
        props! { mustVerifyEmail => true, status => session.get::<String>("status") },
    )
    .into_response()
}

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateProfile {
    #[validate(required, max_length(255))]
    name: String,
    #[validate(required, email, max_length(255), unique(User::email, ignore = user))]
    #[transform(lowercase)]
    email: String,
    #[serde(default)]
    current_password: Option<Password>,
}

/// Saves the name and email. A new email must be verified again and signs out every other
/// session, as the PHP panel's `ProfileController@update` does.
pub async fn update(
    user: Authenticated<User>,
    session: Session,
    verification: EmailVerification<User>,
    Valid(input): Valid<UpdateProfile>,
) -> laravel::Result<Redirect> {
    let mut user = user.0;
    let email_changed = input.email != user.email.to_lowercase();

    if email_changed {
        let Some(password) = input
            .current_password
            .as_ref()
            .filter(|password| !password.as_str().is_empty())
        else {
            return Err(invalid(
                "current_password",
                "Your current password is required to change your email address.",
            ));
        };
        if !verify_password(password.as_str(), user.password.as_str()).await {
            return Err(invalid(
                "current_password",
                "The provided password does not match your current password.",
            ));
        }

        let previous_email = user.email.clone();
        update!(user {
            name: input.name,
            email: input.email,
            email_verified_at: None
        })
        .await?;
        user_sessions::revoke_all_for_email_change(user.id, Some(&session.id()), &previous_email).await?;
        verification.send_link(&user).await?;
    } else {
        update!(user { name: input.name }).await?;
    }

    Ok(redirect!(edit))
}

#[laravel::input]
#[validate(authenticated)]
pub struct DeleteProfile {
    #[validate(required)]
    password: Password,
}

pub async fn destroy(
    auth: Auth<User>,
    user: Authenticated<User>,
    Valid(input): Valid<DeleteProfile>,
) -> laravel::Result<Redirect> {
    let user = user.0;
    if !verify_password(input.password.as_str(), user.password.as_str()).await {
        return Err(invalid("password", super::security::CURRENT_PASSWORD_INCORRECT));
    }
    auth.logout().await?;
    user_deletion::delete(&user).await?;

    Ok(Redirect::to("/"))
}
