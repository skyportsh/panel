//! Ports of `tests/Feature/Settings` (profile, security, sessions, activity) and
//! `SecurityHeadersTest`.

use app::models::{ApiKey, Passkey, Server, User, UserActivity};
use app::services::{api_keys, password_resets};
use app::testing::user;
use laravel::auth::VerificationEmail;
use laravel::db;
use laravel::mail;
use laravel::testing::prelude::*;
use serde_json::json;

const NEW_PASSWORD: &str = "NewStrongPass123!";

async fn fresh(user: &User) -> laravel::Result<User> {
    User::find_or_fail(user.id).await
}

fn with_database_sessions() -> Application {
    app::testing::configure()
        .with_env("SESSION_DRIVER", "database")
        .create()
}

async fn insert_session(id: &str, user_id: i64, last_activity: i64) -> laravel::Result<()> {
    db::query!(
        "insert into sessions (id, user_id, ip_address, user_agent, payload, last_activity) values ({id}, {user_id}, '203.0.113.7', 'Firefox', '', {last_activity})"
    )
    .statement()
    .await?;
    Ok(())
}

async fn session_ids(user_id: i64) -> laravel::Result<Vec<String>> {
    let rows: Vec<(String,)> = db::default_connection()?
        .table("sessions")
        .filter(db::col("user_id").eq(user_id))
        .select(["id"])
        .get()
        .await?;
    Ok(rows.into_iter().map(|(id,)| id).collect())
}

// ---------------------------------------------------------------- profile

#[laravel::test]
async fn profile_page_is_displayed(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.get("/settings")
        .acting_as(&user)
        .await
        .assert_redirect_to("/settings/profile");
    app.get("/settings/profile")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("settings/profile")
        .equals("auth.user.email", user.email.as_str());

    Ok(())
}

#[laravel::test]
async fn the_preferences_page_is_for_signed_in_users(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.get("/settings/preferences").await.assert_redirect_to("/login");
    app.get("/settings/preferences")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("settings/preferences")
        .equals("auth.user.email", user.email.as_str());

    Ok(())
}

#[laravel::test]
async fn the_name_can_be_updated_without_a_password(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.patch("/settings/profile")
        .acting_as(&user)
        .form([("name", "Renamed"), ("email", user.email.as_str())])
        .await
        .assert_redirect_to("/settings/profile");

    let updated = fresh(&user).await?;
    assert_eq!(updated.name, "Renamed");
    assert!(updated.email_verified_at.is_some());

    Ok(())
}

#[laravel::test]
async fn a_case_only_email_change_needs_no_password_and_keeps_verification(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.patch("/settings/profile")
        .acting_as(&user)
        .form([
            ("name", user.name.as_str()),
            ("email", user.email.to_uppercase().as_str()),
        ])
        .await
        .assert_redirect_to("/settings/profile");

    let updated = fresh(&user).await?;
    assert_eq!(updated.email, user.email);
    assert!(updated.email_verified_at.is_some());

    Ok(())
}

#[laravel::test]
async fn an_email_change_needs_the_correct_current_password(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.patch("/settings/profile")
        .acting_as(&user)
        .from("/settings/profile")
        .form([("name", "Test"), ("email", "new@example.com")])
        .await
        .assert_redirect_back_with_errors(&["current_password"]);
    app.patch("/settings/profile")
        .acting_as(&user)
        .from("/settings/profile")
        .form([
            ("name", "Test"),
            ("email", "new@example.com"),
            ("current_password", "wrong"),
        ])
        .await
        .assert_redirect_back_with_errors(&["current_password"]);

    assert_eq!(fresh(&user).await?.email, user.email);

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn an_email_change_unverifies_the_account_and_revokes_other_sessions(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let user = user().await?;
    let now = laravel::now().timestamp().as_second();
    insert_session("other-device", user.id, now).await?;
    let remember_token = user.remember_token.clone();

    app.patch("/settings/profile")
        .acting_as(&user)
        .form([
            ("name", "Test"),
            ("email", "New@Example.com"),
            ("current_password", "password"),
        ])
        .await
        .assert_redirect_to("/settings/profile");

    let updated = fresh(&user).await?;
    assert_eq!(updated.email, "new@example.com");
    assert!(updated.email_verified_at.is_none());
    assert_ne!(updated.remember_token, remember_token);
    assert!(session_ids(user.id).await?.is_empty());
    mail.assert_queued_where::<VerificationEmail>(|queued| queued.has_to("new@example.com"));

    Ok(())
}

#[laravel::test]
async fn profile_updates_are_rate_limited(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    for _ in 0..6 {
        app.patch("/settings/profile")
            .acting_as(&user)
            .form([
                ("name", "Test"),
                ("email", "new@example.com"),
                ("current_password", "wrong"),
            ])
            .await
            .assert_redirect();
    }
    app.patch("/settings/profile")
        .acting_as(&user)
        .form([
            ("name", "Test"),
            ("email", "new@example.com"),
            ("current_password", "wrong"),
        ])
        .await
        .assert_too_many_requests();

    Ok(())
}

#[laravel::test]
async fn users_can_delete_their_account(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    password_resets::create_token(&user).await?.expect("not throttled");

    app.delete("/settings/profile")
        .acting_as(&user)
        .form([("password", "password")])
        .await
        .assert_redirect_to("/")
        .assert_guest();

    assert!(User::find(user.id).await?.is_none());
    assert_eq!(
        UserActivity::query()
            .filter(UserActivity::user_id.eq(user.id))
            .count()
            .await?,
        0
    );

    // A new account with the same email can't be reset with the old token.
    let token: Option<(String,)> = db::default_connection()?
        .table("password_reset_tokens")
        .filter(db::col("email").eq(&user.email))
        .select(["token"])
        .first()
        .await?;
    assert!(token.is_none());

    Ok(())
}

#[laravel::test]
async fn the_correct_password_is_needed_to_delete_an_account(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.delete("/settings/profile")
        .acting_as(&user)
        .from("/settings/profile")
        .form([("password", "wrong-password")])
        .await
        .assert_redirect_back_with_errors(&["password"]);

    assert!(User::find(user.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn server_owners_can_delete_their_account_with_their_servers(app: Application) -> laravel::Result<()> {
    let http = app::testing::fake_daemon();
    let node = app::testing::enrolled_node().await?;
    let http = http.with(
        &app::testing::daemon_url(&node, "/api/daemon/servers/*"),
        json!({ "ok": true, "volume_purged": true }),
    );
    let node_id = node.id;
    let server = Server::factory()
        .state(move |server, _| server.node_id(node_id))
        .create()
        .await?;
    let owner = User::find_or_fail(server.user_id).await?;

    app.delete("/settings/profile")
        .acting_as(&owner)
        .form([("password", "password")])
        .await
        .assert_redirect_to("/")
        .assert_guest();

    assert!(User::find(owner.id).await?.is_none());
    assert!(Server::find(server.id).await?.is_none());
    http.assert_sent_count(1);

    Ok(())
}

// ---------------------------------------------------------------- security

#[laravel::test]
async fn the_security_page_is_displayed_without_password_confirmation(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let user_id = user.id;
    Passkey::factory()
        .state(move |passkey, _| passkey.user_id(user_id))
        .create()
        .await?;

    app.get("/settings/security")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("settings/security")
        .equals("twoFactorEnabled", false)
        .equals("canManageTwoFactor", true)
        .has_count("passkeys", 1);

    Ok(())
}

#[laravel::test]
async fn the_password_can_be_updated(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.put("/settings/password")
        .acting_as(&user)
        .from("/settings/security")
        .form([
            ("current_password", "password"),
            ("password", NEW_PASSWORD),
            ("password_confirmation", NEW_PASSWORD),
        ])
        .await
        .assert_redirect_back_without_errors();

    assert!(app::support::hashing::verify_password(NEW_PASSWORD, fresh(&user).await?.password.as_str()).await);

    Ok(())
}

#[laravel::test]
async fn the_correct_password_is_needed_to_update_the_password(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.put("/settings/password")
        .acting_as(&user)
        .from("/settings/security")
        .form([
            ("current_password", "wrong-password"),
            ("password", NEW_PASSWORD),
            ("password_confirmation", NEW_PASSWORD),
        ])
        .await
        .assert_redirect_back_with_errors(&["current_password"]);

    Ok(())
}

#[laravel::test]
async fn the_password_can_be_updated_with_method_spoofing_and_is_recorded(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.post("/settings/password")
        .acting_as(&user)
        .from("/settings/security")
        .form([
            ("_method", "PUT"),
            ("current_password", "password"),
            ("password", NEW_PASSWORD),
            ("password_confirmation", NEW_PASSWORD),
        ])
        .await
        .assert_redirect_back_without_errors();

    let activity = UserActivity::first_where(UserActivity::user_id.eq(user.id))
        .await?
        .expect("the change was recorded");
    assert_eq!(activity.action, "Changed password");
    assert_eq!(activity.method, "PUT");
    let context = activity.context.unwrap_or_default().to_string();
    assert!(!context.contains(NEW_PASSWORD), "passwords are redacted: {context}");

    Ok(())
}

#[laravel::test]
// PHP renders its Inertia error page for a 405. The framework answers a wrong method before any
// middleware runs, so the Rust panel sends the framework's plain 405 page (see docs/architecture.md).
async fn wrong_methods_on_settings_pages_are_rejected(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.post("/settings/security")
        .acting_as(&user)
        .await
        .assert_status(405)
        .assert_header_contains("allow", "GET");

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn changing_the_password_revokes_other_sessions_and_api_key_caches(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let user_id = user.id;
    Passkey::factory()
        .state(move |passkey, _| passkey.user_id(user_id))
        .create()
        .await?;
    insert_session("other-device", user.id, laravel::now().timestamp().as_second()).await?;
    let remember_token = user.remember_token.clone();
    let key = ApiKey::factory()
        .state(move |key, _| key.user_id(user_id))
        .create()
        .await?;
    let cached = api_keys::verified_cache_key(&key.r#type, &key.identifier, &key.token_hash);
    laravel::cache::put(&cached, key.id, laravel::time::ToSpan::minutes(10)).await?;

    app.put("/settings/password")
        .acting_as(&user)
        .form([
            ("current_password", "password"),
            ("password", NEW_PASSWORD),
            ("password_confirmation", NEW_PASSWORD),
        ])
        .await
        .assert_redirect();

    assert!(!session_ids(user.id).await?.contains(&"other-device".to_owned()));
    assert_ne!(fresh(&user).await?.remember_token, remember_token);
    assert_eq!(
        Passkey::query().filter(Passkey::user_id.eq(user.id)).count().await?,
        1,
        "passkeys are kept"
    );
    assert!(
        laravel::cache::get::<i64>(&cached).await?.is_none(),
        "cached API key verifications are flushed"
    );

    Ok(())
}

// ---------------------------------------------------------------- sessions

#[laravel::test]
async fn the_sessions_page_explains_when_sessions_are_not_in_the_database(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.get("/settings/sessions")
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("settings/sessions")
        .equals("canManageSessions", false)
        .has("sessionManagementNotice")
        .has_count("sessions", 0);
    app.delete("/settings/sessions/some-id")
        .acting_as(&user)
        .from("/settings/sessions")
        .await
        .assert_redirect_back_with_errors(&["session"]);

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn the_sessions_page_lists_the_users_active_sessions(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let other = app::testing::user().await?;
    let now = laravel::now().timestamp().as_second();
    insert_session("mine", user.id, now - 120).await?;
    insert_session("expired", user.id, now - 60 * 60 * 24 * 365).await?;
    insert_session("theirs", other.id, now).await?;

    app.get("/settings/sessions")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("canManageSessions", true)
        .equals("sessions.0.id", "mine")
        .equals("sessions.0.last_activity", "2 minutes ago")
        .has_count("sessions", 1);

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn revoking_a_session_deletes_it_and_rotates_the_remember_token(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let other = app::testing::user().await?;
    let now = laravel::now().timestamp().as_second();
    insert_session("mine", user.id, now).await?;
    insert_session("theirs", other.id, now).await?;

    app.delete("/settings/sessions/theirs")
        .acting_as(&user)
        .from("/settings/sessions")
        .await
        .assert_redirect_back_with_errors(&["session"]);
    assert_eq!(fresh(&user).await?.remember_token, user.remember_token);

    app.delete("/settings/sessions/mine")
        .acting_as(&user)
        .from("/settings/sessions")
        .await
        .assert_redirect_back_without_errors()
        .assert_session_has("success", "Session revoked.");
    assert!(session_ids(user.id).await?.is_empty());
    assert_ne!(fresh(&user).await?.remember_token, user.remember_token);
    assert_eq!(session_ids(other.id).await?, ["theirs"]);

    let activity = UserActivity::first_where(UserActivity::user_id.eq(user.id))
        .await?
        .expect("recorded");
    assert!(
        !activity.path.contains("mine"),
        "session ids are redacted: {}",
        activity.path
    );

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn revoking_all_other_sessions(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let now = laravel::now().timestamp().as_second();
    insert_session("one", user.id, now).await?;
    insert_session("two", user.id, now).await?;

    app.delete("/settings/sessions")
        .acting_as(&user)
        .from("/settings/sessions")
        .await
        .assert_redirect_back_without_errors();

    assert!(session_ids(user.id).await?.is_empty());
    assert_ne!(fresh(&user).await?.remember_token, user.remember_token);

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn session_management_is_disabled_while_impersonating(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let admin = app::testing::admin().await?;
    let impersonating = json!({ "impersonator_id": admin.id });

    app.get("/settings/sessions")
        .acting_as(&user)
        .with_session(impersonating.clone())
        .await
        .assert_inertia()
        .equals("canManageSessions", false);
    app.delete("/settings/sessions")
        .acting_as(&user)
        .with_session(impersonating)
        .from("/settings/sessions")
        .await
        .assert_redirect_back_with_errors(&["session"]);

    Ok(())
}

// ---------------------------------------------------------------- activity

#[laravel::test]
async fn the_activity_page_is_paginated(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let user_id = user.id;
    UserActivity::factory()
        .count(7)
        .state(move |activity, _| activity.user_id(user_id))
        .create()
        .await?;

    app.get("/settings/activity")
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("settings/activity")
        .has_count("activities", 5)
        .equals("meta.total", 7)
        .equals("meta.lastPage", 2);

    Ok(())
}

#[laravel::test]
async fn read_only_visits_are_not_recorded(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.get("/settings/profile").acting_as(&user).await.assert_ok();

    assert_eq!(
        UserActivity::query()
            .filter(UserActivity::user_id.eq(user.id))
            .count()
            .await?,
        0
    );

    Ok(())
}

// ---------------------------------------------------------------- headers

fn csp_directive<'a>(csp: &'a str, name: &str) -> &'a str {
    csp.split(';')
        .map(str::trim)
        .find_map(|directive| directive.strip_prefix(name).map(str::trim))
        .unwrap_or_else(|| panic!("no {name} in {csp}"))
}

#[laravel::test]
async fn responses_have_secure_headers_and_a_strict_nonce_csp(app: Application) {
    let response = app.get("/login").await;
    response
        .assert_ok()
        .assert_header("permissions-policy", "camera=(), geolocation=(), microphone=()")
        .assert_header("referrer-policy", "strict-origin-when-cross-origin")
        .assert_header("x-content-type-options", "nosniff")
        .assert_header("x-frame-options", "DENY")
        .assert_header_missing("strict-transport-security");

    let csp = response.header("content-security-policy").expect("a CSP").to_owned();
    assert_eq!(csp_directive(&csp, "default-src"), "'self'");
    assert_eq!(csp_directive(&csp, "img-src"), "'self' data: blob: https://i.ibb.co");
    assert_eq!(csp_directive(&csp, "connect-src"), "'self' ws: wss:");
    assert_eq!(csp_directive(&csp, "frame-ancestors"), "'none'");
    assert_eq!(csp_directive(&csp, "object-src"), "'none'");
    let script_src = csp_directive(&csp, "script-src");
    let nonce = script_src
        .strip_prefix("'self' 'nonce-")
        .and_then(|rest| rest.strip_suffix('\''))
        .expect("a nonce");
    assert!(nonce.len() >= 20);
    assert!(!csp_directive(&csp, "style-src").contains("nonce-"));

    let html = response.text();
    let scripts: Vec<&str> = html
        .split("<script")
        .skip(1)
        .filter(|tag| !tag.starts_with(" type=\"application/json\""))
        .collect();
    assert!(!scripts.is_empty());
    for script in scripts {
        let attributes = &script[..script.find('>').unwrap()];
        if attributes.contains("application/json") {
            continue;
        }
        assert!(
            attributes.contains(&format!("nonce=\"{nonce}\"")),
            "script without the nonce: {attributes}"
        );
    }

    let second = app.get("/login").await;
    assert_ne!(
        second.header("content-security-policy").unwrap(),
        csp,
        "each response has its own nonce"
    );
}
