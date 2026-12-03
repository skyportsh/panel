//! The Client API's account endpoints: profile, password, activity, sessions and personal API
//! keys, with the activity log of API requests and the delegation (privilege-escalation) checks.
//! Ports the account and API key parts of `tests/Feature/Api/V1/ApiKeyAuthenticationTest.php` and
//! `ClientApiPermissionsTest.php`, plus the branches PHP leaves untested.

use std::net::IpAddr;

use app::http::handlers::api::server_access;
use app::models::{ApiKey, Server, ServerUser, User, UserActivity};
use app::services::api_key_authentication::{ApiAuth, EffectiveKey};
use app::services::api_keys::{self, ApiKeyChanges, NewApiKey, verified_cache_key};
use app::support::hashing::verify_password;
use app::support::time::iso8601;
use laravel::cache;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use serde_json::{Value, json};

fn with_database_sessions() -> Application {
    app::testing::configure()
        .with_env("SESSION_DRIVER", "database")
        .create()
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn ip(address: &str) -> IpAddr {
    address.parse().unwrap()
}

/// Issues a Client key for `user` through the service.
async fn issue(user: &User, attributes: NewApiKey) -> laravel::Result<(ApiKey, String)> {
    Ok(api_keys::create(user, ApiKey::TYPE_CLIENT, attributes)
        .await?
        .expect("the key is valid"))
}

async fn client_key(user: &User, permissions: &[&str]) -> laravel::Result<(ApiKey, String)> {
    issue(
        user,
        NewApiKey {
            name: "Key".to_owned(),
            permissions: strings(permissions),
            ..NewApiKey::default()
        },
    )
    .await
}

async fn server_for(owner: &User) -> laravel::Result<Server> {
    let owner_id = owner.id;
    Server::factory()
        .state(move |server, _| server.user_id(owner_id))
        .create()
        .await
}

async fn share(server: &Server, user: &User, permissions: &[&str]) -> laravel::Result<ServerUser> {
    let (server_id, user_id, email, permissions) = (server.id, user.id, user.email.clone(), json!(permissions));
    ServerUser::factory()
        .state(move |subuser, _| {
            subuser
                .server_id(server_id)
                .user_id(user_id)
                .email(email.clone())
                .permissions(permissions.clone())
        })
        .create()
        .await
}

async fn insert_session(id: &str, user_id: i64, last_activity: i64) -> laravel::Result<()> {
    db::query!(
        "insert into sessions (id, user_id, ip_address, user_agent, payload, last_activity) values ({id}, {user_id}, '127.0.0.1', 'Test', 'payload', {last_activity})"
    )
    .statement()
    .await?;
    Ok(())
}

async fn session_exists(id: &str) -> laravel::Result<bool> {
    let rows: Vec<(String,)> = db::default_connection()?
        .table("sessions")
        .filter(db::col("id").eq(id))
        .select(["id"])
        .get()
        .await?;
    Ok(!rows.is_empty())
}

/// The `source.field` of every error in an API error body.
fn error_fields(body: &Value) -> Vec<String> {
    body["errors"]
        .as_array()
        .map(|errors| {
            errors
                .iter()
                .filter_map(|error| error["source"]["field"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn days_from_now(days: i64) -> String {
    iso8601(&(laravel::now() + days.days()).timestamp())
}

// ---------------------------------------------------------------- ApiKeyAuthenticationTest

#[laravel::test]
async fn api_key_auth_cache_is_flushed_on_password_rotation_including_descendant_keys(
    app: Application,
) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (parent, parent_token) = client_key(&user, &["account.*"]).await?;
    let (child, child_token) = issue(
        &user,
        NewApiKey {
            name: "Child Account Key".to_owned(),
            permissions: strings(&["account.read"]),
            parent_id: Some(parent.id),
            ..NewApiKey::default()
        },
    )
    .await?;

    app.get("/api/v1/client/account").token(&parent_token).await.assert_ok();
    app.get("/api/v1/client/account").token(&child_token).await.assert_ok();
    let parent_cache = verified_cache_key(&parent.r#type, &parent.identifier, &parent.token_hash);
    let child_cache = verified_cache_key(&child.r#type, &child.identifier, &child.token_hash);
    assert!(cache::get::<Value>(&parent_cache).await?.is_some());
    assert!(cache::get::<Value>(&child_cache).await?.is_some());

    app.put("/api/v1/client/account/password")
        .token(&parent_token)
        .json(json!({
            "current_password": "password",
            "password": "RotatedStrongPass!42",
            "password_confirmation": "RotatedStrongPass!42",
        }))
        .await
        .assert_ok()
        .assert_json_path("object", "account_password")
        .assert_json_path("attributes.updated", true);

    assert!(cache::get::<Value>(&parent_cache).await?.is_none());
    assert!(cache::get::<Value>(&child_cache).await?.is_none());
    let stored = User::find_or_fail(user.id).await?;
    assert!(verify_password("RotatedStrongPass!42", stored.password.as_str()).await);

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn api_activity_audit_log_records_key_metadata_and_redacts_session_and_sensitive_query_parameters(
    app: Application,
) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (key, token) = client_key(&user, &["account.*"]).await?;
    let session_id = laravel::str::random(40);
    insert_session(&session_id, user.id, laravel::now().timestamp().as_second()).await?;

    app.delete(format!(
        "/api/v1/client/account/sessions/{session_id}?token=super-secret-query-value&page=1"
    ))
    .token(&token)
    .await
    .assert_no_content();

    let activity = UserActivity::query()
        .order_by(UserActivity::id.desc())
        .first()
        .await?
        .expect("the request is recorded");
    let context = activity.context.clone().unwrap();
    assert_eq!(activity.path, "/api/v1/client/account/sessions/[redacted]");
    assert!(!activity.path.contains(&session_id));
    assert_eq!(
        activity.route_name.as_deref(),
        Some("api.v1.client.account.sessions.destroy")
    );
    assert_eq!(activity.method, "DELETE");
    assert_eq!(activity.status_code, Some(204));
    assert_eq!(activity.user_id, user.id);
    assert_eq!(activity.action, "Api V1 Client Account Sessions Destroy");
    assert_eq!(context["api_key_id"], json!(key.id));
    assert_eq!(context["api_key_identifier"], json!(key.identifier));
    assert_eq!(context["api_key_type"], json!("client"));
    assert!(context["query"].get("token").is_none());
    assert_eq!(context["query"]["page"], json!("1"));
    assert_eq!(context["route_parameters"], json!([]));
    assert_eq!(
        context["full_url"],
        json!("http://localhost/api/v1/client/account/sessions/[redacted]")
    );
    assert!(!session_exists(&session_id).await?);

    Ok(())
}

#[laravel::test]
async fn api_reads_and_unauthenticated_requests_are_not_recorded(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (key, token) = client_key(&user, &["account.read", "account.api_keys.*"]).await?;

    app.get("/api/v1/client/account").token(&token).await.assert_ok();
    app.patch("/api/v1/client/account")
        .json(json!({ "name": "x", "email": "x@example.com" }))
        .await
        .assert_unauthorized();
    assert_eq!(UserActivity::query().count().await?, 0);

    // A denied write is still recorded, with its status and the route's parameters.
    app.patch("/api/v1/client/account")
        .token(&token)
        .json(json!({ "name": "x" }))
        .await
        .assert_forbidden();
    app.delete(format!("/api/v1/client/account/api-keys/{}", key.id))
        .token(&token)
        .await
        .assert_no_content();
    let rows = UserActivity::query().order_by(UserActivity::id.asc()).get().await?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].status_code, Some(403));
    assert_eq!(rows[0].path, "/api/v1/client/account");
    assert_eq!(
        rows[1].context.as_ref().unwrap()["route_parameters"],
        json!({ "apiKey": key.id.to_string() })
    );
    assert_eq!(rows[1].context.as_ref().unwrap()["query"], json!([]));

    Ok(())
}

// ---------------------------------------------------------------- account

#[laravel::test]
async fn account_update_changes_the_name_and_flushes_cached_keys(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (key, token) = client_key(&user, &["account.read", "account.update"]).await?;
    app.get("/api/v1/client/account").token(&token).await.assert_ok();
    let cached = verified_cache_key(&key.r#type, &key.identifier, &key.token_hash);
    assert!(cache::get::<Value>(&cached).await?.is_some());

    app.patch("/api/v1/client/account")
        .token(&token)
        .json(json!({ "name": "Renamed", "email": format!("  {}  ", user.email.to_uppercase()) }))
        .await
        .assert_ok()
        .assert_json_path("object", "user")
        .assert_json_path("attributes.name", "Renamed")
        .assert_json_path("attributes.email", user.email.to_lowercase())
        .assert_json_path("attributes.id", user.id);

    let stored = User::find_or_fail(user.id).await?;
    assert_eq!(stored.name, "Renamed");
    assert!(stored.email_verified_at.is_some());
    assert!(cache::get::<Value>(&cached).await?.is_none());

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn account_email_changes_need_the_current_password_and_revoke_sessions(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let other = app::testing::user().await?;
    let (_, token) = client_key(&user, &["account.update"]).await?;
    insert_session("browser-session", user.id, laravel::now().timestamp().as_second()).await?;

    app.patch("/api/v1/client/account")
        .token(&token)
        .json(json!({ "name": "Name", "email": "new@example.com" }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.code", "ValidationException")
        .assert_json_path("errors.0.source.field", "current_password")
        .assert_json_path(
            "errors.0.detail",
            "Your current password is required to change your email address.",
        );
    app.patch("/api/v1/client/account")
        .token(&token)
        .json(json!({ "name": "Name", "email": "new@example.com", "current_password": "wrong" }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "current_password")
        .assert_json_path(
            "errors.0.detail",
            "The provided password does not match your current password.",
        );
    app.patch("/api/v1/client/account")
        .token(&token)
        .json(json!({ "name": "Name", "email": other.email, "current_password": "password" }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "email");
    app.patch("/api/v1/client/account")
        .token(&token)
        .json(json!({ "email": "not-an-email" }))
        .await
        .assert_unprocessable()
        .assert_json_path("message", "The name field is required. (and 1 more error)");
    assert!(session_exists("browser-session").await?);

    app.patch("/api/v1/client/account")
        .token(&token)
        .json(json!({ "name": "Name", "email": "New@Example.com", "current_password": "password" }))
        .await
        .assert_ok()
        .assert_json_path("attributes.email", "new@example.com")
        .assert_json_path("attributes.email_verified_at", Value::Null);

    let stored = User::find_or_fail(user.id).await?;
    assert_eq!(stored.email, "new@example.com");
    assert!(stored.email_verified_at.is_none());
    assert!(!session_exists("browser-session").await?);
    assert_ne!(
        stored.remember_token.map(|token| token.as_str().to_owned()),
        user.remember_token.map(|token| token.as_str().to_owned())
    );

    Ok(())
}

#[laravel::test]
async fn account_password_updates_check_the_current_password_and_the_rules(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (_, token) = client_key(&user, &["account.password"]).await?;

    app.put("/api/v1/client/account/password")
        .token(&token)
        .json(json!({
            "current_password": "wrong",
            "password": "RotatedStrongPass!42",
            "password_confirmation": "RotatedStrongPass!42",
        }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "current_password");
    app.put("/api/v1/client/account/password")
        .token(&token)
        .json(json!({ "current_password": "password", "password": "short", "password_confirmation": "short" }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "password");
    app.put("/api/v1/client/account/password")
        .token(&token)
        .json(json!({
            "current_password": "password",
            "password": "RotatedStrongPass!42",
            "password_confirmation": "Different!42abc",
        }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "password");
    let stored = User::find_or_fail(user.id).await?;
    assert!(verify_password("password", stored.password.as_str()).await);

    // The key that changed the password keeps working.
    app.put("/api/v1/client/account/password")
        .token(&token)
        .json(json!({
            "current_password": "password",
            "password": "RotatedStrongPass!42",
            "password_confirmation": "RotatedStrongPass!42",
        }))
        .await
        .assert_ok();
    app.put("/api/v1/client/account/password")
        .token(&token)
        .json(json!({
            "current_password": "password",
            "password": "AnotherStrongPass!43",
            "password_confirmation": "AnotherStrongPass!43",
        }))
        .await
        .assert_unprocessable();

    Ok(())
}

#[laravel::test]
async fn account_endpoints_require_their_permissions(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (other_key, _) = client_key(&user, &["account.read"]).await?;
    let (_, token) = client_key(&user, &["account.read"]).await?;

    let denied = [
        ("PATCH", "/api/v1/client/account".to_owned(), "account.update"),
        ("PUT", "/api/v1/client/account/password".to_owned(), "account.password"),
        (
            "GET",
            "/api/v1/client/account/activity".to_owned(),
            "account.activity.read",
        ),
        (
            "GET",
            "/api/v1/client/account/sessions".to_owned(),
            "account.sessions.read",
        ),
        (
            "DELETE",
            "/api/v1/client/account/sessions/abc".to_owned(),
            "account.sessions.delete",
        ),
        (
            "GET",
            "/api/v1/client/account/api-keys".to_owned(),
            "account.api_keys.read",
        ),
        (
            "POST",
            "/api/v1/client/account/api-keys".to_owned(),
            "account.api_keys.create",
        ),
        (
            "GET",
            format!("/api/v1/client/account/api-keys/{}", other_key.id),
            "account.api_keys.read",
        ),
        (
            "PATCH",
            format!("/api/v1/client/account/api-keys/{}", other_key.id),
            "account.api_keys.update",
        ),
        (
            "DELETE",
            format!("/api/v1/client/account/api-keys/{}", other_key.id),
            "account.api_keys.delete",
        ),
    ];
    for (method, uri, permission) in denied {
        let request = match method {
            "GET" => app.get(&uri),
            "POST" => app.post(&uri),
            "PUT" => app.put(&uri),
            "PATCH" => app.patch(&uri),
            _ => app.delete(&uri),
        };
        request
            .token(&token)
            .json(json!({ "name": "" }))
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.code", "AuthorizationException")
            .assert_json_path(
                "message",
                format!("This API key does not have the required permission ({permission})."),
            );
    }

    Ok(())
}

// ---------------------------------------------------------------- activity

#[laravel::test]
async fn account_activity_lists_the_users_entries_with_filters_and_pagination(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let other = app::testing::user().await?;
    let (_, token) = client_key(&user, &["account.activity.read"]).await?;
    for (action, method, path) in [
        ("Updated profile", "PATCH", "/settings/profile"),
        ("Logged in", "POST", "/login"),
        ("Revoked session", "DELETE", "/settings/sessions/[redacted]"),
    ] {
        create!(UserActivity::factory() {
            user: &user,
            action: action,
            method: method,
            path: path,
            context: json!({ "query": [], "admin_audit": true, "target_user_id": 3, "account_matched": true, "kept": 1 }),
        })
        .await?;
    }
    create!(UserActivity::factory() { user: &other, action: "Logged in", method: "POST" }).await?;

    let response = app.get("/api/v1/client/account/activity").token(&token).await;
    response
        .assert_ok()
        .assert_json_path("object", "list")
        .assert_json_count_at("data", 3)
        .assert_json_path("data.0.object", "activity")
        .assert_json_path("data.0.attributes.action", "Revoked session")
        .assert_json_path("data.0.attributes.context", json!({ "query": [], "kept": 1 }))
        .assert_json_path("data.2.attributes.action", "Updated profile")
        .assert_json_path("meta.pagination.mode", "offset")
        .assert_json_path("meta.pagination.total", 3)
        .assert_json_path("meta.pagination.count", 3)
        .assert_json_path("meta.pagination.per_page", 25)
        .assert_json_path("meta.pagination.current_page", 1)
        .assert_json_path("meta.pagination.total_pages", 1)
        .assert_json_path("meta.pagination.links.next", Value::Null)
        .assert_json_path("meta.pagination.links.previous", Value::Null);

    app.get("/api/v1/client/account/activity?method=post")
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.action", "Logged in");
    app.get("/api/v1/client/account/activity?search=profile")
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.path", "/settings/profile");
    app.get("/api/v1/client/account/activity?search=Revoked")
        .token(&token)
        .await
        .assert_json_count_at("data", 1);

    let page = app
        .get("/api/v1/client/account/activity?per_page=2&page=1&search=%20")
        .token(&token)
        .await;
    page.assert_ok()
        .assert_json_count_at("data", 2)
        .assert_json_path("meta.pagination.per_page", 2)
        .assert_json_path("meta.pagination.total_pages", 2)
        .assert_json_path(
            "meta.pagination.links.next",
            "http://localhost/api/v1/client/account/activity?per_page=2&search=%20&page=2",
        );
    app.get("/api/v1/client/account/activity?per_page=2&page=2")
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("meta.pagination.current_page", 2)
        .assert_json_path(
            "meta.pagination.links.previous",
            "http://localhost/api/v1/client/account/activity?per_page=2&page=1",
        );
    app.get("/api/v1/client/account/activity?per_page=500")
        .token(&token)
        .await
        .assert_json_path("meta.pagination.per_page", 100);
    app.get("/api/v1/client/account/activity?per_page=abc")
        .token(&token)
        .await
        .assert_json_path("meta.pagination.per_page", 1)
        .assert_json_count_at("data", 1);

    Ok(())
}

#[laravel::test]
async fn lists_page_by_cursor_on_request(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (_, token) = client_key(&user, &["account.activity.read"]).await?;
    for _ in 0..3 {
        create!(UserActivity::factory() { user: &user }).await?;
    }
    let ids: Vec<i64> = UserActivity::query()
        .order_by(UserActivity::id.desc())
        .get()
        .await?
        .iter()
        .map(|activity| activity.id)
        .collect();

    let first = app
        .get("/api/v1/client/account/activity?pagination=cursor&per_page=2")
        .token(&token)
        .await;
    first
        .assert_ok()
        .assert_json_path("meta.pagination.mode", "cursor")
        .assert_json_path("meta.pagination.count", 2)
        .assert_json_path("meta.pagination.per_page", 2)
        .assert_json_path("meta.pagination.has_more_pages", true)
        .assert_json_path("meta.pagination.previous_cursor", Value::Null)
        .assert_json_path("meta.pagination.links.previous", Value::Null)
        .assert_json_path("data.0.attributes.id", ids[0])
        .assert_json_missing_path("meta.pagination.total");
    let cursor = first.json()["meta"]["pagination"]["next_cursor"]
        .as_str()
        .expect("a next cursor")
        .to_owned();
    let next_link = first.json()["meta"]["pagination"]["links"]["next"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(next_link.contains("pagination=cursor"));
    assert!(next_link.contains(&format!("cursor={cursor}")));

    app.get(format!("/api/v1/client/account/activity?per_page=2&cursor={cursor}"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("meta.pagination.mode", "cursor")
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", ids[2])
        .assert_json_path("meta.pagination.has_more_pages", false)
        .assert_json_path("meta.pagination.next_cursor", Value::Null);

    Ok(())
}

// ---------------------------------------------------------------- sessions

#[laravel::test]
async fn sessions_are_unmanaged_without_the_database_driver(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let (_, token) = client_key(&user, &["account.sessions.*"]).await?;

    app.get("/api/v1/client/account/sessions")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("data", json!([]))
        .assert_json_path("meta.session_driver", "memory")
        .assert_json_path("meta.managed", false)
        .assert_json_path(
            "meta.pagination",
            json!({ "mode": "collection", "total": 0, "count": 0 }),
        );
    app.delete("/api/v1/client/account/sessions/abc")
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.code", "SessionDriverUnsupported")
        .assert_json_path(
            "message",
            "Session revocation is only available when the database session driver is enabled.",
        );

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn sessions_list_and_revoke_the_users_active_sessions(app: Application) -> laravel::Result<()> {
    let user = app::testing::user().await?;
    let other = app::testing::user().await?;
    let (_, token) = client_key(&user, &["account.sessions.*"]).await?;
    let now = laravel::now().timestamp().as_second();
    insert_session("recent", user.id, now - 10).await?;
    insert_session("newest", user.id, now).await?;
    insert_session("expired", user.id, now - 3 * 3600).await?;
    insert_session("foreign", other.id, now).await?;

    app.get("/api/v1/client/account/sessions")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 2)
        .assert_json_path("data.0.object", "session")
        .assert_json_path("data.0.attributes.id", "newest")
        .assert_json_path("data.0.attributes.ip_address", "127.0.0.1")
        .assert_json_path("data.0.attributes.user_agent", "Test")
        .assert_json_path(
            "data.0.attributes.last_activity_at",
            iso8601(&Timestamp::from_second(now).unwrap()),
        )
        .assert_json_path("data.1.attributes.id", "recent")
        .assert_json_path("meta.session_driver", "database")
        .assert_json_path("meta.managed", true)
        .assert_json_path("meta.pagination.mode", "collection")
        .assert_json_path("meta.pagination.total", 2);

    app.delete("/api/v1/client/account/sessions/foreign")
        .token(&token)
        .await
        .assert_not_found()
        .assert_json_path("errors.0.code", "NotFoundHttpException")
        .assert_json_path("message", "Session not found.");
    assert!(session_exists("foreign").await?);

    app.delete("/api/v1/client/account/sessions/recent")
        .token(&token)
        .await
        .assert_no_content();
    assert!(!session_exists("recent").await?);
    assert!(session_exists("newest").await?);
    let stored = User::find_or_fail(user.id).await?;
    assert_ne!(
        stored.remember_token.map(|token| token.as_str().to_owned()),
        user.remember_token.map(|token| token.as_str().to_owned())
    );

    Ok(())
}

// ---------------------------------------------------------------- personal API keys

#[laravel::test]
async fn api_keys_are_listed_shown_and_scoped_to_the_users_client_keys(app: Application) -> laravel::Result<()> {
    let user = app::testing::admin().await?;
    let other = app::testing::user().await?;
    let (caller, token) = client_key(&user, &["account.api_keys.read"]).await?;
    let (named, _) = issue(
        &user,
        NewApiKey {
            name: "Deploy bot".to_owned(),
            permissions: strings(&["server.read"]),
            ..NewApiKey::default()
        },
    )
    .await?;
    let (application, _) = api_keys::create(
        &user,
        ApiKey::TYPE_APPLICATION,
        NewApiKey {
            name: "Admin".to_owned(),
            permissions: strings(&["admin.users.read"]),
            ..NewApiKey::default()
        },
    )
    .await?
    .unwrap();
    let (foreign, _) = client_key(&other, &["server.read"]).await?;

    app.get("/api/v1/client/account/api-keys")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 2)
        .assert_json_path("data.0.object", "api_key")
        .assert_json_path("data.0.attributes.id", named.id)
        .assert_json_path("data.0.attributes.name", "Deploy bot")
        .assert_json_path("data.1.attributes.id", caller.id)
        .assert_json_missing_path("data.0.attributes.user")
        .assert_json_path("meta.pagination.total", 2);
    app.get("/api/v1/client/account/api-keys?search=deploy")
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", named.id);
    app.get(format!(
        "/api/v1/client/account/api-keys?search={}",
        &caller.identifier[..8]
    ))
    .token(&token)
    .await
    .assert_json_count_at("data", 1)
    .assert_json_path("data.0.attributes.id", caller.id);

    app.get(format!("/api/v1/client/account/api-keys/{}", named.id))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "api_key")
        .assert_json_path("attributes.masked_token", named.masked_token())
        .assert_json_path("attributes.permissions", json!(["server.read"]));
    for missing in [foreign.id, application.id] {
        app.get(format!("/api/v1/client/account/api-keys/{missing}"))
            .token(&token)
            .await
            .assert_not_found()
            .assert_json_path("message", "API key not found.");
    }
    app.get("/api/v1/client/account/api-keys/999999")
        .token(&token)
        .await
        .assert_not_found()
        .assert_json_path("errors.0.code", "NotFoundHttpException")
        .assert_json_path("message", "The requested resource could not be found.");

    Ok(())
}

#[laravel::test]
async fn client_api_enforces_anti_privilege_escalation_when_creating_or_updating_keys_via_api(
    app: Application,
) -> laravel::Result<()> {
    let owner = app::testing::user().await?;
    let server1 = server_for(&owner).await?;
    let server2 = server_for(&owner).await?;
    let (_, limited) = issue(
        &owner,
        NewApiKey {
            name: "Delegator Key".to_owned(),
            permissions: strings(&["account.api_keys.*", "server.read", "backup.read"]),
            allowed_servers: Some(vec![server1.id]),
            ..NewApiKey::default()
        },
    )
    .await?;

    app.post("/api/v1/client/account/api-keys")
        .token(&limited)
        .json(
            json!({ "name": "Escalated Perm Key", "permissions": ["backup.create"], "allowed_servers": [server1.id] }),
        )
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "PrivilegeEscalationDenied")
        .assert_json_path("message", "Cannot grant permissions beyond the authenticating API key.");
    app.post("/api/v1/client/account/api-keys")
        .token(&limited)
        .json(json!({ "name": "Escalated Server Scope", "permissions": ["server.read"], "allowed_servers": [server1.id, server2.id] }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "PrivilegeEscalationDenied")
        .assert_json_path(
            "message",
            "Cannot scope an API key to servers outside the authenticating API key.",
        );
    app.post("/api/v1/client/account/api-keys")
        .token(&limited)
        .json(json!({ "name": "Unscoped Escalation", "permissions": ["server.read"], "allowed_servers": null }))
        .await
        .assert_forbidden();

    let created = app
        .post("/api/v1/client/account/api-keys")
        .token(&limited)
        .json(json!({ "name": "Valid Sub Key", "permissions": ["server.read", "backup.read"], "allowed_servers": [server1.id] }))
        .await;
    created
        .assert_created()
        .assert_json_path("object", "api_key")
        .assert_json_path("attributes.permissions", json!(["server.read", "backup.read"]))
        .assert_json_path("attributes.allowed_servers", json!([server1.id]));
    let secret = created.json()["meta"]["secret_token"].as_str().unwrap().to_owned();
    assert!(secret.starts_with("skp_c_"));

    let (broader, _) = client_key(&owner, &["*"]).await?;
    ApiKey::query()
        .filter(ApiKey::id.eq(broader.id))
        .update()
        .revoked_at(Some(laravel::now().timestamp()))
        .await?;
    app.patch(format!("/api/v1/client/account/api-keys/{}", broader.id))
        .token(&limited)
        .json(json!({ "revoked": false }))
        .await
        .assert_forbidden()
        .assert_json_path(
            "message",
            "Cannot modify or revoke an API key with broader permissions than the authenticating key.",
        );
    app.delete(format!("/api/v1/client/account/api-keys/{}", broader.id))
        .token(&limited)
        .await
        .assert_forbidden();
    assert!(ApiKey::find_or_fail(broader.id).await?.revoked_at.is_some());

    Ok(())
}

#[laravel::test]
async fn client_api_child_keys_inherit_parent_ip_expiry_rate_limit_and_cascade_revoke(
    app: Application,
) -> laravel::Result<()> {
    let owner = app::testing::user().await?;
    let parent_expiry = (laravel::now() + 5.days()).timestamp();
    let (parent, parent_token) = issue(
        &owner,
        NewApiKey {
            name: "Parent Scoped Key".to_owned(),
            permissions: strings(&["account.api_keys.*", "account.read"]),
            allowed_ips: Some(strings(&["203.0.113.0/24"])),
            expires_at: Some(parent_expiry),
            rate_limit: Some(20),
            ..NewApiKey::default()
        },
    )
    .await?;
    let from = ip("203.0.113.10");
    let attempt = |body: Value| {
        app.post("/api/v1/client/account/api-keys")
            .with_ip(from)
            .token(&parent_token)
            .json(body)
    };

    attempt(json!({ "name": "Child Null IP", "permissions": ["account.read"], "allowed_ips": null, "expires_at": days_from_now(1), "rate_limit": 10 }))
        .await
        .assert_forbidden()
        .assert_json_path(
            "message",
            "Cannot scope an API key outside the authenticating API key IP allowlist.",
        );
    attempt(json!({ "name": "Child Outside CIDR", "permissions": ["account.read"], "allowed_ips": ["203.0.114.5"], "expires_at": days_from_now(1), "rate_limit": 10 }))
        .await
        .assert_forbidden();
    attempt(json!({ "name": "Child Long Expiry", "permissions": ["account.read"], "allowed_ips": ["203.0.113.128/25"], "expires_at": days_from_now(10), "rate_limit": 10 }))
        .await
        .assert_forbidden()
        .assert_json_path(
            "message",
            "Cannot extend an API key beyond the expiration of the authenticating API key.",
        );
    attempt(json!({ "name": "Child High Rate Limit", "permissions": ["account.read"], "allowed_ips": ["203.0.113.128/25"], "expires_at": days_from_now(1), "rate_limit": 50 }))
        .await
        .assert_forbidden()
        .assert_json_path("message", "Cannot exceed the rate limit of the authenticating API key.");

    let created = attempt(json!({ "name": "Valid Contained Child", "permissions": ["account.read"], "allowed_ips": "203.0.113.128/25", "expires_at": days_from_now(1), "rate_limit": 10 })).await;
    created
        .assert_created()
        .assert_json_path("attributes.allowed_ips", json!(["203.0.113.128/25"]))
        .assert_json_path("attributes.rate_limit", 10);
    let child_id = created.json()["attributes"]["id"].as_i64().unwrap();
    let child_token = created.json()["meta"]["secret_token"].as_str().unwrap().to_owned();
    assert_eq!(ApiKey::find_or_fail(child_id).await?.parent_id, Some(parent.id));

    app.get("/api/v1/client/account")
        .with_ip(ip("203.0.113.130"))
        .token(&child_token)
        .await
        .assert_ok();

    api_keys::update(
        &parent,
        ApiKeyChanges {
            revoked: Some(true),
            ..ApiKeyChanges::default()
        },
    )
    .await?
    .unwrap();
    app.get("/api/v1/client/account")
        .with_ip(ip("203.0.113.130"))
        .token(&child_token)
        .await
        .assert_unauthorized();

    Ok(())
}

#[laravel::test]
async fn child_keys_cannot_delegate_beyond_a_narrowed_parent(app: Application) -> laravel::Result<()> {
    let owner = app::testing::user().await?;
    let server = server_for(&owner).await?;
    let (parent, parent_token) = issue(
        &owner,
        NewApiKey {
            name: "Dynamic Parent Key".to_owned(),
            permissions: strings(&["account.*", "server.read"]),
            allowed_ips: Some(strings(&["203.0.113.0/24"])),
            ..NewApiKey::default()
        },
    )
    .await?;
    let created = app
        .post("/api/v1/client/account/api-keys")
        .with_ip(ip("203.0.113.5"))
        .token(&parent_token)
        .json(
            json!({ "name": "Child", "permissions": ["account.*", "server.read"], "allowed_ips": ["203.0.113.0/24"] }),
        )
        .await;
    created.assert_created();
    let child_token = created.json()["meta"]["secret_token"].as_str().unwrap().to_owned();

    api_keys::update(
        &parent,
        ApiKeyChanges {
            allowed_ips: Some(Some(strings(&["203.0.113.128/25"]))),
            ..ApiKeyChanges::default()
        },
    )
    .await?
    .unwrap();
    app.get("/api/v1/client/account")
        .with_ip(ip("203.0.113.5"))
        .token(&child_token)
        .await
        .assert_forbidden();
    app.post("/api/v1/client/account/api-keys")
        .with_ip(ip("203.0.113.130"))
        .token(&child_token)
        .json(json!({ "name": "Escalated Grandchild", "permissions": ["account.read"], "allowed_ips": ["203.0.113.0/24"], "allowed_servers": [server.id] }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "PrivilegeEscalationDenied");
    app.post("/api/v1/client/account/api-keys")
        .with_ip(ip("203.0.113.130"))
        .token(&child_token)
        .json(json!({ "name": "Grandchild", "permissions": ["account.read"], "allowed_ips": ["203.0.113.130"] }))
        .await
        .assert_created();

    Ok(())
}

/// `ensureTargetKeyWithinDelegationEnvelope`: a narrow key can't change or delete a sibling that
/// reaches further than itself in any one of server scope, IP allowlist, lifetime or rate limit.
#[laravel::test]
async fn keys_cannot_manage_siblings_broader_in_scope_ips_lifetime_or_rate_limit(
    app: Application,
) -> laravel::Result<()> {
    let owner = app::testing::user().await?;
    let server = server_for(&owner).await?;
    let other = server_for(&owner).await?;
    let limit = (laravel::now() + 5.days()).timestamp();
    let narrow = |name: &str| NewApiKey {
        name: name.to_owned(),
        permissions: strings(&["server.read"]),
        allowed_servers: Some(vec![server.id]),
        allowed_ips: Some(strings(&["203.0.113.128/25"])),
        expires_at: Some((laravel::now() + 1.days()).timestamp()),
        rate_limit: Some(10),
        ..NewApiKey::default()
    };
    let (_, delegator) = issue(
        &owner,
        NewApiKey {
            name: "Delegator".to_owned(),
            permissions: strings(&["account.api_keys.*", "server.read"]),
            allowed_servers: Some(vec![server.id]),
            allowed_ips: Some(strings(&["203.0.113.0/24"])),
            expires_at: Some(limit),
            rate_limit: Some(20),
            ..NewApiKey::default()
        },
    )
    .await?;
    let from = ip("203.0.113.10");

    let cases = [
        (
            NewApiKey {
                allowed_servers: Some(vec![server.id, other.id]),
                ..narrow("Wider servers")
            },
            "Cannot modify or revoke an API key scoped outside the authenticating key.",
        ),
        (
            NewApiKey {
                allowed_servers: None,
                ..narrow("Every server")
            },
            "Cannot modify or revoke an API key scoped outside the authenticating key.",
        ),
        (
            NewApiKey {
                allowed_ips: Some(strings(&["198.51.100.7"])),
                ..narrow("Other network")
            },
            "Cannot modify or revoke an API key with a broader IP allowlist than the authenticating key.",
        ),
        (
            NewApiKey {
                allowed_ips: None,
                ..narrow("Any address")
            },
            "Cannot modify or revoke an API key with a broader IP allowlist than the authenticating key.",
        ),
        (
            NewApiKey {
                expires_at: Some((laravel::now() + 10.days()).timestamp()),
                ..narrow("Outlives")
            },
            "Cannot modify or revoke an API key that outlives the authenticating key.",
        ),
        (
            NewApiKey {
                expires_at: None,
                ..narrow("Never expires")
            },
            "Cannot modify or revoke an API key that outlives the authenticating key.",
        ),
        (
            NewApiKey {
                rate_limit: Some(50),
                ..narrow("Faster")
            },
            "Cannot modify or revoke an API key with a higher rate limit than the authenticating key.",
        ),
        (
            NewApiKey {
                rate_limit: None,
                ..narrow("Default rate")
            },
            "Cannot modify or revoke an API key with a higher rate limit than the authenticating key.",
        ),
    ];
    for (attributes, message) in cases {
        let name = attributes.name.clone();
        let (target, _) = issue(&owner, attributes).await?;
        app.patch(format!("/api/v1/client/account/api-keys/{}", target.id))
            .with_ip(from)
            .token(&delegator)
            .json(json!({ "name": "Renamed" }))
            .await
            .assert_forbidden()
            .assert_json_path("message", message);
        app.delete(format!("/api/v1/client/account/api-keys/{}", target.id))
            .with_ip(from)
            .token(&delegator)
            .await
            .assert_forbidden()
            .assert_json_path("message", message);
        assert_eq!(ApiKey::find_or_fail(target.id).await?.name, name);
    }

    // A sibling inside every limit, at the limits themselves, can be managed.
    let (inside, _) = issue(
        &owner,
        NewApiKey {
            allowed_ips: Some(strings(&["203.0.113.0/24"])),
            expires_at: Some(limit),
            rate_limit: Some(20),
            ..narrow("Inside")
        },
    )
    .await?;
    app.patch(format!("/api/v1/client/account/api-keys/{}", inside.id))
        .with_ip(from)
        .token(&delegator)
        .json(json!({ "name": "Renamed" }))
        .await
        .assert_ok()
        .assert_json_path("attributes.name", "Renamed");
    app.delete(format!("/api/v1/client/account/api-keys/{}", inside.id))
        .with_ip(from)
        .token(&delegator)
        .await
        .assert_no_content();
    assert!(ApiKey::find(inside.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn deleting_a_user_forgets_their_cached_keys(app: Application) -> laravel::Result<()> {
    let owner = app::testing::user().await?;
    let (parent, parent_token) = client_key(&owner, &["account.*"]).await?;
    let (child, child_token) = issue(
        &owner,
        NewApiKey {
            name: "Child".to_owned(),
            permissions: strings(&["account.read"]),
            parent_id: Some(parent.id),
            ..NewApiKey::default()
        },
    )
    .await?;
    app.get("/api/v1/client/account").token(&parent_token).await.assert_ok();
    app.get("/api/v1/client/account").token(&child_token).await.assert_ok();
    let cached = [
        verified_cache_key(ApiKey::TYPE_CLIENT, &parent.identifier, &parent.token_hash),
        verified_cache_key(ApiKey::TYPE_CLIENT, &child.identifier, &child.token_hash),
    ];
    for key in &cached {
        assert!(cache::get::<Value>(key).await?.is_some());
    }

    let result = app::services::user_deletion::delete(&owner).await?;
    assert_eq!(result.deleted_users, 1);

    for key in &cached {
        assert!(cache::get::<Value>(key).await?.is_none(), "{key} is still cached");
    }
    app.get("/api/v1/client/account")
        .token(&parent_token)
        .await
        .assert_unauthorized();
    app.get("/api/v1/client/account")
        .token(&child_token)
        .await
        .assert_unauthorized();

    Ok(())
}

#[laravel::test]
async fn deleting_a_parent_key_through_the_api_deletes_its_children(app: Application) -> laravel::Result<()> {
    let owner = app::testing::user().await?;
    let (root, root_token) = client_key(&owner, &["account.*"]).await?;
    let (parent, _) = issue(
        &owner,
        NewApiKey {
            name: "Parent".to_owned(),
            permissions: strings(&["account.read"]),
            parent_id: Some(root.id),
            ..NewApiKey::default()
        },
    )
    .await?;
    let (child, child_token) = issue(
        &owner,
        NewApiKey {
            name: "Child".to_owned(),
            permissions: strings(&["account.read"]),
            parent_id: Some(parent.id),
            ..NewApiKey::default()
        },
    )
    .await?;
    app.get("/api/v1/client/account").token(&child_token).await.assert_ok();

    app.delete(format!("/api/v1/client/account/api-keys/{}", parent.id))
        .token(&root_token)
        .await
        .assert_no_content();
    assert!(ApiKey::find(parent.id).await?.is_none());
    assert!(ApiKey::find(child.id).await?.is_none());
    app.get("/api/v1/client/account")
        .token(&child_token)
        .await
        .assert_unauthorized();

    Ok(())
}

#[laravel::test]
async fn client_api_authorizes_form_requests_before_validation_on_api_key_updates(
    app: Application,
) -> laravel::Result<()> {
    let owner_a = app::testing::user().await?;
    let owner_b = app::testing::user().await?;
    let (key_a, token_a) = client_key(&owner_a, &["*"]).await?;
    let (foreign_b, _) = client_key(&owner_b, &["server.read"]).await?;

    app.patch(format!("/api/v1/client/account/api-keys/{}", foreign_b.id))
        .token(&token_a)
        .json(json!({ "permissions": ["invalid.permission"], "allowed_servers": [999_999] }))
        .await
        .assert_not_found();

    let (_, restricted) = client_key(&owner_a, &["account.api_keys.*", "server.read"]).await?;
    app.patch(format!("/api/v1/client/account/api-keys/{}", key_a.id))
        .token(&restricted)
        .json(json!({ "permissions": ["invalid.permission"] }))
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn api_key_updates_change_revoke_and_restore_keys(app: Application) -> laravel::Result<()> {
    let owner = app::testing::user().await?;
    let (_, token) = client_key(&owner, &["*"]).await?;
    let (target, target_token) = client_key(&owner, &["account.read"]).await?;
    let (child, _) = issue(
        &owner,
        NewApiKey {
            name: "Child".to_owned(),
            permissions: strings(&["account.read"]),
            parent_id: Some(target.id),
            ..NewApiKey::default()
        },
    )
    .await?;
    let uri = format!("/api/v1/client/account/api-keys/{}", target.id);

    app.patch(&uri)
        .token(&token)
        .json(json!({ "name": "Renamed", "permissions": ["account.read", "server.read"], "allowed_ips": "10.0.0.1, 10.0.0.0/8", "rate_limit": "", "expires_at": "" }))
        .await
        .assert_ok()
        .assert_json_path("attributes.name", "Renamed")
        .assert_json_path("attributes.permissions", json!(["account.read", "server.read"]))
        .assert_json_path("attributes.allowed_ips", json!(["10.0.0.1", "10.0.0.0/8"]))
        .assert_json_path("attributes.rate_limit", Value::Null)
        .assert_json_path("attributes.expires_at", Value::Null);

    app.patch(&uri)
        .token(&token)
        .json(json!({ "revoked": true, "allowed_ips": null }))
        .await
        .assert_ok()
        .assert_json_path("attributes.is_revoked", true)
        .assert_json_path("attributes.is_active", false)
        .assert_json_path("attributes.allowed_ips", Value::Null)
        .assert_json_path("attributes.name", "Renamed");
    assert!(ApiKey::find_or_fail(child.id).await?.revoked_at.is_some());
    app.get("/api/v1/client/account")
        .token(&target_token)
        .await
        .assert_unauthorized();

    app.patch(&uri)
        .token(&token)
        .json(json!({ "revoked": false }))
        .await
        .assert_ok()
        .assert_json_path("attributes.is_revoked", false);
    app.get("/api/v1/client/account").token(&target_token).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn api_key_forms_report_invalid_fields(app: Application) -> laravel::Result<()> {
    let owner = app::testing::user().await?;
    let stranger = app::testing::user().await?;
    let foreign_server = server_for(&stranger).await?;
    let shared_server = server_for(&stranger).await?;
    share(&shared_server, &owner, &["control.console"]).await?;
    let own_server = server_for(&owner).await?;
    let (target, _) = client_key(&owner, &["account.read"]).await?;
    let (_, token) = client_key(&owner, &["*"]).await?;

    let cases = [
        (json!({ "permissions": ["account.read"] }), "name"),
        (
            json!({ "name": "x".repeat(121), "permissions": ["account.read"] }),
            "name",
        ),
        (json!({ "name": "Key" }), "permissions"),
        (json!({ "name": "Key", "permissions": [] }), "permissions"),
        (
            json!({ "name": "Key", "permissions": ["account.read", "admin.users.read"] }),
            "permissions.1",
        ),
        (
            json!({ "name": "Key", "permissions": ["account.read"], "allowed_ips": ["not-an-ip"] }),
            "allowed_ips.0",
        ),
        (
            json!({ "name": "Key", "permissions": ["account.read"], "allowed_ips": [] }),
            "allowed_ips",
        ),
        (
            json!({ "name": "Key", "permissions": ["account.read"], "allowed_servers": [999_999] }),
            "allowed_servers.0",
        ),
        (
            json!({ "name": "Key", "permissions": ["account.read"], "allowed_servers": [foreign_server.id] }),
            "allowed_servers",
        ),
        (
            json!({ "name": "Key", "permissions": ["account.read"], "rate_limit": 0 }),
            "rate_limit",
        ),
        (
            json!({ "name": "Key", "permissions": ["account.read"], "rate_limit": 2001 }),
            "rate_limit",
        ),
        (
            json!({ "name": "Key", "permissions": ["account.read"], "expires_at": "not a date" }),
            "expires_at",
        ),
        (
            json!({ "name": "Key", "permissions": ["account.read"], "expires_at": days_from_now(-1) }),
            "expires_at",
        ),
    ];
    for (body, field) in cases {
        let response = app
            .post("/api/v1/client/account/api-keys")
            .token(&token)
            .json(body.clone())
            .await;
        response
            .assert_unprocessable()
            .assert_json_path("errors.0.code", "ValidationException");
        assert!(
            error_fields(&response.json()).contains(&field.to_owned()),
            "{field}: {}",
            response.json()
        );
        // An update checks the fields it sends the same way.
        let root = field.split('.').next().unwrap();
        if body.get(root).is_some() {
            let response = app
                .patch(format!("/api/v1/client/account/api-keys/{}", target.id))
                .token(&token)
                .json(body)
                .await;
            response.assert_unprocessable();
            assert!(
                error_fields(&response.json()).contains(&field.to_owned()),
                "{field}: {}",
                response.json()
            );
        }
    }

    let response = app
        .post("/api/v1/client/account/api-keys")
        .token(&token)
        .json(json!({ "name": "Key", "permissions": ["account.read"], "allowed_servers": [foreign_server.id] }))
        .await;
    response.assert_json_path(
        "errors.0.detail",
        "You can only scope an API key to servers you have access to.",
    );
    app.patch(format!("/api/v1/client/account/api-keys/{}", target.id))
        .token(&token)
        .json(json!({ "allowed_servers": [foreign_server.id] }))
        .await
        .assert_unprocessable()
        .assert_json_path(
            "errors.0.detail",
            "You can only scope an API key to servers the key owner can access.",
        );
    app.post("/api/v1/client/account/api-keys")
        .token(&token)
        .json(json!({ "name": "Key", "permissions": ["account.read"], "expires_at": days_from_now(-1) }))
        .await
        .assert_json_path("errors.0.detail", "The expires at field must be a date after now.");
    app.post("/api/v1/client/account/api-keys")
        .token(&token)
        .json(json!({ "name": "Key", "permissions": ["account.read"], "allowed_ips": ["nope"] }))
        .await
        .assert_json_path(
            "errors.0.detail",
            "The allowed_ips.0 must be a valid IPv4, IPv6, or CIDR address.",
        );

    // Owned and shared servers are fine, and an update may leave every field out.
    app.post("/api/v1/client/account/api-keys")
        .token(&token)
        .json(json!({ "name": "Scoped", "permissions": ["server.read"], "allowed_servers": [own_server.id, shared_server.id], "expires_at": days_from_now(2) }))
        .await
        .assert_created()
        .assert_json_path("attributes.allowed_servers", json!([own_server.id, shared_server.id]));
    app.patch(format!("/api/v1/client/account/api-keys/{}", target.id))
        .token(&token)
        .json(json!({}))
        .await
        .assert_ok()
        .assert_json_path("attributes.name", "Key");

    Ok(())
}

#[laravel::test]
async fn admins_may_scope_keys_to_any_server_and_the_key_limit_applies(app: Application) -> laravel::Result<()> {
    let admin = app::testing::admin().await?;
    let stranger = app::testing::user().await?;
    let server = server_for(&stranger).await?;
    let (_, token) = client_key(&admin, &["*"]).await?;

    app.post("/api/v1/client/account/api-keys")
        .token(&token)
        .json(json!({ "name": "Any server", "permissions": ["server.read"], "allowed_servers": [server.id] }))
        .await
        .assert_created();

    // Without a limit of its own, a key can't hand out more than its type's default rate.
    app.post("/api/v1/client/account/api-keys")
        .token(&token)
        .json(json!({ "name": "Fast", "permissions": ["server.read"], "rate_limit": 121 }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "PrivilegeEscalationDenied")
        .assert_json_path(
            "message",
            "Cannot exceed the effective rate limit of the authenticating API key.",
        );

    for _ in 0..48 {
        client_key(&admin, &["server.read"]).await?;
    }
    app.post("/api/v1/client/account/api-keys")
        .token(&token)
        .json(json!({ "name": "One too many", "permissions": ["server.read"] }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.code", "ApiKeyLimitReached")
        .assert_json_path("message", "You have reached the maximum limit of 50 Client API keys.");

    Ok(())
}

// ---------------------------------------------------------------- server access

fn auth_for(user: &User, permissions: &[&str], allowed_servers: Option<Vec<i64>>) -> ApiAuth {
    ApiAuth {
        key: EffectiveKey {
            id: 1,
            parent_id: None,
            user_id: user.id,
            kind: ApiKey::TYPE_CLIENT.to_owned(),
            identifier: "x".repeat(16),
            name: "key".to_owned(),
            permissions: strings(permissions),
            allowed_ips: None,
            ancestor_ip_allowlists: Vec::new(),
            allowed_servers,
            rate_limit: None,
            expires_at: None,
            revoked_at: None,
        },
        user: user.clone(),
    }
}

#[laravel::test]
async fn server_access_intersects_key_scope_key_permissions_and_user_access(_app: Application) -> laravel::Result<()> {
    let owner = app::testing::user().await?;
    let subuser = app::testing::user().await?;
    let stranger = app::testing::user().await?;
    let admin = app::testing::admin().await?;
    let server = server_for(&owner).await?;
    share(
        &server,
        &subuser,
        &["control.console", "file.read", "file.update", "file.sftp"],
    )
    .await?;

    // The owner with a full key.
    let auth = auth_for(&owner, &["*"], None);
    server_access::authorize_server_access(&auth, &server, "backup.create").await?;
    server_access::authorize_server_owner_or_admin(&auth, &server, "control.reinstall", None)?;
    assert_eq!(
        server_access::effective_server_permissions(&auth, &server).await?,
        strings(&["*"])
    );

    // A key scoped elsewhere, or without the permission, is refused before the user is checked.
    let scoped = auth_for(&owner, &["*"], Some(vec![server.id + 1]));
    assert!(
        server_access::authorize_server_access(&scoped, &server, "server.read")
            .await
            .is_err()
    );
    assert!(
        server_access::effective_server_permissions(&scoped, &server)
            .await?
            .is_empty()
    );
    assert!(!server_access::has_effective_server_permission(&scoped, &server, "server.read").await?);
    let narrow = auth_for(&owner, &["server.read", "file.read"], None);
    assert!(
        server_access::authorize_server_access(&narrow, &server, "backup.create")
            .await
            .is_err()
    );
    assert!(server_access::authorize_server_owner_or_admin(&narrow, &server, "control.reinstall", None).is_err());
    assert_eq!(
        server_access::effective_server_permissions(&narrow, &server).await?,
        strings(&["file.read"])
    );

    // A subuser needs the permission itself; `server.read` only needs access.
    let sub = auth_for(&subuser, &["*"], None);
    server_access::authorize_server_access(&sub, &server, "server.read").await?;
    server_access::authorize_server_access(&sub, &server, "control.console").await?;
    server_access::authorize_server_access(&sub, &server, "file.read").await?;
    assert!(
        server_access::authorize_server_access(&sub, &server, "backup.create")
            .await
            .is_err()
    );
    assert!(server_access::authorize_server_owner_or_admin(&sub, &server, "control.reinstall", Some("Nope")).is_err());
    assert!(server_access::has_effective_server_permission(&sub, &server, "file.update").await?);
    assert!(!server_access::has_effective_server_permission(&sub, &server, "backup.read").await?);
    let sub_permissions = server_access::effective_server_permissions(&sub, &server).await?;
    assert!(sub_permissions.contains(&"control.console".to_owned()));
    assert!(sub_permissions.contains(&"file.sftp".to_owned()));
    assert!(!sub_permissions.contains(&"control.reinstall".to_owned()));
    let sub_narrow = auth_for(&subuser, &["file.read"], None);
    assert_eq!(
        server_access::effective_server_permissions(&sub_narrow, &server).await?,
        strings(&["file.read"])
    );

    // Strangers have no access; admins have all of it.
    let outsider = auth_for(&stranger, &["*"], None);
    assert!(
        server_access::authorize_server_access(&outsider, &server, "server.read")
            .await
            .is_err()
    );
    assert!(
        server_access::effective_server_permissions(&outsider, &server)
            .await?
            .is_empty()
    );
    assert!(!server_access::has_effective_server_permission(&outsider, &server, "server.read").await?);
    let admin_auth = auth_for(&admin, &["*"], None);
    server_access::authorize_server_access(&admin_auth, &server, "backup.create").await?;
    server_access::authorize_server_owner_or_admin(&admin_auth, &server, "control.reinstall", None)?;
    assert!(server_access::has_effective_server_permission(&admin_auth, &server, "backup.create").await?);

    // An owner's narrowed key keeps `control.reinstall` among its granular permissions.
    let reinstall = auth_for(&owner, &["control.*"], None);
    let permissions = server_access::effective_server_permissions(&reinstall, &server).await?;
    assert!(permissions.contains(&"control.reinstall".to_owned()));
    assert!(permissions.contains(&"control.console".to_owned()));

    Ok(())
}
