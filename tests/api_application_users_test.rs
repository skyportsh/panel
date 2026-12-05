//! The Application API's overview, permission matrix and users, ported from
//! `ApplicationApiTest.php` (granular permissions, the user lifecycle, privilege escalation) and
//! `ApiKeyAuthenticationTest.php` (client and application keys stay apart, demotion evicts the
//! cached key).

mod api_support;
mod client_support;

use api_support::*;
use app::models::{ApiKey, Location, Node, Passkey, Server, ServerUser, User};
use app::testing::{DAEMON_TOKEN, admin, daemon_url, enrolled_node, fake_daemon, user};
use laravel::db;
use laravel::http::client;
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

const PASSWORD: &str = "StrongPassword!42";

fn with_database_sessions() -> Application {
    app::testing::configure()
        .with_env("SESSION_DRIVER", "database")
        .create()
}

async fn insert_session(id: &str, user_id: i64) -> laravel::Result<()> {
    let last_activity = laravel::now().timestamp().as_second();
    db::query!(
        "insert into sessions (id, user_id, ip_address, user_agent, payload, last_activity) values ({id}, {user_id}, '127.0.0.1', 'Test', 'payload', {last_activity})"
    )
    .statement()
    .await?;
    Ok(())
}

async fn session_count(user_id: i64) -> laravel::Result<usize> {
    let rows: Vec<(String,)> = db::default_connection()?
        .table("sessions")
        .filter(db::col("user_id").eq(user_id))
        .select(["id"])
        .get()
        .await?;
    Ok(rows.len())
}

async fn server_of(owner: &User, node: &Node) -> laravel::Result<Server> {
    let (owner_id, node_id) = (owner.id, node.id);
    Server::factory()
        .state(move |server, _| server.user_id(owner_id).node_id(node_id))
        .create()
        .await
}

// ---------------------------------------------------------------- access

#[laravel::test]
async fn application_api_enforces_granular_admin_permissions_across_modules(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.users.read"]).await?;

    app.get(app_api("/users")).token(&token).await.assert_ok();
    app.post(app_api("/users"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException")
        .assert_json_path("errors.0.detail", key_lacks("admin.users.create"));
    app.get(app_api("/nodes"))
        .token(&token)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.nodes.read"));
    app.get(app_api("/overview"))
        .token(&token)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.overview.read"));
    // The permission matrix needs no permission.
    app.get(app_api("/permissions")).token(&token).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn client_keys_and_non_admin_owners_are_refused(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let client_token = issue(&admin, &["*"], None).await?;
    let (_, application_token) = application_key(&admin, &["*"]).await?;

    app.get(app_api("/overview"))
        .token(&client_token)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException")
        .assert_json_path("message", "This endpoint requires an application API key.");
    app.get(app_api("/users")).token(&client_token).await.assert_forbidden();
    app.get(app_api("/overview")).await.assert_unauthorized();
    app.get(app_api("/overview"))
        .token(&application_token)
        .await
        .assert_ok();

    // An owner who is no longer an admin can't use their application key.
    let mut demoted = admin.clone();
    update!(demoted { is_admin: false }).await?;
    app.get(app_api("/overview"))
        .token(&application_token)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException")
        .assert_json_path(
            "errors.0.detail",
            "Application API keys require an active administrator account.",
        );

    Ok(())
}

// ---------------------------------------------------------------- overview

#[laravel::test]
async fn the_overview_counts_records_and_reports_each_node(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.overview.read"]).await?;
    user().await?;
    let mut online = enrolled_node().await?;
    update!(online {
        status: "online",
        last_seen_at: laravel::now().timestamp()
    })
    .await?;
    let mut stale = Node::factory().create().await?;
    update!(stale {
        status: "online",
        last_seen_at: laravel::now().timestamp() - 10.minutes()
    })
    .await?;
    let owner = user().await?;
    let mut first = server_of(&owner, &online).await?;
    update!(first {
        memory_mib: 1024,
        disk_mib: 4096
    })
    .await?;
    let mut second = server_of(&owner, &stale).await?;
    update!(second {
        memory_mib: 512,
        disk_mib: 1000
    })
    .await?;
    let locations = Location::query().count().await?;
    let cargos = app::models::Cargo::query().count().await?;

    app.get(app_api("/overview"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "overview")
        .assert_json_path("attributes.version", app::services::panel_version::current())
        .assert_json_path("attributes.protocol_version", 3)
        .assert_json_path("attributes.counts.users", 3)
        .assert_json_path("attributes.counts.admins", 1)
        .assert_json_path("attributes.counts.nodes", 2)
        .assert_json_path("attributes.counts.nodes_online", 1)
        .assert_json_path("attributes.counts.locations", locations)
        .assert_json_path("attributes.counts.cargos", cargos)
        .assert_json_path("attributes.counts.servers", 2)
        .assert_json_path("attributes.counts.api_keys", 1)
        .assert_json_path("attributes.allocated_resources.memory_mib", 1536)
        .assert_json_path("attributes.allocated_resources.disk_mib", 5096)
        .assert_json_path("attributes.nodes.0.id", online.id)
        .assert_json_path("attributes.nodes.0.fqdn", online.fqdn.as_str())
        .assert_json_path("attributes.nodes.0.status", "online")
        .assert_json_path("attributes.nodes.0.online", true)
        .assert_json_path("attributes.nodes.1.id", stale.id)
        .assert_json_path("attributes.nodes.1.online", false);

    let commit = app.get(app_api("/overview")).token(&token).await.json()["attributes"]["commit"].clone();
    assert!(commit.as_str().is_some_and(|commit| !commit.is_empty()));

    Ok(())
}

#[laravel::test]
async fn the_permission_matrix_lists_both_key_types(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.users.read"]).await?;

    let response = app.get(app_api("/permissions")).token(&token).await;
    response.assert_ok().assert_json_path("object", "permission_matrix");
    let body = response.json();
    let application = body["attributes"]["application"]["available"].as_array().unwrap();
    assert!(application.contains(&json!("admin.users.read")));
    assert!(application.contains(&json!("root.manage_admins")));
    let client = body["attributes"]["client"]["available"].as_array().unwrap();
    assert!(client.contains(&json!("server.read")));
    assert!(!client.contains(&json!("admin.users.read")));
    assert!(
        body["attributes"]["application"]["wildcards"]
            .as_array()
            .unwrap()
            .contains(&json!("*"))
    );
    assert!(body["attributes"]["client"]["groups"].is_array());

    Ok(())
}

// ---------------------------------------------------------------- users

#[laravel::test]
async fn users_are_listed_with_counts_filters_and_their_keys(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (key, token) = application_key(&admin, &["admin.users.read"]).await?;
    let mut alice = user().await?;
    update!(alice {
        name: "Alice Example",
        email: "alice@example.com"
    })
    .await?;
    let mut bob = user().await?;
    update!(bob {
        name: "Bob",
        email: "bob@example.com",
        suspended_at: laravel::now().timestamp()
    })
    .await?;
    let node = Node::factory().create().await?;
    server_of(&alice, &node).await?;
    server_of(&alice, &node).await?;
    issue(&alice, &["*"], None).await?;

    app.get(app_api("/users"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "list")
        .assert_json_path("meta.pagination.mode", "offset")
        .assert_json_path("meta.pagination.total", 3)
        .assert_json_path("data.0.object", "user")
        .assert_json_path("data.0.attributes.id", admin.id)
        .assert_json_path("data.0.attributes.is_admin", true)
        .assert_json_path("data.0.attributes.api_keys_count", 1)
        .assert_json_path("data.1.attributes.id", alice.id)
        .assert_json_path("data.1.attributes.servers_count", 2)
        .assert_json_path("data.1.attributes.api_keys_count", 1)
        .assert_json_missing_path("data.1.attributes.api_keys")
        .assert_json_path("data.2.attributes.is_suspended", true);

    let response = app
        .get(app_api("/users?include=api_keys&search=alice"))
        .token(&token)
        .await;
    response
        .assert_ok()
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.email", "alice@example.com")
        .assert_json_count_at("data.0.attributes.api_keys", 1)
        .assert_json_path("data.0.attributes.api_keys.0.type", "client")
        .assert_json_path("data.0.attributes.api_keys.0.is_active", true)
        .assert_json_missing_path("data.0.attributes.api_keys.0.permissions");
    assert!(
        response.json()["data"][0]["attributes"]["api_keys"][0]["masked_token"]
            .as_str()
            .unwrap()
            .starts_with("skp_c_")
    );

    app.get(app_api("/users?admin_only=1"))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", admin.id)
        .assert_json_path("data.0.attributes.api_keys_count", 1);
    app.get(app_api("/users?suspended=true"))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", bob.id);
    app.get(app_api("/users?per_page=1&pagination=cursor"))
        .token(&token)
        .await
        .assert_json_path("meta.pagination.mode", "cursor")
        .assert_json_path("meta.pagination.has_more_pages", true)
        .assert_json_count_at("data", 1);
    assert_eq!(key.r#type, ApiKey::TYPE_APPLICATION);

    Ok(())
}

#[laravel::test]
async fn users_are_created_verified_and_shown(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.users.create", "admin.users.read"]).await?;

    let response = app
        .post(app_api("/users"))
        .token(&token)
        .json(json!({
            "name": "Customer One",
            "email": "  Customer1@Example.com ",
            "password": PASSWORD,
            "password_confirmation": PASSWORD,
            "is_admin": false,
        }))
        .await;
    response
        .assert_created()
        .assert_json_path("object", "user")
        .assert_json_path("attributes.name", "Customer One")
        .assert_json_path("attributes.email", "customer1@example.com")
        .assert_json_path("attributes.is_admin", false)
        .assert_json_path("attributes.is_suspended", false)
        .assert_json_path("attributes.two_factor_enabled", false)
        .assert_json_missing_path("attributes.servers_count");
    let id = response.json()["attributes"]["id"].as_i64().unwrap();
    let created = User::find_or_fail(id).await?;
    assert!(created.email_verified_at.is_some());
    assert!(app::support::hashing::verify_password(PASSWORD, created.password.as_str()).await);

    let node = Node::factory().create().await?;
    server_of(&created, &node).await?;
    app.get(app_api(&format!("/users/{id}")))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.id", id)
        .assert_json_path("attributes.servers_count", 1)
        .assert_json_missing_path("attributes.api_keys_count");
    app.get(app_api("/users/999999"))
        .token(&token)
        .await
        .assert_not_found()
        .assert_json_path("errors.0.code", "NotFoundHttpException");

    Ok(())
}

#[laravel::test]
async fn creating_a_user_links_their_pending_invitations(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.users.create"]).await?;
    let server = Server::factory().create().await?;
    let server_id = server.id;
    let invitation = ServerUser::factory()
        .state(move |subuser, _| {
            subuser
                .server_id(server_id)
                .user_id(None::<i64>)
                .email("invitee@example.com")
                .permissions(json!(["control.console"]))
        })
        .create()
        .await?;

    let response = app
        .post(app_api("/users"))
        .token(&token)
        .json(json!({ "name": "Invitee", "email": "invitee@example.com", "password": PASSWORD }))
        .await;
    response.assert_created();
    let id = response.json()["attributes"]["id"].as_i64().unwrap();
    assert_eq!(ServerUser::find_or_fail(invitation.id).await?.user_id, Some(id));

    Ok(())
}

#[laravel::test]
async fn creating_users_is_validated(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.users.create"]).await?;

    let response = app
        .post(app_api("/users"))
        .token(&token)
        .json(json!({ "name": "", "email": "not-an-email", "password": "short" }))
        .await;
    response
        .assert_unprocessable()
        .assert_json_path("errors.0.code", "ValidationException");
    assert_eq!(
        error_fields(&response.json()),
        ["name", "email", "password", "password", "password", "password"]
    );

    app.post(app_api("/users"))
        .token(&token)
        .json(json!({ "name": "Taken", "email": admin.email, "password": PASSWORD }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "email");
    assert_eq!(User::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn admin_users_need_root_manage_admins(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let other_admin = User::factory().admin().create().await?;
    let regular = user().await?;
    let (_, manager) = application_key(&admin, &["admin.users.*"]).await?;
    let (_, root) = application_key(&admin, &["*"]).await?;

    app.post(app_api("/users"))
        .token(&manager)
        .json(json!({ "name": "Rogue", "email": "rogue@example.com", "password": PASSWORD, "is_admin": true }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "PrivilegeEscalationDenied")
        .assert_json_path("errors.0.source.field", "is_admin")
        .assert_json_path(
            "errors.0.detail",
            "Creating an administrator user requires the root.manage_admins permission.",
        );
    app.post(app_api("/users"))
        .token(&manager)
        .json(json!({ "name": "Standard", "email": "standard@example.com", "password": PASSWORD, "is_admin": false }))
        .await
        .assert_created();

    app.patch(app_api(&format!("/users/{}", regular.id)))
        .token(&manager)
        .json(json!({ "is_admin": true }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.source.field", "is_admin")
        .assert_json_path(
            "errors.0.detail",
            "Changing administrator privileges requires the root.manage_admins permission.",
        );
    // The admin check comes before validation: an invalid body still gets the 403.
    app.patch(app_api(&format!("/users/{}", other_admin.id)))
        .token(&manager)
        .json(json!({ "name": "" }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.source.field", "user")
        .assert_json_path(
            "errors.0.detail",
            "Modifying an administrator account requires the root.manage_admins permission.",
        );
    app.post(app_api(&format!("/users/{}/suspend", other_admin.id)))
        .token(&manager)
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "Suspending an administrator account requires the root.manage_admins permission.",
        );
    app.post(app_api(&format!("/users/{}/unsuspend", other_admin.id)))
        .token(&manager)
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "Unsuspending an administrator account requires the root.manage_admins permission.",
        );
    app.delete(app_api(&format!("/users/{}", other_admin.id)))
        .token(&manager)
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "Deleting an administrator account requires the root.manage_admins permission.",
        );
    app.delete(app_api("/users/bulk"))
        .token(&manager)
        .json(json!({ "ids": [other_admin.id, regular.id] }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.source.field", "ids")
        .assert_json_path(
            "errors.0.detail",
            "Deleting administrator accounts requires the root.manage_admins permission.",
        );
    assert!(User::find(regular.id).await?.is_some());
    assert!(User::find_or_fail(other_admin.id).await?.suspended_at.is_none());

    app.patch(app_api(&format!("/users/{}", regular.id)))
        .token(&root)
        .json(json!({ "is_admin": true }))
        .await
        .assert_ok()
        .assert_json_path("attributes.is_admin", true);
    app.patch(app_api(&format!("/users/{}", other_admin.id)))
        .token(&root)
        .json(json!({ "name": "Renamed Admin" }))
        .await
        .assert_ok()
        .assert_json_path("attributes.name", "Renamed Admin");

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn email_and_password_changes_need_root_manage_passwords(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let mut victim = user().await?;
    update!(victim {
        email: "victim@example.com"
    })
    .await?;
    app::services::user_sessions::rotate_remember_token(victim.id).await?;
    let victim_id = victim.id;
    Passkey::factory()
        .state(move |passkey, _| passkey.user_id(victim_id))
        .create()
        .await?;
    let remember_before = User::find_or_fail(victim.id).await?.remember_token;
    insert_session("victim-session-1", victim.id).await?;
    let (_, manager) = application_key(&admin, &["admin.users.*"]).await?;

    app.patch(app_api(&format!("/users/{}", victim.id)))
        .token(&manager)
        .json(json!({ "email": "attacker@example.com" }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "PrivilegeEscalationDenied")
        .assert_json_path("errors.0.source.field", "email")
        .assert_json_path(
            "errors.0.detail",
            "Changing a user email address via the API requires the root.manage_passwords permission.",
        );
    app.patch(app_api(&format!("/users/{}", victim.id)))
        .token(&manager)
        .json(json!({ "password": "HijackedPass!123" }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.source.field", "password")
        .assert_json_path(
            "errors.0.detail",
            "Resetting user passwords via the API requires the root.manage_passwords permission.",
        );
    // The same address in other case isn't a change.
    app.patch(app_api(&format!("/users/{}", victim.id)))
        .token(&manager)
        .json(json!({ "email": " VICTIM@example.com ", "name": "Victim" }))
        .await
        .assert_ok()
        .assert_json_path("attributes.name", "Victim")
        .assert_json_path("attributes.email", "victim@example.com");
    let unchanged = User::find_or_fail(victim.id).await?;
    assert!(unchanged.email_verified_at.is_some());
    assert_eq!(session_count(victim.id).await?, 1);

    let (_, recovery) = application_key(&admin, &["admin.users.update", "root.manage_passwords"]).await?;
    app.patch(app_api(&format!("/users/{}", victim.id)))
        .token(&recovery)
        .json(json!({ "email": "Verified-New@example.com" }))
        .await
        .assert_ok()
        .assert_json_path("attributes.email", "verified-new@example.com")
        .assert_json_path("attributes.email_verified_at", serde_json::Value::Null);
    let changed = User::find_or_fail(victim.id).await?;
    assert!(changed.email_verified_at.is_none());
    assert_ne!(changed.remember_token, remember_before);
    assert_eq!(session_count(victim.id).await?, 0);

    insert_session("victim-session-2", victim.id).await?;
    app.patch(app_api(&format!("/users/{}", victim.id)))
        .token(&recovery)
        .json(json!({ "password": "AnotherStrong!Pass9" }))
        .await
        .assert_ok();
    let changed = User::find_or_fail(victim.id).await?;
    assert!(app::support::hashing::verify_password("AnotherStrong!Pass9", changed.password.as_str()).await);
    assert_eq!(session_count(victim.id).await?, 0);
    assert_eq!(
        Passkey::query().filter(Passkey::user_id.eq(victim.id)).count().await?,
        0
    );

    // Even root keys can't change an administrator's email or password.
    let (_, full_root) = application_key(
        &admin,
        &["admin.users.update", "root.manage_admins", "root.manage_passwords"],
    )
    .await?;
    let target_admin = User::factory().admin().create().await?;
    let detail = "Administrator email addresses and passwords, including former administrators', can only be changed by that user from their account settings.";
    app.patch(app_api(&format!("/users/{}", target_admin.id)))
        .token(&full_root)
        .json(json!({ "email": "attacker-admin@example.com" }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.source.field", "email")
        .assert_json_path("errors.0.detail", detail);
    app.patch(app_api(&format!("/users/{}", target_admin.id)))
        .token(&full_root)
        .json(json!({ "password": "AttackerPass123!x" }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.source.field", "password");
    app.patch(app_api(&format!("/users/{}", admin.id)))
        .token(&full_root)
        .json(json!({ "email": "self-change@example.com" }))
        .await
        .assert_forbidden();
    assert_eq!(User::find_or_fail(target_admin.id).await?.email, target_admin.email);
    assert_eq!(User::find_or_fail(admin.id).await?.email, admin.email);

    // Taking the admin rights away first doesn't open the account up.
    app.patch(app_api(&format!("/users/{}", target_admin.id)))
        .token(&full_root)
        .json(json!({ "is_admin": false }))
        .await
        .assert_ok()
        .assert_json_path("attributes.is_admin", false);
    assert!(User::find_or_fail(target_admin.id).await?.admin_revoked_at.is_some());
    for (field, body) in [
        ("email", json!({ "email": "attacker-former@example.com" })),
        ("password", json!({ "password": "AttackerPass123!x" })),
    ] {
        app.patch(app_api(&format!("/users/{}", target_admin.id)))
            .token(&full_root)
            .json(body)
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.source.field", field)
            .assert_json_path("errors.0.detail", detail);
    }
    let former = User::find_or_fail(target_admin.id).await?;
    assert_eq!(former.email, target_admin.email);
    assert_eq!(former.password.as_str(), target_admin.password.as_str());

    Ok(())
}

#[laravel::test]
async fn updating_users_is_validated_and_never_self_demotes(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let other = user().await?;
    let target = user().await?;
    let (_, root) = application_key(&admin, &["*"]).await?;

    let response = app
        .patch(app_api(&format!("/users/{}", target.id)))
        .token(&root)
        .json(json!({ "name": "", "password": "weak" }))
        .await;
    response.assert_unprocessable();
    assert_eq!(
        error_fields(&response.json()),
        ["name", "password", "password", "password", "password"]
    );
    app.patch(app_api(&format!("/users/{}", target.id)))
        .token(&root)
        .json(json!({ "email": other.email }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "email")
        .assert_json_path("errors.0.detail", "The email has already been taken.");
    app.patch(app_api(&format!("/users/{}", target.id)))
        .token(&root)
        .json(json!({ "email": "not-an-email" }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "email");
    // Its own address isn't a clash.
    app.patch(app_api(&format!("/users/{}", target.id)))
        .token(&root)
        .json(json!({ "email": target.email }))
        .await
        .assert_ok();

    app.patch(app_api(&format!("/users/{}", admin.id)))
        .token(&root)
        .json(json!({ "is_admin": false }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.code", "SelfActionForbidden")
        .assert_json_path("errors.0.source.field", "is_admin")
        .assert_json_path(
            "errors.0.detail",
            "You cannot revoke your own administrator privileges.",
        );
    assert!(User::find_or_fail(admin.id).await?.is_admin);
    app.patch(app_api("/users/999999"))
        .token(&root)
        .json(json!({ "name": "Ghost" }))
        .await
        .assert_not_found();
    let (_, reader) = application_key(&admin, &["admin.users.read"]).await?;
    app.patch(app_api(&format!("/users/{}", target.id)))
        .token(&reader)
        .json(json!({ "name": "Nope" }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.users.update"));

    Ok(())
}

#[laravel::test]
async fn demoting_an_admin_evicts_their_cached_application_key(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target_admin = User::factory().admin().create().await?;
    let (_, root) = application_key(&admin, &["*"]).await?;
    let (_, target_token) = application_key(&target_admin, &["*"]).await?;
    let client_token = issue(&target_admin, &["*"], None).await?;

    app.get(app_api("/overview")).token(&target_token).await.assert_ok();
    app.get("/api/v1/client/account").token(&client_token).await.assert_ok();

    app.patch(app_api(&format!("/users/{}", target_admin.id)))
        .token(&root)
        .json(json!({ "is_admin": false }))
        .await
        .assert_ok()
        .assert_json_path("attributes.is_admin", false);
    app.get(app_api("/overview"))
        .token(&target_token)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException");
    app.get("/api/v1/client/account").token(&client_token).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn users_are_suspended_and_unsuspended(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = user().await?;
    let (_, token) = application_key(&admin, &["admin.users.suspend"]).await?;
    let client_token = issue(&target, &["*"], None).await?;
    app.get("/api/v1/client/account").token(&client_token).await.assert_ok();

    app.post(app_api(&format!("/users/{}/suspend", target.id)))
        .token(&token)
        .json(json!({ "reason": "Billing overdue" }))
        .await
        .assert_ok()
        .assert_json_path("object", "user")
        .assert_json_path("attributes.is_suspended", true);
    assert!(User::find_or_fail(target.id).await?.suspended_at.is_some());
    // The suspended user's cached key stops working at once.
    app.get("/api/v1/client/account")
        .token(&client_token)
        .await
        .assert_forbidden();

    app.post(app_api(&format!("/users/{}/unsuspend", target.id)))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.is_suspended", false)
        .assert_json_path("attributes.suspended_at", serde_json::Value::Null);
    app.get("/api/v1/client/account").token(&client_token).await.assert_ok();

    app.post(app_api(&format!("/users/{}/suspend", admin.id)))
        .token(
            &application_key(&admin, &["admin.users.suspend", "root.manage_admins"])
                .await?
                .1,
        )
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.code", "SelfActionForbidden")
        .assert_json_path("errors.0.detail", "You cannot suspend yourself.");
    app.post(app_api("/users/999999/suspend"))
        .token(&token)
        .await
        .assert_not_found();
    let (_, reader) = application_key(&admin, &["admin.users.read"]).await?;
    app.post(app_api(&format!("/users/{}/unsuspend", target.id)))
        .token(&reader)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.users.suspend"));

    Ok(())
}

#[laravel::test]
async fn deleting_a_user_removes_their_servers_from_skyportd(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.users.delete", "root.manage_admins"]).await?;
    let node = enrolled_node().await?;
    let http = fake_daemon().with(
        &daemon_url(&node, "/api/daemon/servers/*"),
        json!({ "ok": true, "volume_purged": true }),
    );
    let owner = user().await?;
    let server = server_of(&owner, &node).await?;

    app.delete(app_api(&format!("/users/{}", owner.id)))
        .token(&token)
        .await
        .assert_no_content();
    assert!(User::find(owner.id).await?.is_none());
    assert!(Server::find(server.id).await?.is_none());
    http.assert_sent(|request| {
        request.method() == laravel::http::Method::DELETE
            && request.url().ends_with(&format!("/api/daemon/servers/{}", server.id))
            && request.has_header("authorization", &format!("Bearer {DAEMON_TOKEN}"))
            && request.data()["purge_volume"] == true
    });

    app.delete(app_api(&format!("/users/{}", admin.id)))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.code", "SelfActionForbidden")
        .assert_json_path("errors.0.source.field", "user")
        .assert_json_path("errors.0.detail", "You cannot delete yourself.");
    app.delete(app_api("/users/999999"))
        .token(&token)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn a_daemon_failure_during_deletion_is_reported(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.users.delete"]).await?;
    let node = enrolled_node().await?;
    let _http = fake_daemon().with(
        &daemon_url(&node, "/api/daemon/servers/*"),
        client::response().status(500).json(json!({})),
    );
    let owner = user().await?;
    server_of(&owner, &node).await?;

    app.delete(app_api(&format!("/users/{}", owner.id)))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "user_deletion")
        .assert_json_path("attributes.deleted", true)
        .assert_json_path("attributes.deleted_servers", 1)
        .assert_json_path("attributes.remote_failures", 1)
        .assert_json_path(
            "attributes.warning",
            "Some servers owned by this user could not be removed from skyportd automatically.",
        );
    assert!(User::find(owner.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn users_are_bulk_deleted_except_the_key_owner(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.users.delete"]).await?;
    let first = user().await?;
    let second = user().await?;

    app.delete(app_api("/users/bulk"))
        .token(&token)
        .json(json!({ "ids": [first.id, second.id, first.id, admin.id] }))
        .await
        .assert_ok()
        .assert_json_path("object", "bulk_user_deletion")
        .assert_json_path("attributes.deleted_users", 2)
        .assert_json_path("attributes.deleted_servers", 0)
        .assert_json_path("attributes.remote_failures", 0);
    assert!(User::find(first.id).await?.is_none());
    assert!(User::find(second.id).await?.is_none());
    assert!(User::find(admin.id).await?.is_some());

    // Only the owner: nothing to delete, and the admin check doesn't apply.
    app.delete(app_api("/users/bulk"))
        .token(&token)
        .json(json!({ "ids": [admin.id] }))
        .await
        .assert_ok()
        .assert_json_path("attributes.deleted_users", 0);

    app.delete(app_api("/users/bulk"))
        .token(&token)
        .json(json!({ "ids": [] }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "ids");
    app.delete(app_api("/users/bulk"))
        .token(&token)
        .json(json!({ "ids": [999999] }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "ids.0");
    let too_many: Vec<i64> = (1..=101).collect();
    app.delete(app_api("/users/bulk"))
        .token(&token)
        .json(json!({ "ids": too_many }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "ids");
    let (_, reader) = application_key(&admin, &["admin.users.read"]).await?;
    app.delete(app_api("/users/bulk"))
        .token(&reader)
        .json(json!({ "ids": [admin.id] }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.users.delete"));

    Ok(())
}
