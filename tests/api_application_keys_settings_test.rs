//! The Application API's application keys, panel settings and audit log, ported from
//! `ApplicationApiTest.php` (key management and delegation, client key isolation, settings and
//! activity).

mod api_support;
mod client_support;

use api_support::*;
use app::models::{ApiKey, User, UserActivity};
use app::services::api_keys::{self, NewApiKey};
use app::services::app_settings;
use app::testing::{admin, user};
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

async fn activity(user: &User, route_name: &str, action: &str, path: &str) -> laravel::Result<UserActivity> {
    let (user_id, route_name, action, path) = (user.id, route_name.to_owned(), action.to_owned(), path.to_owned());
    UserActivity::factory()
        .state(move |activity, _| {
            activity
                .user_id(user_id)
                .route_name(Some(route_name.clone()))
                .action(action.clone())
                .path(path.clone())
                .method("POST")
                .context(Some(json!({ "admin_audit": true, "target_user_id": 5 })))
        })
        .create()
        .await
}

// ---------------------------------------------------------------- api keys

#[laravel::test]
async fn application_keys_are_listed_with_their_owners_and_filters(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let other_admin = User::factory().admin().create().await?;
    let regular = user().await?;
    let (own, token) = application_key(&admin, &["admin.api_keys.read"]).await?;
    let (other, _) = application_key(&other_admin, &["admin.servers.read"]).await?;
    let client = issue(&regular, &["*"], None).await?;
    let (mut revoked, _) = application_key(&other_admin, &["admin.users.read"]).await?;
    update!(revoked {
        revoked_at: laravel::now().timestamp()
    })
    .await?;
    let (mut expired, _) = application_key(&other_admin, &["admin.users.read"]).await?;
    update!(expired {
        expires_at: laravel::now().timestamp() - 1.hour()
    })
    .await?;

    let response = app.get(app_api("/api-keys?type=client")).token(&token).await;
    response
        .assert_ok()
        .assert_json_count_at("data", 4)
        .assert_json_path("data.0.object", "api_key")
        .assert_json_path("data.0.attributes.id", expired.id)
        .assert_json_path("data.0.attributes.is_expired", true)
        .assert_json_path("data.3.attributes.id", own.id)
        .assert_json_path("data.3.attributes.type", "application")
        .assert_json_path("data.3.attributes.permissions", json!(["admin.api_keys.read"]))
        .assert_json_path("data.3.attributes.allowed_servers", serde_json::Value::Null)
        .assert_json_path("data.3.attributes.user.id", admin.id)
        .assert_json_path("data.3.attributes.user.email", admin.email.as_str())
        .assert_json_path("data.3.attributes.user.is_admin", true)
        .assert_json_missing_path("data.3.attributes.token_hash");
    // The Client key never shows up.
    assert!(!response.json().to_string().contains(&client[..12]));

    app.get(app_api(&format!("/api-keys?user_id={}", other_admin.id)))
        .token(&token)
        .await
        .assert_json_count_at("data", 3);
    app.get(app_api("/api-keys?active_only=1"))
        .token(&token)
        .await
        .assert_json_count_at("data", 2)
        .assert_json_path("data.0.attributes.id", other.id)
        .assert_json_path("data.1.attributes.id", own.id);
    app.get(app_api(&format!("/api-keys?search={}", other_admin.email)))
        .token(&token)
        .await
        .assert_json_count_at("data", 3);
    app.get(app_api(&format!("/api-keys?search={}", own.identifier)))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", own.id);

    app.get(app_api(&format!("/api-keys/{}", other.id)))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.id", other.id)
        .assert_json_path("attributes.user.id", other_admin.id);
    app.get(app_api("/api-keys/999999"))
        .token(&token)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn application_keys_are_created_revoked_and_bulk_deleted(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (root, token) = application_key(&admin, &["*"]).await?;

    let response = app
        .post(app_api("/api-keys"))
        .token(&token)
        .json(json!({ "name": "Sub Admin Key", "permissions": ["admin.servers.read"], "allowed_ips": "10.0.0.1, 10.0.0.2" }))
        .await;
    response
        .assert_created()
        .assert_json_path("object", "api_key")
        .assert_json_path("attributes.name", "Sub Admin Key")
        .assert_json_path("attributes.type", "application")
        .assert_json_path("attributes.permissions", json!(["admin.servers.read"]))
        .assert_json_path("attributes.allowed_ips", json!(["10.0.0.1", "10.0.0.2"]))
        .assert_json_path("attributes.user.id", admin.id);
    let body = response.json();
    let id = body["attributes"]["id"].as_i64().unwrap();
    assert!(body["meta"]["secret_token"].as_str().unwrap().starts_with("skp_a_"));
    let created = ApiKey::find_or_fail(id).await?;
    assert_eq!(created.parent_id, Some(root.id));
    assert_eq!(created.user_id, admin.id);

    app.patch(app_api(&format!("/api-keys/{id}")))
        .token(&token)
        .json(json!({ "revoked": true, "name": "Renamed" }))
        .await
        .assert_ok()
        .assert_json_path("attributes.is_revoked", true)
        .assert_json_path("attributes.name", "Renamed");
    app.patch(app_api(&format!("/api-keys/{id}")))
        .token(&token)
        .json(json!({ "revoked": false }))
        .await
        .assert_ok()
        .assert_json_path("attributes.is_revoked", false);

    app.delete(app_api("/api-keys/bulk"))
        .token(&token)
        .json(json!({ "ids": [id] }))
        .await
        .assert_ok()
        .assert_json_path("object", "bulk_api_key_deletion")
        .assert_json_path("attributes.deleted_count", 1);
    assert!(ApiKey::find(id).await?.is_none());

    let (child, _) = application_key(&admin, &["admin.users.read"]).await?;
    app.delete(app_api(&format!("/api-keys/{}", child.id)))
        .token(&token)
        .await
        .assert_no_content();
    assert!(ApiKey::find(child.id).await?.is_none());
    app.delete(app_api("/api-keys/999999"))
        .token(&token)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn application_key_requests_are_validated(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["*"]).await?;
    let (target, _) = application_key(&admin, &["admin.users.read"]).await?;

    let response = app
        .post(app_api("/api-keys"))
        .token(&token)
        .json(json!({ "name": "", "permissions": [] }))
        .await;
    response.assert_unprocessable();
    assert_eq!(error_fields(&response.json()), ["name", "permissions"]);
    // Client permissions aren't application permissions.
    app.post(app_api("/api-keys"))
        .token(&token)
        .json(json!({ "name": "Wrong", "permissions": ["server.read"] }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "permissions.0");
    app.post(app_api("/api-keys"))
        .token(&token)
        .json(json!({ "name": "Past", "permissions": ["admin.users.read"], "expires_at": "2000-01-01" }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "expires_at");
    app.patch(app_api(&format!("/api-keys/{}", target.id)))
        .token(&token)
        .json(json!({ "allowed_ips": ["not-an-ip"] }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "allowed_ips.0");
    app.delete(app_api("/api-keys/bulk"))
        .token(&token)
        .json(json!({ "ids": [999999] }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "ids.0");
    assert_eq!(ApiKey::query().count().await?, 2);

    Ok(())
}

#[laravel::test]
async fn application_api_never_manages_client_keys(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let regular = user().await?;
    let (client, _) = api_keys::create(
        &regular,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "User Client Key".to_owned(),
            permissions: vec!["*".to_owned()],
            ..NewApiKey::default()
        },
    )
    .await?
    .expect("the key is valid");
    let (_, token) = application_key(&admin, &["*"]).await?;
    let detail = "This endpoint only permits managing application API keys.";

    app.get(app_api(&format!("/api-keys/{}", client.id)))
        .token(&token)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", detail);
    app.patch(app_api(&format!("/api-keys/{}", client.id)))
        .token(&token)
        .json(json!({ "revoked": true }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", detail);
    // The type check comes before validation.
    app.patch(app_api(&format!("/api-keys/{}", client.id)))
        .token(&token)
        .json(json!({ "name": "" }))
        .await
        .assert_forbidden();
    app.delete(app_api(&format!("/api-keys/{}", client.id)))
        .token(&token)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", detail);
    app.delete(app_api("/api-keys/bulk"))
        .token(&token)
        .json(json!({ "ids": [client.id] }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", detail);
    let fresh = ApiKey::find_or_fail(client.id).await?;
    assert!(fresh.revoked_at.is_none());

    Ok(())
}

#[laravel::test]
async fn a_narrow_key_can_not_touch_or_create_broader_keys(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (root, _) = application_key(&admin, &["*"]).await?;
    let (_, operator) = application_key(&admin, &["admin.api_keys.*"]).await?;
    let broader = "Cannot modify or revoke an API key with broader permissions than the authenticating key.";

    app.patch(app_api(&format!("/api-keys/{}", root.id)))
        .token(&operator)
        .json(json!({ "name": "Hijacked Root Key" }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", broader);
    app.delete(app_api(&format!("/api-keys/{}", root.id)))
        .token(&operator)
        .await
        .assert_forbidden();
    app.delete(app_api("/api-keys/bulk"))
        .token(&operator)
        .json(json!({ "ids": [root.id] }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", broader);
    assert_eq!(ApiKey::find_or_fail(root.id).await?.name, root.name);

    app.post(app_api("/api-keys"))
        .token(&operator)
        .json(json!({ "name": "Escalated", "permissions": ["admin.users.delete"] }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "PrivilegeEscalationDenied")
        .assert_json_path(
            "errors.0.detail",
            "Cannot grant permissions beyond the authenticating API key.",
        );
    let (narrow, _) = application_key(&admin, &["admin.api_keys.read"]).await?;
    app.patch(app_api(&format!("/api-keys/{}", narrow.id)))
        .token(&operator)
        .json(json!({ "permissions": ["admin.users.read"] }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "PrivilegeEscalationDenied");
    app.patch(app_api(&format!("/api-keys/{}", narrow.id)))
        .token(&operator)
        .json(json!({ "permissions": ["admin.api_keys.update"] }))
        .await
        .assert_ok()
        .assert_json_path("attributes.permissions", json!(["admin.api_keys.update"]));

    let (_, reader) = application_key(&admin, &["admin.api_keys.read"]).await?;
    for (method, path, permission) in [
        ("post", "/api-keys".to_owned(), "admin.api_keys.create"),
        ("patch", format!("/api-keys/{}", narrow.id), "admin.api_keys.update"),
        ("delete", format!("/api-keys/{}", narrow.id), "admin.api_keys.delete"),
        ("delete", "/api-keys/bulk".to_owned(), "admin.api_keys.delete"),
    ] {
        let request = match method {
            "post" => app.post(app_api(&path)),
            "patch" => app.patch(app_api(&path)),
            _ => app.delete(app_api(&path)),
        };
        request
            .token(&reader)
            .json(json!({}))
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", key_lacks(permission));
    }
    let (_, users_only) = application_key(&admin, &["admin.users.read"]).await?;
    app.get(app_api("/api-keys"))
        .token(&users_only)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.api_keys.read"));

    Ok(())
}

// ---------------------------------------------------------------- settings

#[laravel::test]
async fn settings_are_shown_and_updated(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.settings.*"]).await?;

    app.get(app_api("/settings"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "settings")
        .assert_json_path("attributes.announcement", "")
        .assert_json_path("attributes.announcement_enabled", false)
        .assert_json_path("attributes.theme", "magma")
        .assert_json_missing_path("attributes.sftp_ip_mode");
    let themes = app.get(app_api("/settings")).token(&token).await.json()["attributes"]["available_themes"].clone();
    assert!(themes.as_array().unwrap().contains(&json!("magma")));

    app.patch(app_api("/settings"))
        .token(&token)
        .json(json!({
            "app_name": "Skyport Enterprise",
            "announcement": "Maintenance Sunday",
            "announcement_enabled": true,
            "announcement_type": "warning",
            "announcement_dismissable": true,
            "announcement_icon": "bell",
            "allocations_enabled": true,
            "allocations_limit": 10,
            "sftp_ip_mode": "allocation_ip",
        }))
        .await
        .assert_ok()
        .assert_json_path("object", "settings")
        .assert_json_path("attributes.app_name", "Skyport Enterprise")
        .assert_json_path("attributes.announcement", "Maintenance Sunday")
        .assert_json_path("attributes.announcement_enabled", true)
        .assert_json_path("attributes.announcement_type", "warning")
        .assert_json_path("attributes.announcement_dismissable", true)
        .assert_json_path("attributes.announcement_icon", "bell")
        .assert_json_path("attributes.allocations_enabled", true)
        .assert_json_path("attributes.allocations_limit", 10)
        .assert_json_path("attributes.theme", "magma");
    // As in PHP's API, the SFTP IP mode is validated but not saved.
    assert_eq!(app_settings::AppSettings::load().await?.sftp_ip_mode(), "node_host");

    // Booleans left out are off; the type and icon fall back.
    app.patch(app_api("/settings"))
        .token(&token)
        .json(json!({ "app_name": "Skyport" }))
        .await
        .assert_ok()
        .assert_json_path("attributes.announcement_enabled", false)
        .assert_json_path("attributes.announcement_type", "information")
        .assert_json_path("attributes.announcement_icon", "bell")
        .assert_json_path("attributes.allocations_limit", 0);

    Ok(())
}

#[laravel::test]
async fn settings_updates_are_validated(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.settings.*"]).await?;

    let response = app
        .patch(app_api("/settings"))
        .token(&token)
        .json(json!({
            "app_name": "",
            "announcement_type": "loud",
            "announcement_icon": "rocket",
            "allocations_limit": 101,
            "sftp_ip_mode": "elsewhere",
            "theme": "../../etc",
        }))
        .await;
    response
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "Please enter an application name.");
    assert_eq!(
        error_fields(&response.json()),
        [
            "app_name",
            "announcement_type",
            "announcement_icon",
            "allocations_limit",
            "sftp_ip_mode"
        ]
    );
    // The theme must be one the themes directory offers.
    app.patch(app_api("/settings"))
        .token(&token)
        .json(json!({ "app_name": "Skyport", "theme": "../../etc" }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "theme")
        .assert_json_path("errors.0.detail", "The selected theme is invalid.");
    assert_eq!(
        app_settings::AppSettings::load().await?.app_name(),
        laravel::config().app.name
    );

    let (_, reader) = application_key(&admin, &["admin.settings.read"]).await?;
    app.patch(app_api("/settings"))
        .token(&reader)
        .json(json!({ "app_name": "Nope" }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.settings.update"));
    let (_, nothing) = application_key(&admin, &["admin.users.read"]).await?;
    app.get(app_api("/settings"))
        .token(&nothing)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.settings.read"));

    Ok(())
}

// ---------------------------------------------------------------- activity

#[laravel::test]
async fn the_audit_log_lists_everyones_activity_unredacted(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.activity.read"]).await?;
    let mut alice = user().await?;
    update!(alice {
        name: "Alice",
        email: "alice@example.com"
    })
    .await?;
    let login = activity(&alice, "login.store", "Signed in", "/login").await?;
    let page = activity(&alice, "client.servers.files.store", "Created file", "/server/1/files").await?;
    let api_server = activity(
        &admin,
        "api.v1.client.servers.power",
        "Sent power signal",
        "/api/v1/client/servers/1/power",
    )
    .await?;
    let admin_page = activity(&admin, "admin.users.update", "Updated user", "/admin/users/2").await?;
    let application = activity(
        &admin,
        "api.v1.application.users.update",
        "Updated user via API",
        "/api/v1/application/users/2",
    )
    .await?;
    let subuser = activity(
        &admin,
        "api.v1.client.servers.users.store",
        "Added subuser",
        "/api/v1/client/servers/1/users",
    )
    .await?;
    let account = activity(&alice, "profile.update", "Updated profile", "/settings/profile").await?;

    app.get(app_api("/activity"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 7)
        .assert_json_path("data.0.object", "activity")
        .assert_json_path("data.0.attributes.id", account.id)
        .assert_json_path("data.0.attributes.route_name", "profile.update")
        .assert_json_path("data.0.attributes.context.admin_audit", true)
        .assert_json_path("data.0.attributes.context.target_user_id", 5)
        .assert_json_path("data.0.attributes.user.id", alice.id)
        .assert_json_path("data.0.attributes.user.name", "Alice")
        .assert_json_path("data.0.attributes.user.email", "alice@example.com")
        .assert_json_path("data.6.attributes.id", login.id);

    let ids = |body: serde_json::Value| -> Vec<i64> {
        body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["attributes"]["id"].as_i64().unwrap())
            .collect()
    };
    let cases = [
        ("type=auth", vec![login.id]),
        ("type=account", vec![account.id]),
        ("type=admin", vec![application.id, admin_page.id]),
        ("type=api", vec![subuser.id, application.id, api_server.id]),
        ("type=subusers", vec![subuser.id]),
        ("type=server", vec![subuser.id, api_server.id, page.id]),
        (
            "type=all",
            vec![
                account.id,
                subuser.id,
                application.id,
                admin_page.id,
                api_server.id,
                page.id,
                login.id,
            ],
        ),
        (&*format!("user_id={}", alice.id), vec![account.id, page.id, login.id]),
        ("search=alice%40example", vec![account.id, page.id, login.id]),
        ("search=power", vec![api_server.id]),
        // The type narrows the other filters instead of escaping them (PHP's `orWhere`).
        (&*format!("type=admin&user_id={}", alice.id), vec![]),
    ];
    for (query, expected) in cases {
        let response = app.get(app_api(&format!("/activity?{query}"))).token(&token).await;
        response.assert_ok();
        assert_eq!(ids(response.json()), expected, "?{query}");
    }

    let (_, nothing) = application_key(&admin, &["admin.users.read"]).await?;
    app.get(app_api("/activity"))
        .token(&nothing)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.activity.read"));

    Ok(())
}

#[laravel::test]
async fn application_writes_are_recorded_in_the_audit_log(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["*"]).await?;

    app.post(app_api("/locations"))
        .token(&token)
        .json(json!({ "name": "Frankfurt", "country": "DE" }))
        .await
        .assert_created();
    let recorded = UserActivity::query()
        .filter(UserActivity::user_id.eq(admin.id))
        .first()
        .await?
        .expect("the write was recorded");
    assert_eq!(
        recorded.route_name.as_deref(),
        Some("api.v1.application.locations.store")
    );
    assert_eq!(recorded.path, "/api/v1/application/locations");

    Ok(())
}
