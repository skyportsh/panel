//! `/settings/passkeys` (`Settings\PasskeyController`): registering and removing passkeys. The
//! routes refuse impersonated sessions and need a recent password confirmation (86060ea).

use laravel::prelude::*;
use laravel::routing::Params;
use laravel::session::Session;
use serde_json::{Value, json};

use super::passkey_credential::{required_string, transports};
use crate::models::{Passkey, User};
use crate::services::passkeys::{self, Registration};
use crate::support::time::iso8601_opt;

/// `GET /settings/passkeys/options`: the options for `navigator.credentials.create`.
pub async fn create(user: Authenticated<User>, session: Session) -> laravel::Result<Json<Value>> {
    Ok(Json(passkeys::registration_options(&user, &session).await?))
}

/// The PHP panel's `StorePasskeyRequest`.
#[laravel::input]
#[validate(authenticated)]
pub struct StorePasskey {
    #[validate(max_length(100))]
    name: Option<String>,
    #[validate(required)]
    credential: Value,
}

/// `POST /settings/passkeys`: stores the passkey the browser created; `201` with its summary.
pub async fn store(
    user: Authenticated<User>,
    session: Session,
    Valid(input): Valid<StorePasskey>,
) -> laravel::Result<Response> {
    let credential = &input.credential;
    let mut errors = laravel::validation::InvalidInput::new();
    let registration = (|| {
        required_string(credential, &["id"], 2048, &mut errors);
        let raw_id = required_string(credential, &["rawId"], 2048, &mut errors);
        if credential["type"].as_str() != Some("public-key") {
            errors.add("credential.type", "The selected credential.type is invalid.");
        }
        let attestation_object =
            required_string(credential, &["response", "attestationObject"], 87_384, &mut errors);
        let client_data_json = required_string(credential, &["response", "clientDataJSON"], 16_384, &mut errors);
        let transports = transports(credential, &mut errors);
        Some(Registration {
            name: input.name.clone(),
            raw_id: raw_id?,
            attestation_object: attestation_object?,
            client_data_json: client_data_json?,
            transports,
        })
    })();
    let registration = match registration {
        Some(registration) if errors.is_empty() => registration,
        _ => return Err(errors.into()),
    };

    let passkey = passkeys::register(&user, &session, registration).await?;

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "passkey": {
                "created_at": iso8601_opt(passkey.created_at.as_ref()),
                "id": passkey.id,
                "last_used_at": iso8601_opt(passkey.last_used_at.as_ref()),
                "name": passkey.name,
            }
        })),
    )
        .into_response())
}

/// `DELETE /settings/passkeys/{passkey}`: `204`, or `404` for someone else's passkey.
pub async fn destroy(user: Authenticated<User>, Params(id): Params<i64>) -> laravel::Result<Response> {
    let passkey = Passkey::find(id)
        .await?
        .filter(|passkey| passkey.user_id == user.id);
    let Some(passkey) = passkey else {
        laravel::abort!(404);
    };
    Passkey::query().filter(Passkey::id.eq(passkey.id)).delete().await?;

    Ok(StatusCode::NO_CONTENT.into_response())
}
