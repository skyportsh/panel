//! Fortify's two-factor routes: the login challenge, and enabling, confirming and disabling TOTP
//! with recovery codes from the security page.

use laravel::auth::{Auth, Authenticated};
use laravel::inertia;
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::session::Session;
use laravel::validation::{InvalidInput, ValidRequest};
use serde_json::json;

use crate::models::User;
use crate::services::{app_settings, two_factor};

pub const INVALID_CODE: &str = "The provided two factor authentication code was invalid.";

/// The user waiting at the challenge, from the `login.id` the login step stored.
async fn challenged_user(session: &Session) -> laravel::Result<Option<User>> {
    match session.get::<i64>("login.id") {
        Some(id) => User::find(id).await,
        None => Ok(None),
    }
}

pub async fn challenge(session: Session) -> laravel::Result<Response> {
    if challenged_user(&session).await?.is_none() {
        return Ok(redirect!(super::login::create).into_response());
    }

    Ok(inertia::render("auth/two-factor-challenge", ()).into_response())
}

#[laravel::input]
#[validate(anyone)]
pub struct ChallengeInput {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    recovery_code: Option<String>,
}

/// Fortify's `TwoFactorAuthenticatedSessionController@store`, throttled to five tries a minute for
/// the challenged login (the `two-factor` limiter).
pub async fn verify(
    auth: Auth<User>,
    session: Session,
    Valid(input): Valid<ChallengeInput>,
) -> laravel::Result<Response> {
    let login_id: Option<i64> = session.get("login.id");
    rate_limit::attempt(
        &format!("two-factor:{}", login_id.unwrap_or_default()),
        Limit::per_minute(5),
    )
    .await??;

    let Some(user) = challenged_user(&session).await? else {
        return Ok(redirect!(super::login::create).into_response());
    };

    let recovery_code = input.recovery_code.as_deref().filter(|code| !code.trim().is_empty());
    let valid = if let Some(recovery_code) = recovery_code {
        match two_factor::matching_recovery_code(&user, recovery_code) {
            Some(code) => {
                two_factor::replace_recovery_code(&user, &code).await?;
                true
            }
            None => false,
        }
    } else {
        let code = input.code.as_deref().unwrap_or_default();
        match two_factor::decrypt_secret(&user) {
            Some(secret) => two_factor::verify(&secret, code).await?,
            None => false,
        }
    };

    if !valid || user.is_suspended() {
        let field = if recovery_code.is_some() {
            "recovery_code"
        } else {
            "code"
        };
        let mut errors = InvalidInput::new();
        errors.add(field, INVALID_CODE);
        return Ok(redirect!(challenge).with_errors(errors).into_response());
    }

    let remember: bool = session.get("login.remember").unwrap_or(false);
    session.forget("login.id");
    session.forget("login.remember");
    auth.login(&user).remember(remember).await?;

    Ok(Redirect::intended(crate::http::handlers::home::index, ()).into_response())
}

#[laravel::input]
#[validate(authenticated)]
pub struct EnableInput {
    #[serde(default)]
    force: bool,
}

fn status_response(request: &Request, status: &str) -> Response {
    if request.wants_json() {
        return (StatusCode::OK, "").into_response();
    }
    Redirect::back().with("status", status).into_response()
}

pub async fn enable(user: Authenticated<User>, input: ValidRequest<EnableInput>) -> laravel::Result<Response> {
    two_factor::enable(&user, input.force).await?;
    Ok(status_response(input.request(), "two-factor-authentication-enabled"))
}

#[laravel::input]
#[validate(authenticated)]
pub struct ConfirmInput {
    #[serde(default)]
    code: Option<String>,
}

pub async fn confirm(user: Authenticated<User>, input: ValidRequest<ConfirmInput>) -> laravel::Result<Response> {
    let code = input.code.clone().unwrap_or_default();
    let valid = match two_factor::decrypt_secret(&user) {
        Some(secret) if !code.is_empty() => two_factor::verify(&secret, &code).await?,
        _ => false,
    };
    if !valid {
        let mut errors = InvalidInput::new();
        errors.add("code", INVALID_CODE);
        return Err(errors.for_form("confirmTwoFactorAuthentication").into());
    }

    two_factor::confirm(&user).await?;
    Ok(status_response(input.request(), "two-factor-authentication-confirmed"))
}

/// Turns two-factor authentication off, unless the panel requires it for this account.
pub async fn disable(user: Authenticated<User>, request: Request) -> laravel::Result<Response> {
    if app_settings::current().await?.requires_two_factor(user.is_admin) {
        return Err(laravel::abort_with(
            422,
            "Your administrator requires two-factor authentication, so it can't be turned off.",
        ));
    }
    two_factor::disable(&user).await?;
    Ok(status_response(&request, "two-factor-authentication-disabled"))
}

pub async fn qr_code(user: Authenticated<User>) -> laravel::Result<Json<serde_json::Value>> {
    let Some(secret) = two_factor::decrypt_secret(&user) else {
        return Ok(Json(json!([])));
    };
    let url = two_factor::otpauth_url(&app_settings::current().await?.app_name(), &user.email, &secret);

    Ok(Json(json!({ "svg": two_factor::qr_code_svg(&url)?, "url": url })))
}

pub async fn secret_key(user: Authenticated<User>) -> laravel::Result<Json<serde_json::Value>> {
    let Some(secret) = two_factor::decrypt_secret(&user) else {
        laravel::abort!(404, "Two factor authentication has not been enabled.");
    };

    Ok(Json(json!({ "secretKey": secret })))
}

pub async fn recovery_codes(user: Authenticated<User>) -> Json<serde_json::Value> {
    if user.two_factor_secret.is_none() || user.two_factor_recovery_codes.is_none() {
        return Json(json!([]));
    }
    Json(json!(two_factor::recovery_codes(&user)))
}

pub async fn regenerate_recovery_codes(user: Authenticated<User>, request: Request) -> laravel::Result<Response> {
    two_factor::regenerate_recovery_codes(&user).await?;
    Ok(status_response(&request, "recovery-codes-generated"))
}
