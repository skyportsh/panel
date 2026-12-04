use laravel::auth::{Auth, Authenticated};
use laravel::hash::Password;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::session::Session;
use serde_json::json;

use crate::http::handlers::invalid;
use crate::models::{Passkey, User};
use crate::support::hashing::verify_password;

/// Laravel's `current_password` message.
pub const CURRENT_PASSWORD_INCORRECT: &str = "The password is incorrect.";
use crate::services::{app_settings, user_sessions};
use crate::support::time::iso8601_opt;

pub async fn edit(user: Authenticated<User>) -> laravel::Result<Response> {
    let passkeys = Passkey::query()
        .filter(Passkey::user_id.eq(user.id))
        .order_by(Passkey::created_at.desc())
        .get()
        .await?
        .into_iter()
        .map(|passkey| {
            json!({
                "created_at": iso8601_opt(passkey.created_at.as_ref()),
                "id": passkey.id,
                "last_used_at": iso8601_opt(passkey.last_used_at.as_ref()),
                "name": passkey.name,
            })
        })
        .collect::<Vec<_>>();

    Ok(inertia::render(
        "settings/security",
        props! {
            canManageTwoFactor => true,
            passkeys => passkeys,
            sshKeys => super::ssh_keys::list(user.id).await?,
            twoFactorEnabled => user.has_enabled_two_factor(),
            requiresConfirmation => true,
            twoFactorRequired => app_settings::current().await?.requires_two_factor(user.is_admin),
        },
    )
    .into_response())
}

#[laravel::input]
#[validate(authenticated)]
pub struct UpdatePassword {
    #[validate(required)]
    current_password: Password,
    #[validate(required, password, confirmed)]
    password: Password,
}

/// Changes the password and signs out every other session and remember cookie. The current
/// password is checked here rather than with `current_password`, which only knows bcrypt, so
/// accounts with the PHP panel's argon2 hashes work too.
pub async fn update(
    auth: Auth<User>,
    user: Authenticated<User>,
    session: Session,
    Valid(input): Valid<UpdatePassword>,
) -> laravel::Result<Redirect> {
    if !verify_password(input.current_password.as_str(), user.password.as_str()).await {
        return Err(invalid("current_password", CURRENT_PASSWORD_INCORRECT));
    }
    auth.update_password(&input.password).await?;
    user_sessions::revoke_all(user.id, Some(&session.id())).await?;

    Ok(Redirect::back())
}
