//! The Client API's server settings, subusers and workflows, with their daemon pushes, validation
//! errors and denials. Includes the port of `client api subuser endpoint preserves
//! non-enumerating privacy by omitting user ids and names` (`ClientApiPermissionsTest.php`).

mod api_support;
mod client_support;

use api_support::*;
use app::models::{Server, ServerUser, User, UserActivity, Workflow};
use app::services::app_settings;
use app::testing::fake_daemon;
use client_support::*;
use laravel::http::Method;
use laravel::http::client;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

async fn workflow(f: &Fixture, name: &str) -> laravel::Result<Workflow> {
    let (server_id, name) = (f.server.id, name.to_owned());
    Workflow::factory()
        .state(move |workflow, _| workflow.server_id(server_id).name(name.clone()))
        .create()
        .await
}

// ---------------------------------------------------------------- settings

#[laravel::test]
async fn settings_show_the_image_startup_cargo_and_sftp_details(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let mut server = f.server.clone();
    update!(server {
        startup_command_override: Some("java -jar custom.jar".to_owned()),
        docker_image_override: Some("ghcr.io/custom:1".to_owned())
    })
    .await?;

    app.get(api(&f, "/settings"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "server_settings")
        .assert_json_path("attributes.id", f.server.id)
        .assert_json_path("attributes.name", "Alpha")
        .assert_json_path("attributes.status", "running")
        .assert_json_path("attributes.docker_image", "ghcr.io/java:21")
        .assert_json_path("attributes.effective_docker_image", "ghcr.io/java:21")
        .assert_json_path("attributes.effective_docker_image_label", "Java 21")
        .assert_json_path("attributes.startup_command", "java -jar custom.jar")
        .assert_json_path("attributes.startup_command_override", "java -jar custom.jar")
        .assert_json_path("attributes.docker_image_override", "ghcr.io/custom:1")
        .assert_json_path("attributes.cargo.id", f.cargo.id)
        .assert_json_path("attributes.cargo.name", "Paper")
        .assert_json_path("attributes.cargo.docker_images.0.label", "Java 17")
        .assert_json_path("attributes.cargo.docker_images.0.image", "ghcr.io/java:17")
        .assert_json_path("attributes.cargo.docker_images.1.label", "Java 21")
        .assert_json_path("attributes.sftp.host", "node.example.com")
        .assert_json_path("attributes.sftp.port", f.node.sftp_port);

    // In allocation IP mode the primary allocation's alias is used.
    app_settings::set_sftp_ip_mode("allocation_ip").await?;
    app.get(api(&f, "/settings"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.sftp.host", "play.example.test");

    Ok(())
}

#[laravel::test]
async fn renaming_the_server_pushes_it_to_the_daemon(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(SYNC_URL, ok());
    let (f, token) = api_fixture().await?;

    app.patch(api(&f, "/settings/general"))
        .token(&token)
        .json(json!({ "name": "Renamed Survival" }))
        .await
        .assert_ok()
        .assert_json_path("object", "server_settings")
        .assert_json_path("attributes.id", f.server.id)
        .assert_json_path("attributes.name", "Renamed Survival")
        .assert_json_missing_path("attributes.docker_image")
        .assert_json_path("meta.daemon_synced", true);
    assert_eq!(Server::find_or_fail(f.server.id).await?.name, "Renamed Survival");
    http.assert_sent(|request| {
        is_sync_of(request, &f.server) && request.data()["server"]["name"] == "Renamed Survival"
    });

    let _http = fake_daemon().with(SYNC_URL, client::response().status(500));
    app.patch(api(&f, "/settings/general"))
        .token(&token)
        .json(json!({ "name": "Again" }))
        .await
        .assert_ok()
        .assert_json_path("meta.daemon_synced", false);

    for (body, detail) in [
        (json!({}), "Please enter a server name."),
        (
            json!({ "name": "x".repeat(256) }),
            "The name field must not be greater than 255 characters.",
        ),
    ] {
        app.patch(api(&f, "/settings/general"))
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.source.field", "name")
            .assert_json_path("errors.0.detail", detail);
    }

    Ok(())
}

#[laravel::test]
async fn the_docker_image_must_be_one_of_the_cargos(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(SYNC_URL, ok());
    let (f, token) = api_fixture().await?;

    for (body, detail) in [
        (json!({}), "Please choose a Docker image."),
        (
            json!({ "docker_image": "ghcr.io/attacker/invalid:probe" }),
            "Please choose a valid Docker image for this cargo.",
        ),
    ] {
        app.patch(api(&f, "/settings/startup"))
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.source.field", "docker_image")
            .assert_json_path("errors.0.detail", detail);
    }
    http.assert_nothing_sent();

    app.patch(api(&f, "/settings/startup"))
        .token(&token)
        .json(json!({ "docker_image": "ghcr.io/java:17" }))
        .await
        .assert_ok()
        .assert_json_path("object", "server_settings")
        .assert_json_path("attributes.id", f.server.id)
        .assert_json_path("attributes.docker_image", "ghcr.io/java:17")
        .assert_json_path("attributes.effective_docker_image", "ghcr.io/java:17")
        .assert_json_path("meta.daemon_synced", true);
    assert_eq!(
        Server::find_or_fail(f.server.id).await?.docker_image.as_deref(),
        Some("ghcr.io/java:17")
    );
    http.assert_sent(|request| is_sync_of(request, &f.server));

    Ok(())
}

#[laravel::test]
async fn settings_endpoints_deny_keys_scopes_and_subusers_without_the_permission(
    app: Application,
) -> laravel::Result<()> {
    let http = fake_daemon();
    let (f, _) = api_fixture().await?;
    let endpoints = [
        (Method::GET, "/settings", "settings.read", false),
        (Method::PATCH, "/settings/general", "settings.rename", true),
        (Method::PATCH, "/settings/startup", "settings.startup", true),
    ];

    let files_only = issue(&f.owner, &["file.read"], None).await?;
    let other = sibling(&f, "Other", 25570).await?;
    let scoped = issue(&f.owner, &["settings.*"], Some(vec![other.id])).await?;
    let teammate = User::factory().create().await?;
    share(&f.server, &teammate, &["file.read"]).await?;
    let teammate_token = issue(&teammate, &["*"], None).await?;
    for (method, path, permission, form) in endpoints {
        let body = json!({ "name": "", "docker_image": "nope" });
        app.request(method.clone(), api(&f, path))
            .token(&files_only)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", key_lacks(permission));
        app.request(method.clone(), api(&f, path))
            .token(&scoped)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", if form { UNAUTHORIZED } else { NOT_SCOPED });
        app.request(method, api(&f, path))
            .token(&teammate_token)
            .json(body)
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", if form { UNAUTHORIZED } else { USER_DENIED });
    }
    http.assert_nothing_sent();

    // A subuser holding `settings.rename` may rename.
    let renamer = User::factory().create().await?;
    share(&f.server, &renamer, &["settings.rename"]).await?;
    let renamer_token = issue(&renamer, &["settings.rename"], None).await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    app.patch(api(&f, "/settings/general"))
        .token(&renamer_token)
        .json(json!({ "name": "By Subuser" }))
        .await
        .assert_ok();

    Ok(())
}

// ---------------------------------------------------------------- subusers

#[laravel::test]
async fn client_api_subuser_endpoint_preserves_non_enumerating_privacy_by_omitting_user_ids_and_names(
    app: Application,
) -> laravel::Result<()> {
    let (f, _) = api_fixture().await?;
    let teammate = User::factory()
        .state(|user, _| user.name("Hidden Real Display Name").email("teammate@example.com"))
        .create()
        .await?;
    share(&f.server, &teammate, &["user.read"]).await?;
    let owner_key = issue(&f.owner, &["user.*"], None).await?;

    let response = app.get(api(&f, "/users")).token(&owner_key).await;
    response.assert_ok();
    let attributes = response.json()["data"][0]["attributes"].clone();
    assert!(attributes.get("user_id").is_none());
    assert!(attributes.get("user").is_none());
    assert_eq!(attributes["email"], "teammate@example.com");
    assert!(!response.text().contains("Hidden Real Display Name"));

    Ok(())
}

#[laravel::test]
async fn subusers_are_listed_newest_first_with_expanded_permissions(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let linked = User::factory()
        .state(|user, _| user.email("Linked@Example.com"))
        .create()
        .await?;
    let first = share(&f.server, &linked, &["power"]).await?;
    let server_id = f.server.id;
    let pending = ServerUser::factory()
        .state(move |subuser, _| {
            subuser
                .server_id(server_id)
                .user_id(None::<i64>)
                .email("pending@example.com")
                .permissions(json!(["file.read"]))
        })
        .create()
        .await?;

    let response = app.get(api(&f, "/users")).token(&token).await;
    response
        .assert_ok()
        .assert_json_count_at("data", 2)
        .assert_json_path("data.0.object", "subuser")
        .assert_json_path("data.0.attributes.id", pending.id)
        .assert_json_path("data.0.attributes.email", "pending@example.com")
        .assert_json_path("data.0.attributes.permissions", json!(["file.read"]))
        .assert_json_path("data.1.attributes.id", first.id)
        .assert_json_path("data.1.attributes.email", "linked@example.com")
        .assert_json_path("meta.pagination.total", 2);
    let permissions = response.json()["data"][1]["attributes"]["permissions"].clone();
    assert!(permissions.as_array().unwrap().contains(&json!("control.start")));
    assert!(!permissions.as_array().unwrap().contains(&json!("power")));

    Ok(())
}

#[laravel::test]
async fn subusers_are_added_with_normalized_input(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let invitee = User::factory()
        .state(|user, _| user.email("ops@example.com"))
        .create()
        .await?;

    let response = app
        .post(api(&f, "/users"))
        .token(&token)
        .json(json!({
            "email": "  OPS@Example.com ",
            "permissions": ["backup.read", "", "backup.read", "file.read", 5],
        }))
        .await;
    response
        .assert_created()
        .assert_json_path("object", "subuser")
        .assert_json_path("attributes.email", "ops@example.com")
        .assert_json_path("attributes.permissions", json!(["backup.read", "file.read"]))
        .assert_json_path(
            "meta.message",
            "Subuser permissions saved. If an account matches this email address, access has been granted.",
        );
    let id = response.json()["attributes"]["id"].as_i64().unwrap();
    let stored = ServerUser::find_or_fail(id).await?;
    assert_eq!(stored.server_id, f.server.id);
    assert_eq!(stored.user_id, Some(invitee.id));
    assert_eq!(stored.email, "ops@example.com");

    // The API activity records the subuser outcome.
    let activity = UserActivity::query()
        .filter(UserActivity::route_name.eq("api.v1.client.servers.users.store"))
        .first()
        .await?
        .expect("the request is recorded");
    let context = activity.context.expect("a context");
    assert_eq!(context["outcome"], "created");
    assert_eq!(context["server_user_id"], id);

    Ok(())
}

#[laravel::test]
async fn adding_subusers_is_validated(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let teammate = User::factory().create().await?;
    share(&f.server, &teammate, &["file.read"]).await?;

    for (body, field, detail) in [
        (
            json!({ "permissions": ["file.read"] }),
            "email",
            "Please enter an email address.",
        ),
        (
            json!({ "email": "not-an-email", "permissions": ["file.read"] }),
            "email",
            "Please enter a valid email address.",
        ),
        (
            json!({ "email": "a@example.com" }),
            "permissions",
            "Please select at least one permission.",
        ),
        (
            json!({ "email": "a@example.com", "permissions": ["", ""] }),
            "permissions",
            "Please select at least one permission.",
        ),
        (
            json!({ "email": "a@example.com", "permissions": ["file.read", "root.everything"] }),
            "permissions.1",
            "One or more selected permissions are invalid.",
        ),
        (
            json!({ "email": f.owner.email, "permissions": ["file.read"] }),
            "email",
            "You cannot add yourself as a subuser.",
        ),
        (
            json!({ "email": teammate.email, "permissions": ["file.read"] }),
            "email",
            "This email address has already been added to this server.",
        ),
    ] {
        app.post(api(&f, "/users"))
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.source.field", field)
            .assert_json_path("errors.0.detail", detail);
    }
    assert_eq!(
        ServerUser::query()
            .filter(ServerUser::server_id.eq(f.server.id))
            .count()
            .await?,
        1
    );

    // An admin adding the owner is refused.
    let admin = app::testing::admin().await?;
    let admin_token = issue(&admin, &["*"], None).await?;
    app.post(api(&f, "/users"))
        .token(&admin_token)
        .json(json!({ "email": f.owner.email, "permissions": ["file.read"] }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "You cannot add the server owner as a subuser.");

    Ok(())
}

#[laravel::test]
async fn subuser_permissions_are_replaced_and_access_removed(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let teammate = User::factory().create().await?;
    let subuser = share(&f.server, &teammate, &["file.read"]).await?;

    app.patch(api(&f, &format!("/users/{}", subuser.id)))
        .token(&token)
        .json(json!({ "permissions": ["backup.read", "file.read", "backup.read", ""] }))
        .await
        .assert_ok()
        .assert_json_path("object", "subuser")
        .assert_json_path("attributes.id", subuser.id)
        .assert_json_path("attributes.email", teammate.email.to_lowercase())
        .assert_json_path("attributes.permissions", json!(["backup.read", "file.read"]));
    assert_eq!(
        ServerUser::find_or_fail(subuser.id).await?.permissions,
        json!(["backup.read", "file.read"])
    );

    for body in [
        json!({}),
        json!({ "permissions": [] }),
        json!({ "permissions": ["nope"] }),
    ] {
        app.patch(api(&f, &format!("/users/{}", subuser.id)))
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.code", "ValidationException");
    }

    app.delete(api(&f, &format!("/users/{}", subuser.id)))
        .token(&token)
        .await
        .assert_no_content();
    assert!(ServerUser::find(subuser.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn subuser_management_needs_the_owner_or_an_admin_with_the_key_permission(
    app: Application,
) -> laravel::Result<()> {
    let (f, _) = api_fixture().await?;
    let teammate = User::factory().create().await?;
    let subuser = share(
        &f.server,
        &teammate,
        &["user.read", "user.create", "user.update", "user.delete"],
    )
    .await?;
    let endpoints = [
        (Method::GET, "/users".to_owned(), "user.read", None),
        (Method::POST, "/users".to_owned(), "user.create", Some(true)),
        (
            Method::PATCH,
            format!("/users/{}", subuser.id),
            "user.update",
            Some(true),
        ),
        (
            Method::DELETE,
            format!("/users/{}", subuser.id),
            "user.delete",
            Some(false),
        ),
    ];
    let body = json!({ "email": "bad", "permissions": ["nope"] });

    let files_only = issue(&f.owner, &["file.read"], None).await?;
    let other = sibling(&f, "Other", 25570).await?;
    let scoped = issue(&f.owner, &["user.*"], Some(vec![other.id])).await?;
    let teammate_token = issue(&teammate, &["*"], None).await?;
    for (method, path, permission, form) in &endpoints {
        app.request(method.clone(), api(&f, path))
            .token(&files_only)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", key_lacks(permission));
        app.request(method.clone(), api(&f, path))
            .token(&scoped)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path(
                "errors.0.detail",
                if *form == Some(true) { UNAUTHORIZED } else { NOT_SCOPED },
            );
        // A subuser holding every user permission still isn't the owner.
        if let Some(form) = form {
            app.request(method.clone(), api(&f, path))
                .token(&teammate_token)
                .json(body.clone())
                .await
                .assert_forbidden()
                .assert_json_path(
                    "errors.0.detail",
                    if *form {
                        UNAUTHORIZED
                    } else {
                        "Only the server owner or an admin can manage users."
                    },
                );
        }
    }
    // The subuser may list.
    app.get(api(&f, "/users")).token(&teammate_token).await.assert_ok();
    // The owner's key needs `user.read` besides the action's permission.
    let create_only = issue(&f.owner, &["user.create"], None).await?;
    app.post(api(&f, "/users"))
        .token(&create_only)
        .json(json!({ "email": "new@example.com", "permissions": ["file.read"] }))
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "This API key lacks the required permission (user.read).",
        );
    assert!(ServerUser::find(subuser.id).await?.is_some());

    Ok(())
}

// ---------------------------------------------------------------- workflows

#[laravel::test]
async fn workflows_are_listed_shown_and_created(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let older = workflow(&f, "Older").await?;
    let newer = workflow(&f, "Newer").await?;

    app.get(api(&f, "/workflows"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 2)
        .assert_json_path("data.0.object", "workflow")
        .assert_json_path("data.0.attributes.id", newer.id)
        .assert_json_path("data.1.attributes.id", older.id)
        .assert_json_path("meta.pagination.total", 2);

    app.get(api(&f, &format!("/workflows/{}", older.id)))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.id", older.id)
        .assert_json_path("attributes.server_id", f.server.id)
        .assert_json_path("attributes.name", "Older")
        .assert_json_path("attributes.enabled", true)
        .assert_json_path("attributes.nodes", json!([]))
        .assert_json_path("attributes.edges", json!([]));

    let response = app
        .post(api(&f, "/workflows"))
        .token(&token)
        .json(json!({ "name": "Nightly Restart" }))
        .await;
    response
        .assert_created()
        .assert_json_path("object", "workflow")
        .assert_json_path("attributes.name", "Nightly Restart")
        .assert_json_path("attributes.enabled", true)
        .assert_json_path("attributes.nodes", json!([]));
    let id = response.json()["attributes"]["id"].as_i64().unwrap();
    assert_eq!(Workflow::find_or_fail(id).await?.server_id, f.server.id);

    for (body, detail) in [
        (json!({}), "Please enter a workflow name."),
        (
            json!({ "name": "x".repeat(256) }),
            "The name field must not be greater than 255 characters.",
        ),
    ] {
        app.post(api(&f, "/workflows"))
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.source.field", "name")
            .assert_json_path("errors.0.detail", detail);
    }

    Ok(())
}

#[laravel::test]
async fn workflows_are_updated_with_their_validated_fields_and_deleted(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let existing = workflow(&f, "Nightly").await?;
    let path = api(&f, &format!("/workflows/{}", existing.id));

    app.patch(&path)
        .token(&token)
        .json(json!({
            "enabled": false,
            "nodes": [
                { "id": "n1", "type": "trigger", "kind": "schedule", "config": { "cron": "0 4 * * *" }, "extra": "dropped" },
                { "id": "n2", "type": "action", "kind": "power" },
            ],
            "edges": [{ "from": "n1", "to": "n2" }],
        }))
        .await
        .assert_ok()
        .assert_json_path("attributes.name", "Nightly")
        .assert_json_path("attributes.enabled", false)
        .assert_json_path(
            "attributes.nodes",
            json!([
                { "id": "n1", "type": "trigger", "kind": "schedule", "config": { "cron": "0 4 * * *" } },
                { "id": "n2", "type": "action", "kind": "power" },
            ]),
        )
        .assert_json_path("attributes.edges", json!([{ "from": "n1", "to": "n2" }]));

    app.patch(&path)
        .token(&token)
        .json(json!({ "name": "Renamed" }))
        .await
        .assert_ok()
        .assert_json_path("attributes.name", "Renamed")
        .assert_json_path("attributes.enabled", false)
        .assert_json_path("attributes.edges.0.from", "n1");
    let stored = Workflow::find_or_fail(existing.id).await?;
    assert_eq!(stored.name, "Renamed");
    assert!(!stored.enabled);

    for (body, field, detail) in [
        (
            json!({ "nodes": [{ "id": "n1", "type": "bogus", "kind": "x" }] }),
            "nodes.0.type",
            "Invalid node type.",
        ),
        (
            json!({ "nodes": [{ "id": "n1", "type": "action" }] }),
            "nodes.0.kind",
            "Each node must have a kind.",
        ),
        (
            json!({ "nodes": [{ "id": "n1", "type": "action", "kind": "x", "config": { "a": "y".repeat(5001) } }] }),
            "nodes.0.config.a",
            "Node config values are too large.",
        ),
    ] {
        app.patch(&path)
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.source.field", field)
            .assert_json_path("errors.0.detail", detail);
    }
    let too_many: Vec<Value> = (0..101)
        .map(|index| json!({ "id": format!("n{index}"), "type": "action", "kind": "x" }))
        .collect();
    app.patch(&path)
        .token(&token)
        .json(json!({ "nodes": too_many }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "nodes");
    assert_eq!(Workflow::find_or_fail(existing.id).await?.name, "Renamed");

    app.delete(&path).token(&token).await.assert_no_content();
    assert!(Workflow::find(existing.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn only_owners_and_admins_with_the_key_permission_manage_workflows(app: Application) -> laravel::Result<()> {
    let (f, _) = api_fixture().await?;
    let existing = workflow(&f, "Nightly").await?;
    let endpoints = [
        (Method::GET, "/workflows".to_owned(), "workflow.read", false),
        (Method::POST, "/workflows".to_owned(), "workflow.create", true),
        (
            Method::GET,
            format!("/workflows/{}", existing.id),
            "workflow.read",
            false,
        ),
        (
            Method::PATCH,
            format!("/workflows/{}", existing.id),
            "workflow.update",
            true,
        ),
        (
            Method::DELETE,
            format!("/workflows/{}", existing.id),
            "workflow.delete",
            false,
        ),
    ];
    let owner_only = "Only the server owner or an administrator can manage workflows.";
    let body = json!({ "name": "", "nodes": "nope" });

    let files_only = issue(&f.owner, &["file.read"], None).await?;
    let other = sibling(&f, "Other", 25570).await?;
    let scoped = issue(&f.owner, &["workflow.*"], Some(vec![other.id])).await?;
    let teammate = User::factory().create().await?;
    share(&f.server, &teammate, &["control.*", "settings.read"]).await?;
    let teammate_token = issue(&teammate, &["*"], None).await?;
    for (method, path, permission, form) in &endpoints {
        app.request(method.clone(), api(&f, path))
            .token(&files_only)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", key_lacks(permission));
        app.request(method.clone(), api(&f, path))
            .token(&scoped)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", if *form { UNAUTHORIZED } else { NOT_SCOPED });
        app.request(method.clone(), api(&f, path))
            .token(&teammate_token)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", if *form { UNAUTHORIZED } else { owner_only });
    }
    assert_eq!(Workflow::find_or_fail(existing.id).await?.name, "Nightly");

    let admin = app::testing::admin().await?;
    let admin_token = issue(&admin, &["workflow.read"], None).await?;
    app.get(api(&f, "/workflows"))
        .token(&admin_token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 1);

    Ok(())
}
