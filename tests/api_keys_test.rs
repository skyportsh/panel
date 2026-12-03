//! Ports of `tests/Feature/Admin/AdminApiKeysTest.php` and
//! `tests/Feature/Settings/ApiKeysSettingsTest.php`: issuing, scoping, revoking and deleting API
//! keys from the admin area and the account settings.

use app::models::{ApiKey, Server, ServerUser, User};
use app::services::api_keys::{self, ApiKeyChanges, NewApiKey};
use app::testing::{admin, user};
use laravel::cache;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

fn confirmed() -> Value {
    json!({ "auth": { "password_confirmed_at": laravel::now().timestamp().as_second() } })
}

async fn client_key(owner: &User, name: &str) -> laravel::Result<ApiKey> {
    let owner_id = owner.id;
    let name = name.to_owned();
    ApiKey::factory()
        .state(move |key, _| key.user_id(owner_id).name(name.clone()))
        .create()
        .await
}

async fn server_of(owner: &User) -> laravel::Result<Server> {
    let owner_id = owner.id;
    Server::factory()
        .state(move |server, _| server.user_id(owner_id))
        .create()
        .await
}

// ---------------------------------------------------------------- admin

#[laravel::test]
async fn non_admins_can_not_manage_application_keys(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.get("/admin/api-keys").acting_as(&user).await.assert_forbidden();
    app.post("/admin/api-keys")
        .acting_as(&user)
        .json(json!({}))
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn admins_list_create_revoke_and_delete_application_keys(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let owner = user().await?;
    api_keys::create(
        &owner,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Existing Client Key".into(),
            permissions: vec!["server.read".into()],
            ..NewApiKey::default()
        },
    )
    .await?
    .expect("the key is valid");

    app.get("/admin/api-keys")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/api-keys")
        .has_count("apiKeys.data", 1)
        .equals("apiKeys.data.0.name", "Existing Client Key")
        .equals("apiKeys.data.0.user.email", owner.email.as_str())
        .equals("rateLimitDefaults.default", 300)
        .has("permissionGroups")
        .has("clientPermissionGroups");

    let response = app
        .post("/admin/api-keys")
        .acting_as(&admin)
        .from("/admin/api-keys")
        .json(json!({
            "name": "Billing Provisioner",
            "permissions": ["admin.users.*", "admin.servers.create"],
            "allowed_ips": ["10.0.0.0/8"],
            "rate_limit": 500,
        }))
        .await;
    response.assert_redirect_to("/admin/api-keys");
    let token = response
        .session("new_admin_api_key_token")
        .and_then(Value::as_str)
        .expect("the token should be flashed")
        .to_owned();
    assert!(token.starts_with("skp_a_"));
    assert_eq!(token.len(), 6 + 16 + 1 + 48);

    let key = ApiKey::query()
        .filter(ApiKey::r#type.eq(ApiKey::TYPE_APPLICATION))
        .first()
        .await?
        .expect("the application key should exist");
    assert_eq!(key.user_id, admin.id);
    assert_eq!(key.permissions, json!(["admin.users.*", "admin.servers.create"]));
    assert_eq!(key.allowed_ips, Some(json!(["10.0.0.0/8"])));
    assert_eq!(key.allowed_servers, None);
    assert_eq!(key.rate_limit, Some(500));
    assert_eq!(
        key.token_hash,
        app::support::hashing::sha256_hex(&token.as_bytes()[23..])
    );

    app.get("/admin/api-keys?type=application&search=Billing")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("apiKeys.data", 1)
        .equals(
            "apiKeys.data.0.masked_token",
            format!("skp_a_{}_••••••••", key.identifier).as_str(),
        );

    app.patch(format!("/admin/api-keys/{}", key.id))
        .acting_as(&admin)
        .json(json!({ "revoked": true }))
        .await
        .assert_redirect()
        .assert_session_has("success", "API key updated.");
    assert!(ApiKey::find_or_fail(key.id).await?.revoked_at.is_some());

    app.delete(format!("/admin/api-keys/{}", key.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", "API key deleted.");
    assert!(ApiKey::find(key.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn application_keys_only_take_application_permissions(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.post("/admin/api-keys")
        .acting_as(&admin)
        .json(json!({
            "name": "Mixed",
            "permissions": ["admin.users.read", "control.console"],
            "allowed_ips": ["not-an-ip"],
            "rate_limit": 5000,
            "expires_at": "2001-01-01T00:00",
        }))
        .await
        .assert_invalid(&["permissions.1", "allowed_ips.0", "rate_limit", "expires_at"]);
    app.post("/admin/api-keys")
        .acting_as(&admin)
        .json(json!({ "permissions": [] }))
        .await
        .assert_invalid(&["name", "permissions"]);
    assert_eq!(ApiKey::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn admins_can_bulk_delete_keys_with_their_descendants(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let owner = user().await?;
    let parent = client_key(&owner, "Parent").await?;
    let parent_id = parent.id;
    let owner_id = owner.id;
    let child = ApiKey::factory()
        .state(move |key, _| key.user_id(owner_id).parent_id(Some(parent_id)))
        .create()
        .await?;
    let other = client_key(&owner, "Other").await?;
    let kept = client_key(&owner, "Kept").await?;

    app.delete("/admin/api-keys/bulk-destroy")
        .acting_as(&admin)
        .json(json!({ "ids": [parent.id, other.id] }))
        .await
        .assert_redirect()
        .assert_session_has("success", "2 API keys deleted.");

    assert!(ApiKey::find(child.id).await?.is_none());
    assert!(ApiKey::find(kept.id).await?.is_some());

    app.delete("/admin/api-keys/bulk-destroy")
        .acting_as(&admin)
        .json(json!({ "ids": [999_999] }))
        .await
        .assert_invalid(&["ids.0"]);

    Ok(())
}

#[laravel::test]
async fn revoking_a_key_revokes_its_descendants_and_flushes_their_caches(_app: Application) -> laravel::Result<()> {
    let owner = user().await?;
    let parent = client_key(&owner, "Parent").await?;
    let parent_id = parent.id;
    let owner_id = owner.id;
    let child = ApiKey::factory()
        .state(move |key, _| key.user_id(owner_id).parent_id(Some(parent_id)))
        .create()
        .await?;
    let cached = api_keys::verified_cache_key(&child.r#type, &child.identifier, &child.token_hash);
    cache::put(&cached, &true, laravel::time::SignedDuration::from_mins(5)).await?;

    let revoked = api_keys::update(
        &parent,
        ApiKeyChanges {
            revoked: Some(true),
            ..ApiKeyChanges::default()
        },
    )
    .await?
    .expect("the changes are valid");

    assert!(revoked.revoked_at.is_some());
    assert_eq!(ApiKey::find_or_fail(child.id).await?.revoked_at, revoked.revoked_at);
    assert!(!cache::has(&cached).await?);

    let restored = api_keys::update(
        &revoked,
        ApiKeyChanges {
            revoked: Some(false),
            name: Some("  Renamed  ".into()),
            allowed_ips: Some(Some(vec![])),
            ..ApiKeyChanges::default()
        },
    )
    .await?
    .expect("the changes are valid");
    assert!(restored.revoked_at.is_none());
    assert_eq!(restored.name, "Renamed");
    // An emptied allowlist allows no IP rather than every IP.
    assert_eq!(restored.allowed_ips, Some(json!([])));

    Ok(())
}

#[laravel::test]
async fn application_keys_are_for_admins_only(_app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let changes = NewApiKey {
        name: "Key".into(),
        permissions: vec!["*".into()],
        ..NewApiKey::default()
    };

    assert!(
        api_keys::create(&user, ApiKey::TYPE_APPLICATION, changes.clone())
            .await?
            .is_err()
    );
    assert!(api_keys::create(&user, "other", changes.clone()).await?.is_err());
    assert!(
        api_keys::create(
            &user,
            ApiKey::TYPE_CLIENT,
            NewApiKey {
                permissions: vec!["admin.users.read".into()],
                ..changes
            }
        )
        .await?
        .is_err()
    );

    Ok(())
}

// ---------------------------------------------------------------- account

#[laravel::test]
async fn users_manage_their_own_client_keys(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let owned = server_of(&user).await?;
    let foreign = server_of(&User::factory().create().await?).await?;

    app.get("/settings/api-keys")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("settings/api-keys")
        .has("permissionGroups")
        .has_count("accessibleServers", 1)
        .equals("accessibleServers.0.id", owned.id)
        .equals("rateLimitDefaults.default", 120);

    app.post("/settings/api-keys")
        .acting_as(&user)
        .with_session(confirmed())
        .from("/settings/api-keys")
        .json(json!({
            "name": "Forbidden Scope",
            "permissions": ["server.read"],
            "allowed_servers": [foreign.id],
        }))
        .await
        .assert_invalid(&["allowed_servers"]);

    let response = app
        .post("/settings/api-keys")
        .acting_as(&user)
        .with_session(confirmed())
        .from("/settings/api-keys")
        .json(json!({
            "name": "Deploy Bot",
            "permissions": ["server.read", "backup.create", "server.read"],
            "allowed_ips": "203.0.113.0/24",
            "allowed_servers": [owned.id],
            "rate_limit": "90",
            "expires_at": "",
        }))
        .await;
    response.assert_redirect_to("/settings/api-keys");
    let token = response
        .session("new_api_key_token")
        .and_then(Value::as_str)
        .expect("the token should be flashed")
        .to_owned();
    assert!(token.starts_with("skp_c_"));
    response.assert_session_has("new_api_key_name", "Deploy Bot");

    let key = ApiKey::query()
        .filter(ApiKey::user_id.eq(user.id))
        .first()
        .await?
        .expect("the key should exist");
    assert_eq!(key.r#type, ApiKey::TYPE_CLIENT);
    assert_eq!(key.permissions, json!(["server.read", "backup.create"]));
    assert_eq!(key.allowed_ips, Some(json!(["203.0.113.0/24"])));
    assert_eq!(key.allowed_servers, Some(json!([owned.id])));
    assert_eq!(key.rate_limit, Some(90));
    assert_eq!(key.expires_at, None);

    app.get("/settings/api-keys")
        .acting_as(&user)
        .with_session(json!({ "new_api_key_token": token, "new_api_key_name": "Deploy Bot" }))
        .await
        .assert_inertia()
        .has_count("apiKeys", 1)
        .equals("apiKeys.0.is_active", true)
        .equals("newToken", token.as_str());

    app.patch(format!("/settings/api-keys/{}", key.id))
        .acting_as(&user)
        .with_session(confirmed())
        .from("/settings/api-keys")
        .json(json!({ "name": "Deploy Bot Renamed", "revoked": true, "expires_at": "2099-01-01T00:00" }))
        .await
        .assert_redirect_to("/settings/api-keys");
    let key = ApiKey::find_or_fail(key.id).await?;
    assert_eq!(key.name, "Deploy Bot Renamed");
    assert!(key.revoked_at.is_some());
    assert!(key.expires_at.is_some());

    let other = app::testing::user().await?;
    app.delete(format!("/settings/api-keys/{}", key.id))
        .acting_as(&other)
        .await
        .assert_not_found();
    app.patch(format!("/settings/api-keys/{}", key.id))
        .acting_as(&other)
        .with_session(confirmed())
        .json(json!({ "name": "" }))
        .await
        .assert_not_found();

    app.delete(format!("/settings/api-keys/{}", key.id))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_session_has("success", "API key deleted.");
    assert!(ApiKey::find(key.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn client_key_forms_enforce_their_limits(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let owned = server_of(&user).await?;
    let attempt = |body: Value| {
        app.post("/settings/api-keys")
            .acting_as(&user)
            .with_session(confirmed())
            .from("/settings/api-keys")
            .json(body)
    };

    let too_many_ips: Vec<String> = (1..=51).map(|host| format!("10.0.0.{host}")).collect();
    attempt(json!({
        "name": "x".repeat(121),
        "permissions": ["server.read"],
        "allowed_ips": too_many_ips,
        "allowed_servers": [],
        "rate_limit": 0,
    }))
    .await
    .assert_invalid(&["name", "allowed_ips", "allowed_servers", "rate_limit"])
    .assert_json_path(
        "errors.name.0",
        "The name field must not be greater than 120 characters.",
    )
    .assert_json_path(
        "errors.allowed_ips.0",
        "The allowed ips field must not have more than 50 items.",
    )
    .assert_json_path(
        "errors.allowed_servers.0",
        "The allowed servers field must have at least 1 items.",
    )
    .assert_json_path("errors.rate_limit.0", "The rate limit field must be at least 1.");

    let too_many_servers: Vec<i64> = std::iter::repeat_n(owned.id, 251).collect();
    attempt(json!({ "name": "Wide", "permissions": ["server.read"], "allowed_servers": too_many_servers }))
        .await
        .assert_invalid(&["allowed_servers"])
        .assert_json_path(
            "errors.allowed_servers.0",
            "The allowed servers field must not have more than 250 items.",
        );

    attempt(json!({ "name": "Ghost", "permissions": ["server.read"], "allowed_servers": [owned.id, 999_999] }))
        .await
        .assert_invalid(&["allowed_servers.1"]);

    // Exactly at the limits is fine.
    let fifty_ips: Vec<String> = (1..=50).map(|host| format!("10.0.0.{host}")).collect();
    attempt(json!({
        "name": "x".repeat(120),
        "permissions": ["server.read"],
        "allowed_ips": fifty_ips,
        "allowed_servers": [owned.id],
        "rate_limit": 1,
    }))
    .await
    .assert_redirect_to("/settings/api-keys")
    .assert_session_has("new_api_key_name", "x".repeat(120));
    assert_eq!(ApiKey::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn subusers_can_scope_keys_to_shared_servers(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let shared = server_of(&User::factory().create().await?).await?;
    let server_id = shared.id;
    let user_id = user.id;
    ServerUser::factory()
        .state(move |member, _| member.server_id(server_id).user_id(Some(user_id)))
        .create()
        .await?;

    app.post("/settings/api-keys")
        .acting_as(&user)
        .with_session(confirmed())
        .from("/settings/api-keys")
        .json(json!({ "name": "Shared", "permissions": ["server.read"], "allowed_servers": [shared.id] }))
        .await
        .assert_redirect_back_without_errors();
    app.get("/settings/api-keys")
        .acting_as(&user)
        .await
        .assert_inertia()
        .has_count("accessibleServers", 1);

    Ok(())
}

#[laravel::test]
async fn admins_see_every_server_and_may_scope_to_any(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let server = server_of(&user().await?).await?;

    app.get("/settings/api-keys")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("accessibleServers", 1);
    app.post("/settings/api-keys")
        .acting_as(&admin)
        .with_session(confirmed())
        .from("/settings/api-keys")
        .json(json!({ "name": "Ops", "permissions": ["*"], "allowed_servers": [server.id] }))
        .await
        .assert_redirect_back_without_errors();

    Ok(())
}

#[laravel::test]
async fn client_keys_need_a_recent_password_confirmation(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let key = client_key(&user, "Original").await?;

    app.post("/settings/api-keys")
        .acting_as(&user)
        .from("/settings/api-keys")
        .form([("name", "Hijacker Key")])
        .await
        .assert_redirect_to("/user/confirm-password");
    app.patch(format!("/settings/api-keys/{}", key.id))
        .acting_as(&user)
        .json(json!({ "name": "Renamed" }))
        .await
        .assert_status(423);

    assert_eq!(ApiKey::query().count().await?, 1);
    assert_eq!(ApiKey::find_or_fail(key.id).await?.name, "Original");

    Ok(())
}

#[laravel::test]
async fn client_keys_can_not_change_while_impersonating(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let user = user().await?;
    let key = client_key(&user, "Original").await?;
    let mut session = confirmed();
    session["impersonator_id"] = json!(admin.id);

    app.post("/settings/api-keys")
        .acting_as(&user)
        .with_session(session.clone())
        .from("/settings/api-keys")
        .json(json!({ "name": "Admin Minted", "permissions": ["account.read"] }))
        .await
        .assert_redirect_to("/settings/api-keys")
        .assert_session_has(
            "errors.default.api_key.0",
            "API keys cannot be created or changed while impersonating another user.",
        );
    app.patch(format!("/settings/api-keys/{}", key.id))
        .acting_as(&user)
        .with_session(session)
        .from("/settings/api-keys")
        .json(json!({ "name": "Renamed", "revoked": false }))
        .await
        .assert_redirect_back_with_errors(&["api_key"]);

    assert_eq!(ApiKey::query().count().await?, 1);
    assert_eq!(ApiKey::find_or_fail(key.id).await?.name, "Original");

    Ok(())
}

#[laravel::test]
async fn users_are_limited_to_fifty_client_keys(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let user_id = user.id;
    ApiKey::factory()
        .count(50)
        .state(move |key, _| key.user_id(user_id))
        .create()
        .await?;

    app.post("/settings/api-keys")
        .acting_as(&user)
        .with_session(confirmed())
        .from("/settings/api-keys")
        .form([("name", "One Too Many")])
        .await
        .assert_redirect_back_with_errors(&["name"])
        .assert_session_has(
            "errors.default.name.0",
            "You have reached the maximum limit of 50 Client API keys.",
        );

    Ok(())
}
