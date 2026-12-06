//! Ports of `tests/Feature/Admin/UsersTest.php`: the user list, account changes, suspension,
//! impersonation and deletion (with the owned servers removed from skyportd).

use app::models::{Allocation, Node, Passkey, Server, ServerUser, User};
use app::services::user_deletion;
use app::testing::{DAEMON_TOKEN, admin, daemon_url, enrolled_node, fake_daemon, user};
use laravel::auth::VerificationEmail;
use laravel::db;
use laravel::http::Method;
use laravel::http::client;
use laravel::mail;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::json;

async fn fresh(user: &User) -> laravel::Result<User> {
    User::find_or_fail(user.id).await
}

fn with_database_sessions() -> Application {
    app::testing::configure()
        .with_env("SESSION_DRIVER", "database")
        .create()
}

async fn insert_session(id: &str, user_id: i64) -> laravel::Result<()> {
    let now = laravel::now().timestamp().as_second();
    db::query!(
        "insert into sessions (id, user_id, ip_address, user_agent, payload, last_activity) values ({id}, {user_id}, '203.0.113.5', 'Browser', 'payload', {now})"
    )
    .statement()
    .await?;
    Ok(())
}

async fn has_sessions(user_id: i64) -> laravel::Result<bool> {
    let count = db::default_connection()?
        .table("sessions")
        .filter(db::col("user_id").eq(user_id))
        .count()
        .await?;
    Ok(count > 0)
}

/// A server of `owner` on `node`, holding a fresh allocation.
async fn owned_server(node: &Node, owner: &User) -> laravel::Result<(Server, Allocation)> {
    let node_id = node.id;
    let owner_id = owner.id;
    let mut allocation = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id))
        .create()
        .await?;
    let allocation_id = allocation.id;
    let server = Server::factory()
        .state(move |server, _| {
            server
                .node_id(node_id)
                .user_id(owner_id)
                .allocation_id(Some(allocation_id))
        })
        .create()
        .await?;
    update!(allocation {
        server_id: Some(server.id)
    })
    .await?;

    Ok((server, allocation))
}

async fn allocation_server(allocation: &Allocation) -> laravel::Result<Option<i64>> {
    Ok(Allocation::find_or_fail(allocation.id).await?.server_id)
}

// ---------------------------------------------------------------- list

#[laravel::test]
async fn non_admins_can_not_reach_the_users_page(app: Application) -> laravel::Result<()> {
    let user = user().await?;

    app.get("/admin/users").acting_as(&user).await.assert_forbidden();
    app.post("/admin/users")
        .acting_as(&user)
        .form([
            ("name", "Hack"),
            ("email", "hack@x.com"),
            ("password", "StrongPass123!"),
        ])
        .await
        .assert_forbidden();
    let target = User::factory().create().await?;
    app.patch(format!("/admin/users/{}", target.id))
        .acting_as(&user)
        .form([("name", "Hack"), ("email", "hack@x.com")])
        .await
        .assert_forbidden();
    app.delete(format!("/admin/users/{}", target.id))
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.get("/admin/users").await.assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn admins_see_the_users_page(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.get("/admin/users")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/users")
        .has("users.data")
        .has("filters")
        .equals("users.data.0.email", admin.email.as_str());

    Ok(())
}

#[laravel::test]
async fn admins_can_filter_and_search_users(app: Application) -> laravel::Result<()> {
    let admin = User::factory()
        .admin()
        .state(|user, _| user.name("Admin User"))
        .create()
        .await?;
    User::factory()
        .state(|user, _| user.name("Alice Smith").email("alice@example.com"))
        .create()
        .await?;
    User::factory()
        .state(|user, _| user.name("Bob Jones").email("bob@example.com"))
        .create()
        .await?;

    app.get("/admin/users?admin_only=1")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("users.data", 1)
        .equals("users.data.0.name", "Admin User")
        .equals("filters.admin_only", true);
    app.get("/admin/users?search=Alice")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("users.data", 1)
        .equals("users.data.0.name", "Alice Smith")
        .equals("filters.search", "Alice");
    app.get("/admin/users?search=bob@")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("users.data", 1)
        .equals("users.data.0.name", "Bob Jones");

    Ok(())
}

#[laravel::test]
async fn the_users_page_paginates(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    for number in 1..=11_i64 {
        let updated_at = laravel::now().timestamp() - laravel::time::SignedDuration::from_mins(20 - number);
        User::factory()
            .state(move |user, _| user.name(format!("User {number}")).updated_at(Some(updated_at)))
            .create()
            .await?;
    }

    app.get("/admin/users?page=2")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("users.current_page", 2)
        .equals("users.last_page", 2)
        .equals("users.total", 12)
        .has_count("users.data", 2)
        .equals("users.data.0.name", "User 2")
        .equals("users.data.1.name", "User 1");

    Ok(())
}

// ---------------------------------------------------------------- create

#[laravel::test]
async fn admins_can_create_users_and_admins(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.post("/admin/users")
        .acting_as(&admin)
        .from("/admin/users")
        .form([
            ("name", "New User"),
            ("email", "NewUser@Example.com"),
            ("password", "StrongPass123!"),
        ])
        .await
        .assert_redirect_to("/admin/users")
        .assert_session_has("success", "User created.");
    let created = User::query()
        .filter(User::email.eq("newuser@example.com"))
        .first()
        .await?
        .expect("the user should exist");
    assert_eq!(created.name, "New User");
    assert!(!created.is_admin);
    assert!(created.email_verified_at.is_some());

    app.post("/admin/users")
        .acting_as(&admin)
        .form([
            ("name", "Admin Person"),
            ("email", "adminperson@example.com"),
            ("password", "StrongPass123!"),
            ("is_admin", "1"),
        ])
        .await
        .assert_redirect();
    let created = User::query()
        .filter(User::email.eq("adminperson@example.com"))
        .first()
        .await?
        .expect("the admin should exist");
    assert!(created.is_admin);

    Ok(())
}

/// PHP fires `Verified` for the new account, whose listener links the server invitations sent to
/// its email.
#[laravel::test]
async fn creating_a_user_links_their_pending_invitations(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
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

    app.post("/admin/users")
        .acting_as(&admin)
        .form([
            ("name", "Invitee"),
            ("email", "Invitee@Example.com"),
            ("password", "StrongPass123!"),
        ])
        .await
        .assert_session_has("success", "User created.");
    let created = User::query()
        .filter(User::email.eq("invitee@example.com"))
        .first()
        .await?
        .expect("the user should exist");
    assert_eq!(ServerUser::find_or_fail(invitation.id).await?.user_id, Some(created.id));

    Ok(())
}

#[laravel::test]
async fn new_users_need_a_unique_email_and_a_strong_password(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    User::factory()
        .state(|user, _| user.email("taken@example.com"))
        .create()
        .await?;

    for (email, password, field) in [
        ("taken@example.com", "StrongPass123!", "email"),
        ("newuser@example.com", "short", "password"),
        ("weak@example.com", "password123", "password"),
    ] {
        app.post("/admin/users")
            .acting_as(&admin)
            .from("/admin/users")
            .form([("name", "Another User"), ("email", email), ("password", password)])
            .await
            .assert_redirect_back_with_errors(&[field]);
    }
    assert_eq!(User::query().count().await?, 2);

    Ok(())
}

// ---------------------------------------------------------------- update

#[laravel::test]
async fn admins_can_update_a_name_and_email(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = User::factory()
        .state(|user, _| user.name("Old Name").email("old@example.com"))
        .create()
        .await?;

    app.patch(format!("/admin/users/{}", target.id))
        .acting_as(&admin)
        .form([("name", "New Name"), ("email", "new@example.com")])
        .await
        .assert_redirect()
        .assert_session_has("success", "User updated.");

    let updated = fresh(&target).await?;
    assert_eq!(updated.name, "New Name");
    assert_eq!(updated.email, "new@example.com");

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn an_email_change_unverifies_and_revokes_the_target_sessions(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let admin = admin().await?;
    let target = User::factory()
        .state(|user, _| user.email("old@example.com"))
        .create()
        .await?;
    insert_session("target-session", target.id).await?;

    app.patch(format!("/admin/users/{}", target.id))
        .acting_as(&admin)
        .from("/admin/users")
        .form([("name", target.name.as_str()), ("email", "New@Example.com")])
        .await
        .assert_redirect_back_without_errors();

    let updated = fresh(&target).await?;
    assert_eq!(updated.email, "new@example.com");
    assert!(updated.email_verified_at.is_none());
    assert_ne!(updated.remember_token, target.remember_token);
    assert!(!has_sessions(target.id).await?);
    mail.assert_queued_where::<VerificationEmail>(|queued| queued.has_to("new@example.com"));

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn a_name_only_update_keeps_verification_and_sessions(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = user().await?;
    insert_session("target-session", target.id).await?;

    app.patch(format!("/admin/users/{}", target.id))
        .acting_as(&admin)
        .from("/admin/users")
        .form([("name", "Renamed"), ("email", target.email.as_str())])
        .await
        .assert_redirect_back_without_errors();

    let updated = fresh(&target).await?;
    assert_eq!(updated.name, "Renamed");
    assert!(updated.email_verified_at.is_some());
    assert_eq!(updated.remember_token, target.remember_token);
    assert!(has_sessions(target.id).await?);

    Ok(())
}

#[laravel::test]
async fn admin_emails_can_not_be_changed_here(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let other = User::factory()
        .admin()
        .state(|user, _| user.email("root@example.com"))
        .create()
        .await?;

    app.patch(format!("/admin/users/{}", other.id))
        .acting_as(&admin)
        .from("/admin/users")
        .form([("name", "Renamed"), ("email", "attacker@example.com")])
        .await
        .assert_redirect_back_with_errors(&["email"])
        .assert_session_has(
            "errors.default.email.0",
            "You cannot change the email address of another administrator or former administrator.",
        );
    assert_eq!(fresh(&other).await?.email, "root@example.com");

    app.patch(format!("/admin/users/{}", other.id))
        .acting_as(&admin)
        .from("/admin/users")
        .form([("name", "Renamed"), ("email", "root@example.com")])
        .await
        .assert_redirect_back_without_errors();
    assert_eq!(fresh(&other).await?.name, "Renamed");

    app.patch(format!("/admin/users/{}", admin.id))
        .acting_as(&admin)
        .from("/admin/users")
        .form([("name", admin.name.as_str()), ("email", "elsewhere@example.com")])
        .await
        .assert_redirect_back_with_errors(&["email"])
        .assert_session_has(
            "errors.default.email.0",
            "Change your own email address from your profile settings.",
        );
    assert_eq!(fresh(&admin).await?.email, admin.email);

    Ok(())
}

#[laravel::test]
async fn an_update_can_not_take_another_users_email(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    User::factory()
        .state(|user, _| user.email("taken@example.com"))
        .create()
        .await?;
    let target = user().await?;

    app.patch(format!("/admin/users/{}", target.id))
        .acting_as(&admin)
        .from("/admin/users")
        .form([("name", target.name.as_str()), ("email", "taken@example.com")])
        .await
        .assert_redirect_back_with_errors(&["email"]);
    assert_eq!(fresh(&target).await?.email, target.email);

    Ok(())
}

// ---------------------------------------------------------------- suspension

#[laravel::test]
async fn admins_can_suspend_and_unsuspend_users(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = user().await?;

    app.post(format!("/admin/users/{}/suspend", target.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", format!("{} has been suspended.", target.name));
    assert!(fresh(&target).await?.suspended_at.is_some());

    app.post(format!("/admin/users/{}/unsuspend", target.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", format!("{} has been unsuspended.", target.name));
    assert!(fresh(&target).await?.suspended_at.is_none());

    Ok(())
}

#[laravel::test]
async fn admins_can_not_suspend_themselves(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.post(format!("/admin/users/{}/suspend", admin.id))
        .acting_as(&admin)
        .from("/admin/users")
        .await
        .assert_redirect_back_with_errors(&["suspend"]);
    assert!(fresh(&admin).await?.suspended_at.is_none());

    Ok(())
}

// ---------------------------------------------------------------- impersonation

#[laravel::test]
async fn admins_can_impersonate_a_user(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = user().await?;

    app.post(format!("/admin/users/{}/impersonate", target.id))
        .acting_as(&admin)
        .with_session(json!({
            "auth": { "password_confirmed_at": laravel::now().timestamp().as_second() },
            "url": { "intended": "/admin/settings" },
            "recent_server_ids": [1, 2],
        }))
        .await
        .assert_redirect_to("/home")
        .assert_authenticated_as(&target)
        .assert_session_has("impersonator_id", admin.id)
        .assert_session_missing("auth.password_confirmed_at")
        .assert_session_missing("url.intended")
        .assert_session_missing("recent_server_ids")
        .assert_cookie_expired("remember_web");

    Ok(())
}

#[laravel::test]
async fn impersonation_answers_inertia_with_a_full_reload(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = user().await?;

    app.post(format!("/admin/users/{}/impersonate", target.id))
        .acting_as(&admin)
        .header("X-Inertia", "true")
        .await
        .assert_status(409)
        .assert_header_contains("X-Inertia-Location", "/home");

    Ok(())
}

#[laravel::test]
async fn impersonation_is_refused_for_admins_self_suspended_and_nested(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let other_admin = User::factory().admin().create().await?;
    let suspended = User::factory().suspended().create().await?;
    let target = user().await?;

    for (id, message) in [
        (admin.id, "You cannot impersonate yourself."),
        (other_admin.id, "You cannot impersonate another administrator."),
        (suspended.id, "You cannot impersonate a suspended user."),
    ] {
        app.post(format!("/admin/users/{id}/impersonate"))
            .acting_as(&admin)
            .from("/admin/users")
            .await
            .assert_redirect_back_with_errors(&["impersonate"])
            .assert_session_has("errors.default.impersonate.0", message)
            .assert_session_missing("impersonator_id");
    }

    app.post(format!("/admin/users/{}/impersonate", target.id))
        .acting_as(&other_admin)
        .with_session(json!({ "impersonator_id": admin.id }))
        .from("/admin/users")
        .await
        .assert_redirect_back_with_errors(&["impersonate"])
        .assert_session_has("errors.default.impersonate.0", "You are already impersonating a user.")
        .assert_session_has("impersonator_id", admin.id);

    let regular = user().await?;
    app.post(format!("/admin/users/{}/impersonate", target.id))
        .acting_as(&regular)
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn stopping_impersonation_signs_the_admin_back_in(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = user().await?;

    app.post("/admin/stop-impersonating")
        .acting_as(&target)
        .with_session(json!({
            "impersonator_id": admin.id,
            "auth": { "password_confirmed_at": laravel::now().timestamp().as_second() },
            "url": { "intended": "/settings/security" },
            "recent_server_ids": [9],
        }))
        .await
        .assert_redirect_to("/admin/users")
        .assert_authenticated_as(&admin)
        .assert_session_missing("impersonator_id")
        .assert_session_missing("auth.password_confirmed_at")
        .assert_session_missing("url.intended")
        .assert_session_missing("recent_server_ids");

    app.post("/admin/stop-impersonating")
        .acting_as(&target)
        .with_session(json!({ "impersonator_id": admin.id }))
        .header("X-Inertia", "true")
        .await
        .assert_status(409)
        .assert_header_contains("X-Inertia-Location", "/admin/users");

    Ok(())
}

#[laravel::test]
async fn stopping_without_an_impersonation_goes_home(app: Application) -> laravel::Result<()> {
    let target = user().await?;
    let confirmed_at = laravel::now().timestamp().as_second();

    app.post("/admin/stop-impersonating")
        .acting_as(&target)
        .with_session(json!({ "auth": { "password_confirmed_at": confirmed_at } }))
        .await
        .assert_redirect_to("/home")
        .assert_session_has("auth.password_confirmed_at", confirmed_at);

    Ok(())
}

#[laravel::test]
async fn stopping_signs_out_when_the_admin_lost_access(app: Application) -> laravel::Result<()> {
    let target = user().await?;
    let demoted = user().await?;
    let suspended = User::factory().admin().suspended().create().await?;

    for impersonator in [demoted.id, suspended.id, 999_999] {
        app.post("/admin/stop-impersonating")
            .acting_as(&target)
            .with_session(json!({
                "impersonator_id": impersonator,
                "auth": { "password_confirmed_at": laravel::now().timestamp().as_second() },
            }))
            .await
            .assert_redirect_to("/login")
            .assert_guest()
            .assert_session_missing("impersonator_id")
            .assert_session_missing("auth.password_confirmed_at");
    }
    assert_eq!(fresh(&target).await?.remember_token, target.remember_token);

    Ok(())
}

// ---------------------------------------------------------------- deletion

#[laravel::test]
async fn admins_can_delete_users_but_not_themselves(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = user().await?;

    app.delete(format!("/admin/users/{}", target.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", format!("{} has been deleted.", target.name))
        .assert_session_missing("warning");
    assert!(User::find(target.id).await?.is_none());

    app.delete(format!("/admin/users/{}", admin.id))
        .acting_as(&admin)
        .from("/admin/users")
        .await
        .assert_redirect_back_with_errors(&["delete"]);
    assert!(User::find(admin.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn admins_can_bulk_delete_users_except_themselves(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let users = User::factory().count(3).create().await?;
    let mut ids: Vec<i64> = users.iter().map(|user| user.id).collect();
    ids.push(admin.id);

    app.delete("/admin/users/bulk-destroy")
        .acting_as(&admin)
        .json(json!({ "ids": ids }))
        .await
        .assert_redirect()
        .assert_session_has("success", "3 users deleted.");

    assert_eq!(User::query().count().await?, 1);
    assert!(User::find(admin.id).await?.is_some());

    app.delete("/admin/users/bulk-destroy")
        .acting_as(&admin)
        .from("/admin/users")
        .json(json!({ "ids": [999_999] }))
        .await
        .assert_invalid(&["ids.0"]);

    Ok(())
}

#[laravel::test]
async fn deleting_a_user_removes_their_servers_from_skyportd(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let target = user().await?;
    let other = user().await?;
    let node = enrolled_node().await?;
    let http = http.with(&daemon_url(&node, "/api/daemon/servers/*"), json!({ "ok": true }));
    let (server_one, allocation_one) = owned_server(&node, &target).await?;
    let (server_two, allocation_two) = owned_server(&node, &target).await?;
    let (other_server, other_allocation) = owned_server(&node, &other).await?;

    app.delete(format!("/admin/users/{}", target.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", format!("{} has been deleted.", target.name))
        .assert_session_missing("warning");

    assert!(User::find(target.id).await?.is_none());
    assert!(Server::find(server_one.id).await?.is_none());
    assert!(Server::find(server_two.id).await?.is_none());
    assert!(Server::find(other_server.id).await?.is_some());
    assert_eq!(allocation_server(&allocation_one).await?, None);
    assert_eq!(allocation_server(&allocation_two).await?, None);
    assert_eq!(allocation_server(&other_allocation).await?, Some(other_server.id));

    http.assert_sent_count(2);
    for server in [&server_one, &server_two] {
        let url = daemon_url(&node, &format!("/api/daemon/servers/{}", server.id));
        http.assert_sent(|request| {
            request.method() == Method::DELETE
                && request.url().ends_with(&url)
                && request.has_header("authorization", &format!("Bearer {DAEMON_TOKEN}"))
                && request.data()["uuid"] == "11111111-2222-3333-4444-555555555555"
                && request.data()["purge_volume"] == true
        });
    }

    Ok(())
}

#[laravel::test]
async fn a_failed_skyportd_removal_flashes_a_warning(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let target = user().await?;
    let node = enrolled_node().await?;
    let http = http.with(
        &daemon_url(&node, "/api/daemon/servers/*"),
        client::response()
            .status(500)
            .json(json!({ "message": "daemon unavailable" })),
    );
    let (server, allocation) = owned_server(&node, &target).await?;

    app.delete(format!("/admin/users/{}", target.id))
        .acting_as(&admin)
        .await
        .assert_session_has("success", format!("{} has been deleted.", target.name))
        .assert_session_present("warning");

    assert!(User::find(target.id).await?.is_none());
    assert!(Server::find(server.id).await?.is_none());
    assert_eq!(allocation_server(&allocation).await?, None);
    http.assert_sent_count(1);

    Ok(())
}

#[laravel::test]
async fn bulk_deletion_removes_owned_servers_and_spares_the_admin(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let user_one = user().await?;
    let user_two = user().await?;
    let node = enrolled_node().await?;
    let (admin_server, admin_allocation) = owned_server(&node, &admin).await?;
    let (server_one, allocation_one) = owned_server(&node, &user_one).await?;
    let (server_two, allocation_two) = owned_server(&node, &user_two).await?;
    let http = http
        .with(
            &daemon_url(&node, &format!("/api/daemon/servers/{}", server_one.id)),
            json!({ "ok": true, "volume_purged": true }),
        )
        .with(
            &daemon_url(&node, &format!("/api/daemon/servers/{}", server_two.id)),
            json!({ "ok": true }),
        );

    app.delete("/admin/users/bulk-destroy")
        .acting_as(&admin)
        .json(json!({ "ids": [admin.id, user_one.id, user_two.id, user_one.id] }))
        .await
        .assert_session_has("success", "2 users deleted.")
        .assert_session_missing("warning");

    assert!(User::find(admin.id).await?.is_some());
    assert!(Server::find(admin_server.id).await?.is_some());
    assert_eq!(allocation_server(&admin_allocation).await?, Some(admin_server.id));
    assert!(Server::find(server_one.id).await?.is_none());
    assert!(Server::find(server_two.id).await?.is_none());
    assert_eq!(allocation_server(&allocation_one).await?, None);
    assert_eq!(allocation_server(&allocation_two).await?, None);
    http.assert_sent_count(2);

    Ok(())
}

#[laravel::test]
async fn bulk_deletion_warns_when_any_removal_fails(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let user_one = user().await?;
    let user_two = user().await?;
    let node = enrolled_node().await?;
    let (server_one, _) = owned_server(&node, &user_one).await?;
    let (server_two, _) = owned_server(&node, &user_two).await?;
    let http = http
        .with(
            &daemon_url(&node, &format!("/api/daemon/servers/{}", server_one.id)),
            json!({ "ok": true }),
        )
        .with(
            &daemon_url(&node, &format!("/api/daemon/servers/{}", server_two.id)),
            client::response().status(500).json(json!({ "message": "failed" })),
        );

    app.delete("/admin/users/bulk-destroy")
        .acting_as(&admin)
        .json(json!({ "ids": [user_one.id, user_two.id] }))
        .await
        .assert_session_has("success", "2 users deleted.")
        .assert_session_present("warning");

    assert!(Server::find(server_one.id).await?.is_none());
    assert!(Server::find(server_two.id).await?.is_none());
    http.assert_sent_count(2);

    Ok(())
}

#[laravel::test]
async fn servers_on_unenrolled_nodes_count_as_remote_failures(_app: Application) -> laravel::Result<()> {
    let _http = fake_daemon();
    let owner = user().await?;
    let node = Node::factory().create().await?;
    owned_server(&node, &owner).await?;

    let result = user_deletion::delete(&owner).await?;

    assert_eq!(result.deleted_users, 1);
    assert_eq!(result.deleted_servers, 1);
    assert_eq!(result.remote_failures, 1);

    Ok(())
}

#[laravel::test]
async fn deleting_unknown_ids_does_nothing(_app: Application) -> laravel::Result<()> {
    let result = user_deletion::delete_by_ids(&[999_999]).await?;

    assert_eq!(result, user_deletion::DeletionResult::default());
    assert_eq!(
        user_deletion::delete_by_ids(&[]).await?,
        user_deletion::DeletionResult::default()
    );

    Ok(())
}

#[laravel::test]
async fn deletion_revokes_password_reset_tokens_case_insensitively(_app: Application) -> laravel::Result<()> {
    let one = User::factory()
        .state(|user, _| user.email("BulkOne@Example.COM"))
        .create()
        .await?;
    let two = User::factory()
        .state(|user, _| user.email("bulktwo@example.com"))
        .create()
        .await?;
    User::factory()
        .state(|user, _| user.email("survivor@example.com"))
        .create()
        .await?;
    for email in ["bulkone@example.com", "BULKTWO@EXAMPLE.COM", "survivor@example.com"] {
        db::query!("insert into password_reset_tokens (email, token, created_at) values ({email}, 'token', null)")
            .statement()
            .await?;
    }

    let result = user_deletion::delete_by_ids(&[one.id, two.id]).await?;

    assert_eq!(result.deleted_users, 2);
    let remaining: Vec<(String,)> = db::default_connection()?
        .table("password_reset_tokens")
        .select(["email"])
        .get()
        .await?;
    assert_eq!(remaining, vec![("survivor@example.com".to_owned(),)]);

    Ok(())
}

// ---------------------------------------------------------------- record page

#[laravel::test]
async fn admins_see_a_users_record_page_with_their_servers(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = user().await?;
    let node = Node::factory().create().await?;
    let (server, _) = owned_server(&node, &target).await?;

    app.get(format!("/admin/users/{}?tab=servers", target.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/users/show")
        .equals("user.email", target.email.as_str())
        .equals("user.two_factor_enabled", false)
        .equals("tab", "servers")
        .has_count("servers", 1)
        .equals("servers.0.id", server.id)
        .equals("servers.0.node", node.name.as_str());

    app.get(format!("/admin/users/{}?tab=nonsense", target.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("tab", "overview");
    app.get(format!("/admin/users/{}", target.id))
        .acting_as(&target)
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test(app = with_database_sessions)]
async fn admins_can_set_a_users_password_which_signs_them_out(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = user().await?;
    insert_session("target-session", target.id).await?;
    let target_id = target.id;
    Passkey::factory()
        .state(move |passkey, _| passkey.user_id(target_id))
        .create()
        .await?;

    app.put(format!("/admin/users/{}/password", target.id))
        .acting_as(&admin)
        .form([
            ("password", "AnotherStrong!Pass9"),
            ("password_confirmation", "AnotherStrong!Pass9"),
        ])
        .await
        .assert_redirect()
        .assert_session_has(
            "success",
            "Password updated. The user has been signed out everywhere and their passkeys were removed.",
        );
    let stored = fresh(&target).await?;
    assert!(app::support::hashing::verify_password("AnotherStrong!Pass9", stored.password.as_str()).await);
    assert!(!has_sessions(target.id).await?);
    assert_eq!(
        Passkey::query().filter(Passkey::user_id.eq(target.id)).count().await?,
        0
    );

    for (password, confirmation) in [("AnotherStrong!Pass9", "Different!Pass9"), ("short", "short")] {
        app.put(format!("/admin/users/{}/password", target.id))
            .acting_as(&admin)
            .from("/admin/users")
            .form([("password", password), ("password_confirmation", confirmation)])
            .await
            .assert_redirect_back_with_errors(&["password"]);
    }

    Ok(())
}

#[laravel::test]
async fn admin_and_former_admin_credentials_can_not_be_set_here(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let other = User::factory().admin().create().await?;
    let set_password = |target: &User| {
        app.put(format!("/admin/users/{}/password", target.id))
            .acting_as(&admin)
            .from("/admin/users")
            .form([
                ("password", "AnotherStrong!Pass9"),
                ("password_confirmation", "AnotherStrong!Pass9"),
            ])
    };

    set_password(&other)
        .await
        .assert_redirect_back_with_errors(&["password"])
        .assert_session_has(
            "errors.default.password.0",
            "You cannot set the password of another administrator or former administrator.",
        );
    set_password(&admin).await.assert_session_has(
        "errors.default.password.0",
        "Change your own password from your profile settings.",
    );

    // Demoting first doesn't help: the account stays protected.
    app.put(format!("/admin/users/{}/role", other.id))
        .acting_as(&admin)
        .form([("is_admin", "0")])
        .await
        .assert_redirect();
    let demoted = fresh(&other).await?;
    assert!(!demoted.is_admin);
    assert!(demoted.admin_revoked_at.is_some());
    set_password(&demoted)
        .await
        .assert_redirect_back_with_errors(&["password"]);
    app.patch(format!("/admin/users/{}", other.id))
        .acting_as(&admin)
        .from("/admin/users")
        .form([("name", other.name.as_str()), ("email", "attacker@example.com")])
        .await
        .assert_redirect_back_with_errors(&["email"]);
    let after = fresh(&other).await?;
    assert_eq!(after.email, other.email);
    assert_eq!(after.password.as_str(), other.password.as_str());

    app.get(format!("/admin/users/{}", other.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("user.credentials_protected", true);

    Ok(())
}

#[laravel::test]
async fn admins_can_promote_and_demote_others_but_not_themselves(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = user().await?;

    app.put(format!("/admin/users/{}/role", target.id))
        .acting_as(&admin)
        .form([("is_admin", "1")])
        .await
        .assert_redirect()
        .assert_session_has("success", format!("{} is now an administrator.", target.name));
    assert!(fresh(&target).await?.is_admin);

    app.put(format!("/admin/users/{}/role", target.id))
        .acting_as(&admin)
        .form([("is_admin", "1")])
        .await
        .assert_session_has("success", "Role unchanged.");

    app.put(format!("/admin/users/{}/role", target.id))
        .acting_as(&admin)
        .form([("is_admin", "0")])
        .await
        .assert_redirect()
        .assert_session_has("success", format!("{} is no longer an administrator.", target.name));
    assert!(!fresh(&target).await?.is_admin);

    app.put(format!("/admin/users/{}/role", admin.id))
        .acting_as(&admin)
        .from("/admin/users")
        .form([("is_admin", "0")])
        .await
        .assert_redirect_back_with_errors(&["is_admin"]);
    assert!(fresh(&admin).await?.is_admin);

    Ok(())
}

#[laravel::test]
async fn admins_can_reset_a_users_two_factor(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = User::factory().with_two_factor().create().await?;
    assert!(target.has_enabled_two_factor());

    app.delete(format!("/admin/users/{}/two-factor", target.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has(
            "success",
            format!("Two-factor authentication has been reset for {}.", target.name),
        );
    let stored = fresh(&target).await?;
    assert!(stored.two_factor_secret.is_none());
    assert!(stored.two_factor_recovery_codes.is_none());
    assert!(stored.two_factor_confirmed_at.is_none());

    app.delete(format!("/admin/users/{}/two-factor", target.id))
        .acting_as(&admin)
        .from("/admin/users")
        .await
        .assert_redirect_back_with_errors(&["two_factor"]);

    Ok(())
}

#[laravel::test]
async fn deleting_from_the_record_page_returns_to_the_list(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let target = user().await?;

    app.delete(format!("/admin/users/{}", target.id))
        .acting_as(&admin)
        .from(&format!("/admin/users/{}?tab=danger", target.id))
        .await
        .assert_redirect_to("/admin/users")
        .assert_session_has("success", format!("{} has been deleted.", target.name));
    assert!(User::find(target.id).await?.is_none());

    Ok(())
}
