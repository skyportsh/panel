//! `/login/passkeys` (`PasskeyAuthenticationController`): signing in with a passkey.

use laravel::auth::Auth;
use laravel::prelude::*;
use laravel::session::Session;
use serde_json::{Value, json};

use crate::http::handlers::settings::passkey_credential::{optional_string, required_string};
use crate::models::User;
use crate::services::passkeys::{self, Assertion};

/// `GET /login/passkeys/options`: the options for `navigator.credentials.get`. PHP validates an
/// optional `email` it never uses; it's ignored here.
pub async fn create(session: Session) -> laravel::Result<Json<Value>> {
    Ok(Json(passkeys::authentication_options(&session)?))
}

/// The PHP panel's `PasskeyAuthenticationRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct PasskeyLogin {
    #[serde(default)]
    remember: bool,
    #[validate(required)]
    credential: Value,
}

/// `POST /login/passkeys`: signs in the passkey's owner and answers where to go next.
pub async fn store(
    auth: Auth<User>,
    session: Session,
    Valid(input): Valid<PasskeyLogin>,
) -> laravel::Result<Json<Value>> {
    let credential = &input.credential;
    let mut errors = laravel::validation::InvalidInput::new();
    let assertion = (|| {
        required_string(credential, &["id"], 2048, &mut errors);
        let raw_id = required_string(credential, &["rawId"], 2048, &mut errors);
        if credential["type"].as_str() != Some("public-key") {
            errors.add("credential.type", "The selected credential.type is invalid.");
        }
        let authenticator_data = required_string(credential, &["response", "authenticatorData"], 87_384, &mut errors);
        let client_data_json = required_string(credential, &["response", "clientDataJSON"], 16_384, &mut errors);
        let signature = required_string(credential, &["response", "signature"], 2048, &mut errors);
        if optional_string(credential, &["response", "userHandle"]).is_some_and(|handle| handle.chars().count() > 2048)
        {
            errors.add(
                "credential.response.userHandle",
                "The credential.response.userHandle field must not be greater than 2048 characters.",
            );
        }
        Some(Assertion {
            raw_id: raw_id?,
            authenticator_data: authenticator_data?,
            client_data_json: client_data_json?,
            signature: signature?,
        })
    })();
    let assertion = match assertion {
        Some(assertion) if errors.is_empty() => assertion,
        _ => return Err(errors.into()),
    };

    let user = passkeys::verify_assertion(&session, assertion).await?;
    session.forget("login.id");
    session.forget("login.remember");
    auth.login(&user).remember(input.remember).await?;

    let redirect = session
        .pull::<String>("url.intended")
        .unwrap_or_else(|| crate::routes::path("home", &[]));

    Ok(Json(json!({ "redirect": redirect })))
}
