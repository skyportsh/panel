//! Ports of `tests/Feature/Auth`: login, logout, registration, password reset, email
//! verification, password confirmation and the two-factor challenge.

use app::http::handlers::auth::confirm_password::CONFIRMED_AT;
use app::models::{Passkey, User};
use app::services::{password_resets, two_factor};
use app::testing::{set_password_hash, user};
use laravel::auth::{ResetPasswordEmail, VerificationEmail};
use laravel::mail;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::json;

// PHP 8.4's password_hash('password', PASSWORD_BCRYPT) and PASSWORD_ARGON2ID.
const PHP_BCRYPT: &str = "$2y$04$PhuGStrzwfLZKujUMKb1Ze..ZATxammYqC3wEMFeOtqnRh0GJfpE.";
const PHP_ARGON2ID: &str =
    "$argon2id$v=19$m=65536,t=4,p=1$Q2NxbmxPc1J6UUpkTElBYw$34ZfEltvG8LDDE27nUAezGptuKzAuLOj7cbq5X1kIo8";

const STRONG_PASSWORD: &str = "StrongPass123!";

async fn fresh(user: &User) -> laravel::Result<User> {
    User::find_or_fail(user.id).await
}

// ---------------------------------------------------------------- login

#[laravel::test]
async fn login_screen_can_be_rendered(app: Application) {
    app.get("/login")
        .await
        .assert_ok()
        .assert_inertia()
        .component("auth/login")
        .equals("canRegister", true);
}

#[laravel::test]
async fn users_can_authenticate_using_the_login_screen(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.post("/login")
        .form([("email", user.email.as_str()), ("password", "password")])
        .await
        .assert_redirect_to("/home")
        .assert_authenticated_as(&user);

    Ok(())
}

#[laravel::test]
async fn emails_are_matched_case_insensitively(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.post("/login")
        .form([("email", user.email.to_uppercase().as_str()), ("password", "password")])
        .await
        .assert_redirect_to("/home")
        .assert_authenticated_as(&user);

    Ok(())
}

#[laravel::test]
async fn users_with_php_bcrypt_or_argon2id_passwords_can_authenticate(app: Application) -> laravel::Result<()> {
    for hash in [PHP_BCRYPT, PHP_ARGON2ID] {
        let user = user().await?;
        set_password_hash(&user, hash).await?;

        app.post("/login")
            .form([("email", user.email.as_str()), ("password", "password")])
            .await
            .assert_redirect_to("/home")
            .assert_authenticated_as(&user);
    }

    Ok(())
}

#[laravel::test]
async fn users_with_two_factor_enabled_are_redirected_to_the_challenge(app: Application) -> laravel::Result<()> {
    let user = User::factory().with_two_factor().create().await?;

    app.post("/login")
        .form([("email", user.email.as_str()), ("password", "password")])
        .await
        .assert_redirect_to("/two-factor-challenge")
        .assert_session_has("login.id", user.id)
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn half_set_up_two_factor_does_not_challenge(app: Application) -> laravel::Result<()> {
    // A secret that was never confirmed, as Fortify leaves it until the code is entered.
    let mut unconfirmed = User::factory().with_two_factor().create().await?;
    update!(unconfirmed {
        two_factor_confirmed_at: None::<laravel::time::Timestamp>
    })
    .await?;
    // A confirmation without a secret can't produce codes.
    let mut secretless = User::factory().with_two_factor().create().await?;
    update!(secretless {
        two_factor_secret: None::<String>
    })
    .await?;

    for user in [&unconfirmed, &secretless] {
        app.post("/login")
            .form([("email", user.email.as_str()), ("password", "password")])
            .await
            .assert_redirect_to("/home")
            .assert_authenticated_as(user);
    }

    Ok(())
}

#[laravel::test]
async fn users_can_not_authenticate_with_an_invalid_password(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.post("/login")
        .from("/login")
        .form([("email", user.email.as_str()), ("password", "wrong-password")])
        .await
        .assert_redirect_back_with_errors(&["email"])
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn unknown_emails_can_not_authenticate(app: Application) {
    app.post("/login")
        .from("/login")
        .form([("email", "nobody@example.com"), ("password", "password")])
        .await
        .assert_redirect_back_with_errors(&["email"])
        .assert_guest();
}

#[laravel::test]
async fn suspended_users_can_not_authenticate(app: Application) -> laravel::Result<()> {
    let user = User::factory().suspended().create().await?;

    app.post("/login")
        .from("/login")
        .form([("email", user.email.as_str()), ("password", "password")])
        .await
        .assert_redirect_back_with_errors(&["email"])
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn suspended_authenticated_users_are_logged_out_on_their_next_request(app: Application) -> laravel::Result<()> {
    let user = User::factory().suspended().create().await?;

    app.get("/home")
        .acting_as(&user)
        .await
        .assert_redirect_to("/login")
        .assert_invalid(&["email"])
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn users_can_logout(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.post("/logout")
        .acting_as(&user)
        .await
        .assert_redirect_to("/")
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn users_are_rate_limited(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    for _ in 0..5 {
        app.post("/login")
            .form([("email", user.email.as_str()), ("password", "wrong-password")])
            .await
            .assert_redirect();
    }

    app.post("/login")
        .form([("email", user.email.as_str()), ("password", "wrong-password")])
        .await
        .assert_too_many_requests();

    Ok(())
}

#[laravel::test]
async fn guests_are_redirected_from_the_root_and_users_go_home(app: Application) -> laravel::Result<()> {
    app.get("/").await.assert_redirect_to("/login");
    app.get("/home").await.assert_redirect_to("/login");

    let user = user().await?;
    app.get("/").acting_as(&user).await.assert_redirect_to("/home");
    app.get("/login").acting_as(&user).await.assert_redirect_to("/home");

    Ok(())
}

// ---------------------------------------------------------------- registration

#[laravel::test]
async fn registration_screen_can_be_rendered(app: Application) {
    app.get("/register")
        .await
        .assert_ok()
        .assert_inertia()
        .component("auth/register");
}

#[laravel::test]
async fn new_users_can_register_and_are_sent_a_verification_link(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();

    app.post("/register")
        .form([
            ("name", "Test User"),
            ("email", "Verify-Me@example.com"),
            ("password", STRONG_PASSWORD),
            ("password_confirmation", STRONG_PASSWORD),
        ])
        .await
        .assert_redirect_to("/home")
        .assert_authenticated();

    let user = User::first_where(User::email.eq("verify-me@example.com"))
        .await?
        .expect("the user registered");
    assert!(user.email_verified_at.is_none());
    assert!(user.password.as_str().starts_with("$2y$"));
    mail.assert_queued_where::<VerificationEmail>(|queued| queued.has_to("verify-me@example.com"));

    Ok(())
}

#[laravel::test]
async fn registration_requires_a_strong_confirmed_password_and_a_unique_email(app: Application) -> laravel::Result<()> {
    let existing = user().await?;

    app.post("/register")
        .from("/register")
        .form([
            ("name", "Test User"),
            ("email", existing.email.as_str()),
            ("password", "password"),
            ("password_confirmation", "different"),
        ])
        .await
        .assert_redirect_back_with_errors(&["email", "password"])
        .assert_guest();

    Ok(())
}

// ---------------------------------------------------------------- email verification

#[laravel::test]
async fn email_verification_screen_can_be_rendered(app: Application) -> laravel::Result<()> {
    let user = User::factory().unverified().create().await?;

    app.get("/email/verify")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("auth/verify-email");

    Ok(())
}

#[laravel::test]
async fn email_can_be_verified_with_the_mailed_link(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let user = User::factory().unverified().create().await?;

    app.post("/email/verification-notification")
        .acting_as(&user)
        .from("/email/verify")
        .await
        .assert_redirect_back()
        .assert_session_has("status", "verification-link-sent");

    let url = mail
        .queued::<VerificationEmail>()
        .first()
        .expect("a link was mailed")
        .mailable()
        .url
        .clone();
    app.get(url)
        .acting_as(&user)
        .await
        .assert_redirect_to("/home?verified=1");

    assert!(fresh(&user).await?.email_verified_at.is_some());

    Ok(())
}

#[laravel::test]
async fn email_is_not_verified_with_an_invalid_hash(app: Application) -> laravel::Result<()> {
    let user = User::factory().unverified().create().await?;

    app.get(format!("/email/verify/{}/{}", user.id, "wrong-hash"))
        .acting_as(&user)
        .await
        .assert_forbidden();

    assert!(fresh(&user).await?.email_verified_at.is_none());

    Ok(())
}

// ---------------------------------------------------------------- password reset

#[laravel::test]
async fn reset_password_link_screen_can_be_rendered(app: Application) {
    app.get("/forgot-password")
        .await
        .assert_ok()
        .assert_inertia()
        .component("auth/forgot-password");
}

#[laravel::test]
async fn reset_password_link_can_be_requested(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let user = user().await?;

    app.post("/forgot-password")
        .from("/forgot-password")
        .form([("email", user.email.as_str())])
        .await
        .assert_redirect_back()
        .assert_session_has("status", password_resets::SENT);

    mail.assert_sent_where::<ResetPasswordEmail>(|sent| sent.has_to(&user.email));

    // A second link within a minute is throttled.
    app.post("/forgot-password")
        .from("/forgot-password")
        .form([("email", user.email.as_str())])
        .await
        .assert_redirect_back_with_errors(&["email"]);

    Ok(())
}

#[laravel::test]
async fn reset_password_screen_can_be_rendered(app: Application) {
    app.get("/reset-password/some-token?email=a%40b.c")
        .await
        .assert_ok()
        .assert_inertia()
        .component("auth/reset-password")
        .equals("token", "some-token")
        .equals("email", "a@b.c");
}

#[laravel::test]
async fn password_can_be_reset_with_a_valid_token(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let user_id = user.id;
    Passkey::factory()
        .state(move |passkey, _| passkey.user_id(user_id))
        .create()
        .await?;
    let token = password_resets::create_token(&user).await?.expect("not throttled");

    app.post("/reset-password")
        .form([
            ("token", token.as_str()),
            ("email", user.email.as_str()),
            ("password", STRONG_PASSWORD),
            ("password_confirmation", STRONG_PASSWORD),
        ])
        .await
        .assert_redirect_to("/login")
        .assert_session_has("status", password_resets::RESET);

    let user = fresh(&user).await?;
    assert!(app::support::hashing::verify_password(STRONG_PASSWORD, user.password.as_str()).await);
    assert!(
        !password_resets::token_is_valid(&user, &token).await?,
        "the token is used up"
    );
    assert_eq!(
        Passkey::query().filter(Passkey::user_id.eq(user.id)).count().await?,
        0,
        "passkeys are revoked"
    );

    Ok(())
}

#[laravel::test]
async fn password_cannot_be_reset_with_an_invalid_token(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.post("/reset-password")
        .from("/reset-password/invalid-token")
        .form([
            ("token", "invalid-token"),
            ("email", user.email.as_str()),
            ("password", STRONG_PASSWORD),
            ("password_confirmation", STRONG_PASSWORD),
        ])
        .await
        .assert_redirect_back_with_errors(&["email"]);

    assert!(app::support::hashing::verify_password("password", fresh(&user).await?.password.as_str()).await);

    Ok(())
}

// ---------------------------------------------------------------- password confirmation

#[laravel::test]
async fn confirm_password_screen_can_be_rendered(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.get("/user/confirm-password")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("auth/confirm-password");

    Ok(())
}

#[laravel::test]
async fn password_confirmation_requires_authentication(app: Application) {
    app.get("/user/confirm-password").await.assert_redirect_to("/login");
}

#[laravel::test]
async fn password_confirmation_supports_php_password_hashes(app: Application) -> laravel::Result<()> {
    for hash in [PHP_BCRYPT, PHP_ARGON2ID] {
        let user = user().await?;
        set_password_hash(&user, hash).await?;

        app.post("/user/confirm-password")
            .acting_as(&user)
            .form([("password", "password")])
            .await
            .assert_redirect_to("/home")
            .assert_session_present(CONFIRMED_AT);
    }

    Ok(())
}

#[laravel::test]
async fn a_wrong_password_is_not_confirmed(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.post("/user/confirm-password")
        .acting_as(&user)
        .from("/user/confirm-password")
        .form([("password", "wrong")])
        .await
        .assert_redirect_back_with_errors(&["password"])
        .assert_session_missing(CONFIRMED_AT);

    Ok(())
}

#[laravel::test]
async fn the_confirmation_status_reports_recent_confirmations(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let now = laravel::now().timestamp().as_second();

    app.get("/user/confirmed-password-status")
        .acting_as(&user)
        .await
        .assert_json(json!({ "confirmed": false }));
    app.get("/user/confirmed-password-status")
        .acting_as(&user)
        .with_session(json!({ CONFIRMED_AT: now }))
        .await
        .assert_json(json!({ "confirmed": true }));

    Ok(())
}

// ---------------------------------------------------------------- two-factor authentication

#[laravel::test]
async fn the_two_factor_challenge_redirects_to_login_without_a_pending_login(app: Application) {
    app.get("/two-factor-challenge").await.assert_redirect_to("/login");
}

#[laravel::test]
async fn the_two_factor_challenge_can_be_rendered(app: Application) -> laravel::Result<()> {
    let user = User::factory().with_two_factor().create().await?;

    app.get("/two-factor-challenge")
        .with_session(json!({ "login": { "id": user.id } }))
        .await
        .assert_ok()
        .assert_inertia()
        .component("auth/two-factor-challenge");

    Ok(())
}

#[laravel::test]
async fn a_valid_code_completes_the_login_once(app: Application) -> laravel::Result<()> {
    let user = User::factory().with_two_factor().create().await?;
    let code = two_factor::code_at("JBSWY3DPEHPK3PXP", laravel::now().timestamp().as_second() / 30).unwrap();

    app.post("/two-factor-challenge")
        .with_session(json!({ "login": { "id": user.id, "remember": false } }))
        .form([("code", code.as_str())])
        .await
        .assert_redirect_to("/home")
        .assert_authenticated_as(&user)
        .assert_session_missing("login.id");

    // The same code can't be replayed.
    app.post("/two-factor-challenge")
        .with_session(json!({ "login": { "id": user.id } }))
        .form([("code", code.as_str())])
        .await
        .assert_redirect_to("/two-factor-challenge")
        .assert_invalid(&["code"])
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn a_recovery_code_completes_the_login_and_is_replaced(app: Application) -> laravel::Result<()> {
    let user = User::factory().with_two_factor().create().await?;

    app.post("/two-factor-challenge")
        .with_session(json!({ "login": { "id": user.id } }))
        .form([("recovery_code", "recovery-code-1")])
        .await
        .assert_redirect_to("/home")
        .assert_authenticated_as(&user);

    let codes = two_factor::recovery_codes(&fresh(&user).await?);
    assert_eq!(codes.len(), 1);
    assert_ne!(codes[0], "recovery-code-1");

    Ok(())
}

#[laravel::test]
async fn an_invalid_code_is_rejected(app: Application) -> laravel::Result<()> {
    let user = User::factory().with_two_factor().create().await?;

    app.post("/two-factor-challenge")
        .with_session(json!({ "login": { "id": user.id } }))
        .form([("recovery_code", "not-a-code")])
        .await
        .assert_redirect_to("/two-factor-challenge")
        .assert_invalid(&["recovery_code"])
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn managing_two_factor_requires_a_recent_password_confirmation(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.post("/user/two-factor-authentication")
        .acting_as(&user)
        .await
        .assert_redirect_to("/user/confirm-password");
    app.post("/user/two-factor-authentication")
        .acting_as(&user)
        .header("accept", "application/json")
        .await
        .assert_status(423);

    Ok(())
}

#[laravel::test]
async fn suspended_users_can_not_pass_the_challenge(app: Application) -> laravel::Result<()> {
    let user = User::factory().with_two_factor().suspended().create().await?;
    let code = two_factor::code_at("JBSWY3DPEHPK3PXP", laravel::now().timestamp().as_second() / 30).unwrap();

    app.post("/two-factor-challenge")
        .with_session(json!({ "login": { "id": user.id } }))
        .form([("code", code.as_str())])
        .await
        .assert_redirect_to("/two-factor-challenge")
        .assert_invalid(&["code"])
        .assert_guest();
    // A valid recovery code is still used up by the attempt, as in Fortify, but signs nobody in.
    app.post("/two-factor-challenge")
        .with_session(json!({ "login": { "id": user.id } }))
        .form([("recovery_code", "recovery-code-1")])
        .await
        .assert_invalid(&["recovery_code"])
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn the_challenge_needs_a_pending_login_and_a_secret(app: Application) -> laravel::Result<()> {
    app.post("/two-factor-challenge")
        .form([("code", "123456")])
        .await
        .assert_redirect_to("/login")
        .assert_guest();

    // A pending login of a user without two-factor never passes on a TOTP code.
    let plain = user().await?;
    app.post("/two-factor-challenge")
        .with_session(json!({ "login": { "id": plain.id } }))
        .form([("code", "123456")])
        .await
        .assert_invalid(&["code"])
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn the_challenge_allows_five_attempts_a_minute(app: Application) -> laravel::Result<()> {
    let user = User::factory().with_two_factor().create().await?;

    for _ in 0..5 {
        app.post("/two-factor-challenge")
            .with_session(json!({ "login": { "id": user.id } }))
            .form([("code", "000000")])
            .await
            .assert_invalid(&["code"]);
    }
    let code = two_factor::code_at("JBSWY3DPEHPK3PXP", laravel::now().timestamp().as_second() / 30).unwrap();
    app.post("/two-factor-challenge")
        .with_session(json!({ "login": { "id": user.id } }))
        .form([("code", code.as_str())])
        .await
        .assert_status(429);

    Ok(())
}

#[laravel::test]
async fn recovery_codes_can_be_listed_and_regenerated(app: Application) -> laravel::Result<()> {
    let user = User::factory().with_two_factor().create().await?;
    let confirmed = json!({ CONFIRMED_AT: laravel::now().timestamp().as_second() });

    app.get("/user/two-factor-recovery-codes")
        .acting_as(&user)
        .with_session(confirmed.clone())
        .await
        .assert_ok()
        .assert_json(json!(["recovery-code-1"]));

    app.post("/user/two-factor-recovery-codes")
        .acting_as(&user)
        .with_session(confirmed.clone())
        .from("/settings/security")
        .await
        .assert_redirect_back()
        .assert_session_has("status", "recovery-codes-generated");
    let codes = two_factor::recovery_codes(&fresh(&user).await?);
    assert_eq!(codes.len(), 8);
    assert!(!codes.contains(&"recovery-code-1".to_owned()));

    // JSON requests get an empty 200, as from Fortify.
    app.post("/user/two-factor-recovery-codes")
        .acting_as(&user)
        .with_session(confirmed.clone())
        .header("accept", "application/json")
        .await
        .assert_ok();
    assert_ne!(two_factor::recovery_codes(&fresh(&user).await?), codes);

    // `acting_as` signs in the user as given, so read them again for their new codes.
    let regenerated = fresh(&user).await?;
    app.get("/user/two-factor-recovery-codes")
        .acting_as(&regenerated)
        .with_session(confirmed.clone())
        .await
        .assert_json(json!(codes_of(&regenerated)));

    // The recovery codes can't be read without a recent password confirmation.
    app.get("/user/two-factor-recovery-codes")
        .acting_as(&user)
        .header("accept", "application/json")
        .await
        .assert_status(423);

    Ok(())
}

fn codes_of(user: &User) -> Vec<String> {
    two_factor::recovery_codes(user)
}

#[laravel::test]
async fn two_factor_endpoints_answer_users_without_two_factor(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let confirmed = json!({ CONFIRMED_AT: laravel::now().timestamp().as_second() });

    app.get("/user/two-factor-recovery-codes")
        .acting_as(&user)
        .with_session(confirmed.clone())
        .await
        .assert_json(json!([]));
    app.get("/user/two-factor-qr-code")
        .acting_as(&user)
        .with_session(confirmed.clone())
        .await
        .assert_json(json!([]));
    app.get("/user/two-factor-secret-key")
        .acting_as(&user)
        .with_session(confirmed.clone())
        .header("accept", "application/json")
        .await
        .assert_status(404);
    app.post("/user/confirmed-two-factor-authentication")
        .acting_as(&user)
        .with_session(confirmed)
        .from("/settings/security")
        .form([("code", "123456")])
        .await
        .assert_invalid_in("confirmTwoFactorAuthentication", &["code"]);
    assert!(fresh(&user).await?.two_factor_confirmed_at.is_none());

    Ok(())
}

#[laravel::test]
async fn enabling_again_keeps_the_secret_unless_forced(app: Application) -> laravel::Result<()> {
    let user = User::factory().with_two_factor().create().await?;
    let confirmed = json!({ CONFIRMED_AT: laravel::now().timestamp().as_second() });

    app.post("/user/two-factor-authentication")
        .acting_as(&user)
        .with_session(confirmed.clone())
        .header("accept", "application/json")
        .await
        .assert_ok();
    let kept = fresh(&user).await?;
    assert_eq!(two_factor::decrypt_secret(&kept).as_deref(), Some("JBSWY3DPEHPK3PXP"));
    assert!(kept.two_factor_confirmed_at.is_some());

    app.post("/user/two-factor-authentication")
        .acting_as(&user)
        .with_session(confirmed)
        .json(json!({ "force": true }))
        .await
        .assert_ok();
    let replaced = fresh(&user).await?;
    let secret = two_factor::decrypt_secret(&replaced).expect("a new secret");
    assert_ne!(secret, "JBSWY3DPEHPK3PXP");
    assert!(replaced.two_factor_confirmed_at.is_none());
    assert_eq!(two_factor::recovery_codes(&replaced).len(), 8);

    Ok(())
}

#[laravel::test]
async fn two_factor_can_be_enabled_confirmed_and_disabled(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let confirmed = json!({ CONFIRMED_AT: laravel::now().timestamp().as_second() });

    app.post("/user/two-factor-authentication")
        .acting_as(&user)
        .with_session(confirmed.clone())
        .from("/settings/security")
        .await
        .assert_redirect_back()
        .assert_session_has("status", "two-factor-authentication-enabled");

    let user = fresh(&user).await?;
    let secret = two_factor::decrypt_secret(&user).expect("a secret was stored");
    assert!(user.two_factor_confirmed_at.is_none());
    assert_eq!(two_factor::recovery_codes(&user).len(), 8);

    app.get("/user/two-factor-secret-key")
        .acting_as(&user)
        .with_session(confirmed.clone())
        .await
        .assert_json(json!({ "secretKey": secret }));
    app.get("/user/two-factor-qr-code")
        .acting_as(&user)
        .with_session(confirmed.clone())
        .await
        .assert_ok()
        .assert_json_path(
            "url",
            two_factor::otpauth_url(&laravel::config().app.name, &user.email, &secret),
        );

    app.post("/user/confirmed-two-factor-authentication")
        .acting_as(&user)
        .with_session(confirmed.clone())
        .from("/settings/security")
        .form([("code", "000000")])
        .await
        .assert_invalid_in("confirmTwoFactorAuthentication", &["code"]);

    let code = two_factor::code_at(&secret, laravel::now().timestamp().as_second() / 30).unwrap();
    app.post("/user/confirmed-two-factor-authentication")
        .acting_as(&user)
        .with_session(confirmed.clone())
        .from("/settings/security")
        .form([("code", code.as_str())])
        .await
        .assert_session_has("status", "two-factor-authentication-confirmed");
    assert!(fresh(&user).await?.two_factor_confirmed_at.is_some());

    app.delete("/user/two-factor-authentication")
        .acting_as(&user)
        .with_session(confirmed)
        .from("/settings/security")
        .await
        .assert_session_has("status", "two-factor-authentication-disabled");
    assert!(fresh(&user).await?.two_factor_secret.is_none());

    Ok(())
}
