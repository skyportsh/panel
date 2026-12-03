//! Ports of `tests/Feature/PasskeyManagementTest.php` and `PasskeyAuthenticationTest.php`:
//! registering, removing and signing in with passkeys, with a software authenticator.

use app::models::{Passkey, User};
use app::services::passkeys::testing::{Authenticator, PRESENT_ONLY, VERIFIED};
use app::services::passkeys::{base64url_encode, cose_key_to_pem};
use app::testing::{admin, user};
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

/// Changes a request body built from a challenge.
type Tamper<'a> = Box<dyn Fn(&str) -> Value + 'a>;

const ORIGIN: &str = "http://localhost";
const RP_ID: &str = "localhost";

fn confirmed() -> Value {
    json!({ "auth": { "password_confirmed_at": laravel::now().timestamp().as_second() } })
}

fn with_explicit_relying_party() -> Application {
    app::testing::configure()
        .with_env("APP_URL", "https://panel.example.test")
        .with_env("WEBAUTHN_RP_ID", "Example.Test")
        .with_env(
            "WEBAUTHN_ALLOWED_ORIGINS",
            "https://login.example.test, https://panel.example.test:8443",
        )
        .create()
}

/// Asks for registration options and returns the session (with the challenge) to register with.
async fn registration_session(app: &Application, user: &User) -> (Value, String) {
    let response = app
        .get("/settings/passkeys/options")
        .acting_as(user)
        .with_session(confirmed())
        .header("Accept", "application/json")
        .await;
    response.assert_ok();
    let challenge = response.json()["publicKey"]["challenge"]
        .as_str()
        .expect("a challenge")
        .to_owned();
    let mut session = confirmed();
    session["passkeys"] = response.session("passkeys").cloned().expect("the pending registration");
    (session, challenge)
}

async fn authentication_session(app: &Application) -> (Value, String) {
    let response = app.get("/login/passkeys/options").await;
    response.assert_ok();
    let challenge = response.json()["publicKey"]["challenge"]
        .as_str()
        .expect("a challenge")
        .to_owned();
    let session = json!({ "passkeys": response.session("passkeys").cloned().expect("the pending sign-in") });
    (session, challenge)
}

async fn registered(user: &User, authenticator: &Authenticator) -> laravel::Result<Passkey> {
    let user_id = user.id;
    let credential_id = base64url_encode(&authenticator.credential_id);
    let public_key = cose_key_to_pem(&authenticator.cose_key()).unwrap();
    Passkey::factory()
        .state(move |passkey, _| {
            passkey
                .user_id(user_id)
                .credential_id(credential_id.clone())
                .public_key(public_key.clone())
                .name("MacBook Touch ID")
        })
        .create()
        .await
}

// ---------------------------------------------------------------- registration

#[laravel::test]
async fn registration_options_describe_the_relying_party(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let authenticator = Authenticator::new();
    registered(&user, &authenticator).await?;

    let response = app
        .get("/settings/passkeys/options")
        .acting_as(&user)
        .with_session(confirmed())
        .header("Accept", "application/json")
        .header("Host", "evil.example.test")
        .header("X-Forwarded-Host", "evil.example.test")
        .await;

    response
        .assert_ok()
        .assert_json_path("publicKey.rp.id", RP_ID)
        .assert_json_path("publicKey.rp.name", laravel::config().app.name.as_str())
        .assert_json_path("publicKey.user.name", user.email.as_str())
        .assert_json_path(
            "publicKey.user.id",
            base64url_encode(user.id.to_string().as_bytes()).as_str(),
        )
        .assert_json_path("publicKey.authenticatorSelection.userVerification", "required")
        .assert_json_path(
            "publicKey.excludeCredentials.0.id",
            base64url_encode(&authenticator.credential_id).as_str(),
        );
    assert!(response.session("passkeys.registration.challenge").is_some());

    Ok(())
}

#[laravel::test]
async fn users_can_register_a_passkey(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let authenticator = Authenticator::new();
    let (session, challenge) = registration_session(&app, &user).await;

    let response = app
        .post("/settings/passkeys")
        .acting_as(&user)
        .with_session(session)
        .json(json!({ "name": "  ", "credential": authenticator.registration(&challenge, ORIGIN, RP_ID) }))
        .await;

    response
        .assert_status(201)
        .assert_json_path("passkey.name", "Passkey 1");
    assert!(response.session("passkeys.registration").is_none());
    let passkey = Passkey::query()
        .filter(Passkey::user_id.eq(user.id))
        .first()
        .await?
        .expect("the passkey should be stored");
    assert_eq!(passkey.credential_id, base64url_encode(&authenticator.credential_id));
    assert_eq!(passkey.public_key, authenticator.public_key_pem());
    assert_eq!(passkey.aaguid.as_deref(), Some("11111111-1111-1111-1111-111111111111"));
    assert_eq!(passkey.transports, Some(json!(["internal"])));

    // The same credential can't be registered twice.
    let (session, challenge) = registration_session(&app, &user).await;
    app.post("/settings/passkeys")
        .acting_as(&user)
        .with_session(session)
        .json(json!({ "name": "Again", "credential": authenticator.registration(&challenge, ORIGIN, RP_ID) }))
        .await
        .assert_status(422)
        .assert_json_path("errors.passkey.0", "This passkey has already been registered.");

    Ok(())
}

#[laravel::test]
async fn registration_rejects_untrusted_responses(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let authenticator = Authenticator::new();

    let cases: Vec<(Tamper<'_>, &str)> = vec![
        (
            Box::new(|challenge| authenticator.registration(challenge, "https://evil.example.test", RP_ID)),
            "The passkey response came from an unexpected origin.",
        ),
        (
            Box::new(|challenge| authenticator.registration(challenge, ORIGIN, "evil.example.test")),
            "The passkey response targeted an unexpected relying party.",
        ),
        (
            Box::new(|_| authenticator.registration("another-challenge", ORIGIN, RP_ID)),
            "The passkey challenge did not match.",
        ),
        (
            Box::new(|challenge| {
                let mut credential = authenticator.registration(challenge, ORIGIN, RP_ID);
                credential["rawId"] = json!(base64url_encode(b"another id"));
                credential
            }),
            "The passkey identifier did not match the attestation.",
        ),
        (
            Box::new(|challenge| {
                let mut credential = authenticator.registration(challenge, ORIGIN, RP_ID);
                credential["response"]["attestationObject"] = json!(base64url_encode(&[0xFF, 0xFF, 0x00]));
                credential
            }),
            "The passkey attestation was invalid.",
        ),
        (
            Box::new(|challenge| {
                let mut credential = authenticator.registration(challenge, ORIGIN, RP_ID);
                credential["response"]["attestationObject"] = json!(base64url_encode(&[0x9F, 0x9F, 0x9F, 0x9F]));
                credential
            }),
            "The passkey attestation was invalid.",
        ),
        (
            Box::new(|challenge| {
                let mut credential = authenticator.registration(challenge, ORIGIN, RP_ID);
                credential["response"]["clientDataJSON"] = json!(base64url_encode(b"[]"));
                credential
            }),
            "The passkey response was invalid.",
        ),
    ];
    for (credential, message) in cases {
        let (session, challenge) = registration_session(&app, &user).await;
        app.post("/settings/passkeys")
            .acting_as(&user)
            .with_session(session)
            .json(json!({ "credential": credential(&challenge) }))
            .await
            .assert_status(422)
            .assert_json_path("errors.passkey.0", message);
    }

    // Without a pending registration.
    app.post("/settings/passkeys")
        .acting_as(&user)
        .with_session(confirmed())
        .json(json!({ "credential": authenticator.registration("x", ORIGIN, RP_ID) }))
        .await
        .assert_status(422)
        .assert_json_path("errors.passkey.0", "Your passkey setup session has expired. Try again.");

    assert_eq!(Passkey::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn registration_validates_the_credential_shape(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let (session, _) = registration_session(&app, &user).await;

    app.post("/settings/passkeys")
        .acting_as(&user)
        .with_session(session.clone())
        .json(json!({
            "credential": {
                "id": "a",
                "rawId": "a",
                "type": "password",
                "response": {
                    "attestationObject": "A".repeat(87_385),
                    "transports": [1],
                },
            },
        }))
        .await
        .assert_invalid(&[
            "credential.type",
            "credential.response.attestationObject",
            "credential.response.clientDataJSON",
            "credential.response.transports.0",
        ]);
    app.post("/settings/passkeys")
        .acting_as(&user)
        .with_session(session.clone())
        .json(json!({
            "credential": {
                "id": "a",
                "rawId": 7,
                "type": "public-key",
                "response": { "attestationObject": "a", "clientDataJSON": "a", "transports": "usb" },
            },
        }))
        .await
        .assert_invalid(&["credential.rawId", "credential.response.transports"]);
    app.post("/settings/passkeys")
        .acting_as(&user)
        .with_session(session.clone())
        .json(json!({ "name": "Key" }))
        .await
        .assert_invalid(&["credential"]);
    app.post("/settings/passkeys")
        .acting_as(&user)
        .with_session(session)
        .json(json!({ "name": "x".repeat(101), "credential": {} }))
        .await
        .assert_invalid(&["name"]);

    Ok(())
}

#[laravel::test]
async fn passkey_management_needs_a_password_confirmation(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let passkey = registered(&user, &Authenticator::new()).await?;

    app.get("/settings/passkeys/options")
        .acting_as(&user)
        .header("Accept", "application/json")
        .await
        .assert_status(423);
    app.post("/settings/passkeys")
        .acting_as(&user)
        .json(json!({}))
        .await
        .assert_status(423);
    app.delete(format!("/settings/passkeys/{}", passkey.id))
        .acting_as(&user)
        .header("Accept", "application/json")
        .await
        .assert_status(423);
    assert!(Passkey::find(passkey.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn passkeys_can_not_be_managed_while_impersonating(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let user = user().await?;
    let passkey = registered(&user, &Authenticator::new()).await?;
    let mut session = confirmed();
    session["impersonator_id"] = json!(admin.id);

    app.get("/settings/passkeys/options")
        .acting_as(&user)
        .with_session(session.clone())
        .await
        .assert_forbidden()
        .assert_json_path(
            "message",
            "Passkeys cannot be managed while impersonating another user.",
        );
    app.delete(format!("/settings/passkeys/{}", passkey.id))
        .acting_as(&user)
        .with_session(session)
        .await
        .assert_forbidden();
    assert!(Passkey::find(passkey.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn users_can_delete_only_their_own_passkeys(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let other = app::testing::user().await?;
    let passkey = registered(&user, &Authenticator::new()).await?;

    app.delete(format!("/settings/passkeys/{}", passkey.id))
        .acting_as(&other)
        .with_session(confirmed())
        .await
        .assert_not_found();
    assert!(Passkey::find(passkey.id).await?.is_some());

    app.delete(format!("/settings/passkeys/{}", passkey.id))
        .acting_as(&user)
        .with_session(confirmed())
        .await
        .assert_no_content();
    assert!(Passkey::find(passkey.id).await?.is_none());

    Ok(())
}

// ---------------------------------------------------------------- sign-in

#[laravel::test]
async fn the_login_page_offers_passkeys(app: Application) -> laravel::Result<()> {
    app.get("/login")
        .await
        .assert_inertia()
        .component("auth/login")
        .equals("canUsePasskeys", true);

    Ok(())
}

#[laravel::test]
async fn guests_get_sign_in_options(app: Application) -> laravel::Result<()> {
    let response = app
        .get("/login/passkeys/options")
        .header("Host", "evil.example.test")
        .header("X-Forwarded-Host", "evil.example.test")
        .await;

    response
        .assert_ok()
        .assert_json_path("publicKey.rpId", RP_ID)
        .assert_json_path("publicKey.userVerification", "required")
        .assert_json_path("publicKey.allowCredentials", json!([]));
    assert!(response.session("passkeys.authentication.challenge").is_some());

    Ok(())
}

#[laravel::test]
async fn users_sign_in_with_a_passkey(app: Application) -> laravel::Result<()> {
    let user = User::factory().with_two_factor().create().await?;
    let mut authenticator = Authenticator::new();
    let passkey = registered(&user, &authenticator).await?;
    authenticator.sign_count = 5;
    let (mut session, challenge) = authentication_session(&app).await;
    session["url"] = json!({ "intended": "http://localhost/settings/security" });
    session["login"] = json!({ "id": 99, "remember": true });

    let response = app
        .post("/login/passkeys")
        .with_session(session)
        .json(json!({ "remember": true, "credential": authenticator.assertion(&challenge, ORIGIN, RP_ID, VERIFIED) }))
        .await;

    response
        .assert_ok()
        .assert_json_path("redirect", "http://localhost/settings/security")
        .assert_authenticated_as(&user)
        .assert_session_missing("login.id")
        .assert_cookie_present("remember_web");
    let passkey = Passkey::find_or_fail(passkey.id).await?;
    assert_eq!(passkey.counter, 5);
    assert!(passkey.last_used_at.is_some());

    // A replayed or older counter is refused.
    let (session, challenge) = authentication_session(&app).await;
    app.post("/login/passkeys")
        .with_session(session)
        .json(json!({ "credential": authenticator.assertion(&challenge, ORIGIN, RP_ID, VERIFIED) }))
        .await
        .assert_status(422)
        .assert_json_path("errors.passkey.0", "This passkey response could not be trusted.");

    Ok(())
}

#[laravel::test]
async fn sign_in_goes_home_by_default(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let authenticator = Authenticator::new();
    registered(&user, &authenticator).await?;
    let (session, challenge) = authentication_session(&app).await;

    app.post("/login/passkeys")
        .with_session(session)
        .json(json!({ "credential": authenticator.assertion(&challenge, ORIGIN, RP_ID, VERIFIED) }))
        .await
        .assert_ok()
        .assert_json_path("redirect", "/home")
        .assert_authenticated_as(&user);

    Ok(())
}

#[laravel::test]
async fn sign_in_rejects_untrusted_assertions(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let authenticator = Authenticator::new();
    registered(&user, &authenticator).await?;
    let stranger = Authenticator::new();

    let cases: Vec<(Tamper<'_>, &str)> = vec![
        (
            Box::new(|challenge| authenticator.assertion(challenge, ORIGIN, RP_ID, PRESENT_ONLY)),
            "The passkey response did not prove user verification.",
        ),
        (
            Box::new(|challenge| authenticator.assertion(challenge, ORIGIN, RP_ID, 0x04)),
            "The passkey response did not prove user presence.",
        ),
        (
            Box::new(|challenge| authenticator.assertion(challenge, "https://evil.example.test", RP_ID, VERIFIED)),
            "The passkey response came from an unexpected origin.",
        ),
        (
            Box::new(|challenge| authenticator.assertion(challenge, ORIGIN, "evil.example.test", VERIFIED)),
            "The passkey response targeted an unexpected relying party.",
        ),
        (
            Box::new(|challenge| stranger.assertion(challenge, ORIGIN, RP_ID, VERIFIED)),
            "We could not find a matching passkey.",
        ),
        (
            Box::new(|challenge| {
                let mut credential = authenticator.assertion(challenge, ORIGIN, RP_ID, VERIFIED);
                credential["response"]["signature"] =
                    stranger.assertion(challenge, ORIGIN, RP_ID, VERIFIED)["response"]["signature"].clone();
                credential
            }),
            "The passkey signature could not be verified.",
        ),
        (
            Box::new(|challenge| {
                let mut credential = authenticator.assertion(challenge, ORIGIN, RP_ID, VERIFIED);
                let client_data =
                    json!({ "type": "webauthn.get", "challenge": challenge, "origin": ORIGIN, "crossOrigin": true });
                credential["response"]["clientDataJSON"] =
                    json!(base64url_encode(&serde_json::to_vec(&client_data).unwrap()));
                credential
            }),
            "Cross-origin passkey responses are not allowed.",
        ),
        (
            Box::new(|challenge| {
                let mut credential = authenticator.assertion(challenge, ORIGIN, RP_ID, VERIFIED);
                let client_data = json!({ "type": "webauthn.create", "challenge": challenge, "origin": ORIGIN });
                credential["response"]["clientDataJSON"] =
                    json!(base64url_encode(&serde_json::to_vec(&client_data).unwrap()));
                credential
            }),
            "The passkey response type was invalid.",
        ),
        (
            Box::new(|challenge| {
                let mut credential = authenticator.assertion(challenge, ORIGIN, RP_ID, VERIFIED);
                credential["response"]["authenticatorData"] = json!(base64url_encode(&[0x41; 20]));
                credential
            }),
            "The authenticator data was incomplete.",
        ),
        (
            Box::new(|challenge| {
                let mut credential = authenticator.assertion(challenge, ORIGIN, RP_ID, VERIFIED);
                let mut data = authenticator.authenticator_data(RP_ID, VERIFIED | 0x40, false);
                data.extend_from_slice(&[0x9F; 20]);
                credential["response"]["authenticatorData"] = json!(base64url_encode(&data));
                credential
            }),
            "The authenticator credential data was invalid.",
        ),
        (
            Box::new(|challenge| {
                let mut credential = authenticator.assertion(challenge, ORIGIN, RP_ID, VERIFIED);
                credential["response"]["signature"] = json!("***");
                credential
            }),
            "The passkey response was invalid.",
        ),
    ];
    for (index, (credential, message)) in cases.into_iter().enumerate() {
        let (session, challenge) = authentication_session(&app).await;
        app.post("/login/passkeys")
            .with_ip([203, 0, 113, u8::try_from(index).unwrap()])
            .with_session(session)
            .json(json!({ "credential": credential(&challenge) }))
            .await
            .assert_status(422)
            .assert_json_path("errors.passkey.0", message)
            .assert_guest();
    }

    app.post("/login/passkeys")
        .with_ip([198, 51, 100, 1])
        .json(json!({ "credential": authenticator.assertion("x", ORIGIN, RP_ID, VERIFIED) }))
        .await
        .assert_status(422)
        .assert_json_path(
            "errors.passkey.0",
            "Your passkey sign-in session has expired. Try again.",
        );
    app.post("/login/passkeys")
        .with_ip([198, 51, 100, 2])
        .json(json!({ "credential": { "type": "public-key" } }))
        .await
        .assert_invalid(&["credential.rawId", "credential.response.signature"]);

    Ok(())
}

#[laravel::test]
async fn suspended_users_can_not_sign_in_with_a_passkey(app: Application) -> laravel::Result<()> {
    let mut user = user().await?;
    let authenticator = Authenticator::new();
    registered(&user, &authenticator).await?;
    update!(user {
        suspended_at: laravel::now()
    })
    .await?;
    let (session, challenge) = authentication_session(&app).await;

    app.post("/login/passkeys")
        .with_session(session)
        .json(json!({ "credential": authenticator.assertion(&challenge, ORIGIN, RP_ID, VERIFIED) }))
        .await
        .assert_status(422)
        .assert_json_path("errors.passkey.0", "This account is suspended.")
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn sign_in_validates_the_credential_shape(app: Application) -> laravel::Result<()> {
    let (session, _) = authentication_session(&app).await;

    app.post("/login/passkeys")
        .with_session(session.clone())
        .json(json!({
            "credential": {
                "id": 5,
                "rawId": "",
                "type": "password",
                "response": {
                    "authenticatorData": "A".repeat(87_385),
                    "signature": ["not", "a", "string"],
                    "userHandle": "u".repeat(2049),
                },
            },
        }))
        .await
        .assert_status(422)
        .assert_invalid_messages(&[
            ("credential.id", "The credential.id field must be a string."),
            ("credential.rawId", "The credential.rawId field is required."),
            ("credential.type", "The selected credential.type is invalid."),
            (
                "credential.response.authenticatorData",
                "The credential.response.authenticatorData field must not be greater than 87384 characters.",
            ),
            (
                "credential.response.clientDataJSON",
                "The credential.response.clientDataJSON field is required.",
            ),
            (
                "credential.response.signature",
                "The credential.response.signature field must be a string.",
            ),
            (
                "credential.response.userHandle",
                "The credential.response.userHandle field must not be greater than 2048 characters.",
            ),
        ]);

    // A handle of exactly the limit is accepted by validation; the assertion then fails on its own.
    app.post("/login/passkeys")
        .with_session(session)
        .json(json!({
            "credential": {
                "id": "a",
                "rawId": "a",
                "type": "public-key",
                "response": {
                    "authenticatorData": "a",
                    "clientDataJSON": "a",
                    "signature": "a",
                    "userHandle": "u".repeat(2048),
                },
            },
        }))
        .await
        .assert_valid(&["credential.response.userHandle"]);

    Ok(())
}

#[laravel::test]
async fn passkey_sign_in_is_throttled(app: Application) -> laravel::Result<()> {
    for _ in 0..5 {
        app.post("/login/passkeys").json(json!({})).await.assert_status(422);
    }
    app.post("/login/passkeys").json(json!({})).await.assert_status(429);

    Ok(())
}

#[laravel::test(app = with_explicit_relying_party)]
async fn explicit_relying_party_and_origins_are_honoured(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let authenticator = Authenticator::new();
    registered(&user, &authenticator).await?;
    let rp_id = "example.test";

    let (session, challenge) = authentication_session(&app).await;
    app.post("/login/passkeys")
        .with_session(session)
        .json(
            json!({ "credential": authenticator.assertion(&challenge, "https://panel.example.test", rp_id, VERIFIED) }),
        )
        .await
        .assert_status(422)
        .assert_json_path(
            "errors.passkey.0",
            "The passkey response came from an unexpected origin.",
        );

    for origin in ["https://login.example.test", "https://panel.example.test:8443"] {
        let (session, challenge) = authentication_session(&app).await;
        app.post("/login/passkeys")
            .with_session(session)
            .json(json!({ "credential": authenticator.assertion(&challenge, origin, rp_id, VERIFIED) }))
            .await
            .assert_ok();
    }

    Ok(())
}
