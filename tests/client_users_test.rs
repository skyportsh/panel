//! Ports of `ServerUsersTest` (area B). The profile email-change case belongs to the settings
//! area; invitation linking is exercised through `server_subusers::link_pending_invitations`.

mod client_support;

use app::models::{ServerUser, User, UserActivity};
use app::services::server_subusers;
use client_support::*;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::json;

fn url(f: &Fixture, path: &str) -> String {
    format!("/server/{}/users{path}", f.server.id)
}

fn invite(email: &str, permissions: &[&str]) -> serde_json::Value {
    json!({ "email": email, "permissions": permissions })
}

async fn row(f: &Fixture, email: &str) -> laravel::Result<Option<ServerUser>> {
    ServerUser::first_where(ServerUser::server_id.eq(f.server.id) & ServerUser::email.eq(email)).await
}

async fn user_with_email(email: &str) -> laravel::Result<User> {
    let email = email.to_owned();
    User::factory()
        .state(move |user, _| user.email(email.clone()))
        .create()
        .await
}

#[laravel::test]
async fn server_owner_can_view_the_users_page_with_granular_permission_groups(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let groups = ServerUser::permission_groups().as_array().map_or(0, Vec::len);

    app.get(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .component("server/users")
        .equals("server.user_id", f.owner.id)
        .equals("isOwner", true)
        .equals("canManage", true)
        .has_count("subusers", 0)
        .has_count("permissionGroups", groups)
        .has_count("availablePermissions", ServerUser::available_permissions().len());

    Ok(())
}

#[laravel::test]
async fn other_users_cannot_view_the_users_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let stranger = app::testing::user().await?;
    let console = subuser(&f, &["console"]).await?;

    app.get(url(&f, "")).acting_as(&stranger).await.assert_status(403);
    app.get(url(&f, "")).acting_as(&console).await.assert_status(403);

    Ok(())
}

#[laravel::test]
async fn subuser_with_user_read_permission_can_view_the_users_page_without_user_identity_leakage(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let member = user_with_email("subuser@example.com").await?;
    share(&f.server, &member, &["control.console", "user.read"]).await?;

    let response = app.get(url(&f, "")).acting_as(&member).await;
    response
        .assert_ok()
        .assert_inertia()
        .equals("canManage", false)
        .equals("isOwner", false)
        .has_count("subusers", 1)
        .equals("subusers.0.email", "subuser@example.com")
        .equals("subusers.0.permissions", json!(["control.console", "user.read"]))
        .missing("subusers.0.user")
        .missing("subusers.0.user_id");
    let owner_view = app.get(url(&f, "")).acting_as(&f.owner).await;
    assert!(!owner_view.text().contains(&member.name));

    Ok(())
}

#[laravel::test]
async fn server_owner_can_add_an_existing_subuser_with_granular_permissions(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let member = user_with_email("new@example.com").await?;

    let response = app
        .post(url(&f, ""))
        .acting_as(&f.owner)
        .json(invite(
            "  NEW@example.com ",
            &["control.console", "file.read", "file.read", ""],
        ))
        .await;
    response.assert_redirect().assert_session_has(
        "success",
        "Subuser permissions saved. If an account matches this email address, access has been granted.",
    );

    let added = row(&f, "new@example.com").await?.expect("added");
    assert_eq!(added.user_id, Some(member.id));
    assert_eq!(
        added.permission_list(),
        vec!["control.console".to_owned(), "file.read".to_owned()]
    );

    Ok(())
}

#[laravel::test]
async fn adding_an_unknown_email_does_not_reveal_whether_the_user_exists(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let existing = user_with_email("existing-person@example.com").await?;

    for email in ["existing-person@example.com", "nonexistent@example.com"] {
        app.post(url(&f, ""))
            .acting_as(&f.owner)
            .json(invite(email, &["control.console"]))
            .await
            .assert_redirect()
            .assert_session_has(
                "success",
                "Subuser permissions saved. If an account matches this email address, access has been granted.",
            );
    }
    assert_eq!(
        row(&f, "nonexistent@example.com").await?.expect("pending").user_id,
        None
    );
    assert_eq!(
        row(&f, "existing-person@example.com").await?.expect("linked").user_id,
        Some(existing.id)
    );

    app.get(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_inertia()
        .has_count("subusers", 2)
        .equals("subusers.0.permissions", json!(["control.console"]))
        .equals("subusers.1.permissions", json!(["control.console"]))
        .missing("subusers.0.account_matched")
        .missing("subusers.1.user");

    Ok(())
}

#[laravel::test]
async fn invitations_to_unverified_accounts_stay_pending_until_verified(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let email = "victim@example.com".to_owned();
    let squatter = User::factory()
        .unverified()
        .state(move |user, _| user.email(email.clone()))
        .create()
        .await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(invite("victim@example.com", &["control.console"]))
        .await
        .assert_session_has(
            "success",
            "Subuser permissions saved. If an account matches this email address, access has been granted.",
        );
    assert_eq!(row(&f, "victim@example.com").await?.expect("pending").user_id, None);
    app.get(format!("/server/{}/console", f.server.id))
        .acting_as(&squatter)
        .await
        .assert_status(403);
    assert_eq!(server_subusers::link_pending_invitations(&squatter).await?, 0);

    let mut verified = squatter.clone();
    update!(verified {
        email_verified_at: Some(laravel::now().timestamp())
    })
    .await?;
    assert_eq!(server_subusers::link_pending_invitations(&verified).await?, 1);
    assert_eq!(
        row(&f, "victim@example.com").await?.expect("linked").user_id,
        Some(squatter.id)
    );

    Ok(())
}

#[laravel::test]
async fn cannot_add_yourself_the_owner_or_the_same_email_twice(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let admin = app::testing::admin().await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(invite(&f.owner.email.to_uppercase(), &["control.console"]))
        .await
        .assert_status(422)
        .assert_json_path("errors.email.0", "You cannot add yourself as a subuser.");
    app.post(url(&f, ""))
        .acting_as(&admin)
        .json(invite(&f.owner.email, &["control.console"]))
        .await
        .assert_status(422)
        .assert_json_path("errors.email.0", "You cannot add the server owner as a subuser.");
    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(invite("duplicate@example.com", &["control.console"]))
        .await
        .assert_status(302);
    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(invite("duplicate@example.com", &["file.read"]))
        .await
        .assert_status(422)
        .assert_json_path(
            "errors.email.0",
            "This email address has already been added to this server.",
        );

    Ok(())
}

#[laravel::test]
async fn server_owner_can_update_permissions_and_remove_both_linked_and_unlinked_subusers(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let linked = subuser(&f, &["control.console"]).await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(invite("ghost@example.com", &["control.console"]))
        .await
        .assert_redirect();
    let ghost = row(&f, "ghost@example.com").await?.expect("pending");

    app.patch(url(&f, &format!("/{}", ghost.id)))
        .acting_as(&f.owner)
        .json(json!({ "permissions": ["control.console", "file.read", "control.start", "file.read"] }))
        .await
        .assert_redirect()
        .assert_session_has("success", "Permissions updated.");
    assert_eq!(
        ServerUser::find_or_fail(ghost.id).await?.permission_list(),
        vec![
            "control.console".to_owned(),
            "file.read".to_owned(),
            "control.start".to_owned()
        ]
    );

    let linked_row = ServerUser::first_where(ServerUser::user_id.eq(linked.id))
        .await?
        .expect("linked");
    for id in [ghost.id, linked_row.id] {
        app.delete(url(&f, &format!("/{id}")))
            .acting_as(&f.owner)
            .await
            .assert_redirect()
            .assert_session_has("success", "User removed from this server.");
        assert!(ServerUser::find(id).await?.is_none());
    }
    app.delete(url(&f, "/999999"))
        .acting_as(&f.owner)
        .await
        .assert_status(404);

    Ok(())
}

#[laravel::test]
async fn subusers_of_other_servers_cannot_be_changed(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let elsewhere = ServerUser::factory().create().await?;

    app.patch(url(&f, &format!("/{}", elsewhere.id)))
        .acting_as(&f.owner)
        .json(json!({ "permissions": ["file.read"] }))
        .await
        .assert_status(422)
        .assert_json_path("message", "This user does not belong to this server.");
    app.delete(url(&f, &format!("/{}", elsewhere.id)))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .await
        .assert_status(422);
    assert!(ServerUser::find(elsewhere.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn admin_can_add_subusers_to_any_server(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let admin = app::testing::admin().await?;
    let member = user_with_email("admin-added@example.com").await?;

    app.post(url(&f, ""))
        .acting_as(&admin)
        .json(invite("admin-added@example.com", &["control.console"]))
        .await
        .assert_redirect();
    assert_eq!(
        row(&f, "admin-added@example.com").await?.expect("added").user_id,
        Some(member.id)
    );
    app.get(url(&f, ""))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("canManage", true)
        .equals("isOwner", false);

    Ok(())
}

#[laravel::test]
async fn must_select_at_least_one_valid_granular_permission(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;

    for (body, field, message) in [
        (
            invite("a@example.com", &[]),
            "permissions",
            "Please select at least one permission.",
        ),
        (
            invite("a@example.com", &["", ""]),
            "permissions",
            "Please select at least one permission.",
        ),
        (
            invite("a@example.com", &["invalid.permission"]),
            "permissions.0",
            "One or more selected permissions are invalid.",
        ),
        (
            invite("not-an-email", &["file.read"]),
            "email",
            "Please enter a valid email address.",
        ),
        (
            json!({ "permissions": ["file.read"] }),
            "email",
            "Please enter an email address.",
        ),
    ] {
        app.post(url(&f, ""))
            .acting_as(&f.owner)
            .json(body)
            .await
            .assert_status(422)
            .assert_json(json!({ "message": message, "errors": { field: [message] } }));
    }
    // Blank-only permissions fail in the same pass as the other fields.
    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(invite("not-an-email", &["", ""]))
        .await
        .assert_status(422)
        .assert_invalid(&["email", "permissions"]);
    let member = subuser(&f, &["file.read"]).await?;
    let row = ServerUser::first_where(ServerUser::user_id.eq(member.id))
        .await?
        .expect("row");
    app.patch(url(&f, &format!("/{}", row.id)))
        .acting_as(&f.owner)
        .json(json!({ "permissions": [] }))
        .await
        .assert_status(422)
        .assert_invalid(&["permissions"]);

    Ok(())
}

#[laravel::test]
async fn subuser_with_user_read_permission_cannot_manage_subusers(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let member = subuser(&f, &["user.read", "settings.read"]).await?;
    let own = ServerUser::first_where(ServerUser::user_id.eq(member.id))
        .await?
        .expect("row");
    let target = user_with_email("target@example.com").await?;
    let item = url(&f, &format!("/{}", own.id));

    app.post(url(&f, ""))
        .acting_as(&member)
        .json(invite("target@example.com", &["control.console"]))
        .await
        .assert_status(403);
    app.post(url(&f, ""))
        .acting_as(&member)
        .json(invite("not-an-email", &["invalid.permission"]))
        .await
        .assert_status(403);
    app.patch(&item)
        .acting_as(&member)
        .json(json!({ "permissions": ["control.console"] }))
        .await
        .assert_status(403);
    app.patch(&item)
        .acting_as(&member)
        .json(json!({ "permissions": ["invalid.permission"] }))
        .await
        .assert_status(403);
    app.delete(&item)
        .acting_as(&member)
        .header("accept", "application/json")
        .await
        .assert_status(403)
        .assert_json_path("message", "Only the server owner or an admin can manage users.");

    assert!(
        ServerUser::first_where(ServerUser::user_id.eq(target.id))
            .await?
            .is_none()
    );
    assert_eq!(
        ServerUser::find_or_fail(own.id).await?.permission_list(),
        vec!["user.read".to_owned(), "settings.read".to_owned()]
    );

    Ok(())
}

#[laravel::test]
async fn subuser_additions_updates_and_removals_are_logged_for_admins(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    user_with_email("logged@example.com").await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(invite("logged@example.com", &["control.console"]))
        .await
        .assert_redirect();
    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(invite("logged@example.com", &["control.console"]))
        .await
        .assert_invalid(&["email"]);
    let added = row(&f, "logged@example.com").await?.expect("added");
    app.patch(url(&f, &format!("/{}", added.id)))
        .acting_as(&f.owner)
        .json(json!({ "permissions": ["control.console", "file.read"] }))
        .await
        .assert_redirect();
    app.delete(url(&f, &format!("/{}", added.id)))
        .acting_as(&f.owner)
        .await
        .assert_redirect();

    let logs = UserActivity::query()
        .filter(UserActivity::user_id.eq(f.owner.id))
        .order_by(UserActivity::id)
        .get()
        .await?;
    assert_eq!(logs.len(), 4);
    let context: Vec<serde_json::Value> = logs.iter().map(|log| log.context.clone().unwrap_or_default()).collect();
    assert_eq!(logs[0].action, "Added server subuser");
    assert_eq!(context[0]["target_email"], "logged@example.com");
    assert_eq!(context[0]["admin_audit"]["account_matched"], true);
    assert_eq!(context[0]["server_id"], f.server.id);
    assert_eq!(logs[1].action, "Rejected server subuser request");
    assert_eq!(context[1]["outcome"], "duplicate_rejected");
    assert_eq!(logs[2].action, "Updated server subuser permissions");
    assert_eq!(context[2]["previous_permissions"], json!(["control.console"]));
    assert_eq!(context[2]["permissions"], json!(["control.console", "file.read"]));
    assert_eq!(logs[3].action, "Removed server subuser");
    assert_eq!(
        context[3]["removed_permissions"],
        json!(["control.console", "file.read"])
    );
    assert_eq!(context[3]["outcome"], "removed");

    Ok(())
}
