//! The Application API's servers, ported from `ApplicationApiTest.php` (provisioning, includes,
//! install log, startup, reinstall, transfer, delete, server extra allocations) and the API half
//! of `ServerTransferControllersTest.php`, with the daemon failure and refusal paths.

mod api_support;
mod client_support;

use api_support::*;
use app::models::{
    Allocation, Cargo, Node, NodeCredential, Server, ServerEvent, ServerTransfer, ServerUser, User, UserActivity,
};
use app::testing::{DAEMON_TOKEN, admin, fake_daemon, user};
use client_support::*;
use laravel::http::Method;
use laravel::http::client;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

/// The fixture with its node online (servers can only be created on connected nodes).
async fn online_fixture() -> laravel::Result<Fixture> {
    let f = fixture().await?;
    let mut node = f.node.clone();
    update!(node {
        status: "online",
        last_seen_at: Some(laravel::now().timestamp())
    })
    .await?;
    Ok(Fixture { node, ..f })
}

fn servers(path: &str) -> String {
    app_api(&format!("/servers{path}"))
}

fn server_path(server: &Server, path: &str) -> String {
    servers(&format!("/{}{path}", server.id))
}

/// A daemon URL of the fixture node for any server endpoint.
fn any_server_url() -> String {
    format!("{NODE_FQDN}:2800/api/daemon/servers/*")
}

async fn full_key() -> laravel::Result<(User, String)> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["*"]).await?;
    Ok((admin, token))
}

// ---------------------------------------------------------------- reading

#[laravel::test]
async fn servers_are_listed_with_filters_and_includes(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (_, token) = full_key().await?;
    let other = foreign_fixture().await?;
    let extra = free_allocation(&f, 25570).await?;
    let mut extra = extra;
    update!(extra {
        server_id: Some(f.server.id)
    })
    .await?;

    app.get(servers(""))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("meta.pagination.mode", "offset")
        .assert_json_path("meta.pagination.total", 2)
        .assert_json_path("data.0.object", "server")
        .assert_json_path("data.0.attributes.id", f.server.id)
        .assert_json_path("data.0.attributes.name", "Alpha")
        .assert_json_path("data.0.attributes.user_id", f.owner.id)
        .assert_json_path("data.0.attributes.allocation_id", f.allocation.id)
        .assert_json_path("data.0.attributes.databases_count", 0)
        .assert_json_path("data.0.attributes.variables", json!({}))
        .assert_json_missing_path("data.0.attributes.node")
        .assert_json_missing_path("data.0.attributes.allocation")
        .assert_json_missing_path("data.0.attributes.active_transfer");

    app.get(servers(
        "?include=user,node,cargo,allocation,allocations,transfer&pagination=cursor",
    ))
    .token(&token)
    .await
    .assert_ok()
    .assert_json_path("meta.pagination.mode", "cursor")
    .assert_json_path("data.0.attributes.user.email", f.owner.email.as_str())
    .assert_json_path("data.0.attributes.node.fqdn", NODE_FQDN)
    .assert_json_path("data.0.attributes.node.sftp_port", f.node.sftp_port)
    .assert_json_path("data.0.attributes.node.online", false)
    .assert_json_path("data.0.attributes.cargo.name", "Paper")
    .assert_json_path("data.0.attributes.allocation.id", f.allocation.id)
    .assert_json_path("data.0.attributes.allocation.is_primary", true)
    .assert_json_path("data.0.attributes.allocation.created_at", Value::Null)
    .assert_json_count_at("data.0.attributes.allocations", 2)
    .assert_json_path("data.0.attributes.allocations.1.id", extra.id)
    .assert_json_path("data.0.attributes.allocations.1.is_primary", false)
    .assert_json_path("data.0.attributes.active_transfer", Value::Null);

    for (query, id) in [
        (format!("?user_id={}", other.owner.id), other.server.id),
        (format!("?node_id={}", f.node.id), f.server.id),
        (format!("?cargo_id={}", other.cargo.id), other.server.id),
        ("?status=running".to_owned(), other.server.id),
        ("?search=Foreign".to_owned(), other.server.id),
    ] {
        app.get(servers(&query))
            .token(&token)
            .await
            .assert_json_count_at("data", 1)
            .assert_json_path("data.0.attributes.id", id);
    }
    app.get(servers("?user_id=abc"))
        .token(&token)
        .await
        .assert_json_count_at("data", 0);

    Ok(())
}

#[laravel::test]
async fn a_server_is_shown_with_its_relations_and_active_transfer(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (_, token) = full_key().await?;
    let target = Node::factory().create().await?;
    let target_allocation = create!(Allocation::factory() { node: &target }).await?;
    let transfer = create!(ServerTransfer::factory() {
        server: &f.server,
        source_node_id: f.node.id,
        target_node: &target,
        target_allocation: &target_allocation,
        status: "extracting",
        progress: Some(55),
    })
    .await?;

    app.get(server_path(&f.server, ""))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "server")
        .assert_json_path("attributes.node.sftp_port", f.node.sftp_port)
        .assert_json_path("attributes.user.id", f.owner.id)
        .assert_json_path("attributes.cargo.id", f.cargo.id)
        .assert_json_path("attributes.allocation.port", 25565)
        .assert_json_path("attributes.databases_count", 0)
        .assert_json_path("attributes.active_transfer.id", transfer.id)
        .assert_json_path("attributes.active_transfer.status", "extracting")
        .assert_json_path("attributes.active_transfer.progress", 55)
        .assert_json_path("attributes.active_transfer.target_node_id", target.id)
        .assert_json_missing_path("attributes.allocations");
    app.get(server_path(&f.server, "?include=allocations"))
        .token(&token)
        .await
        .assert_json_count_at("attributes.allocations", 1);
    app.get(servers("/999999")).token(&token).await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn server_endpoints_need_their_permission_and_an_admin_application_key(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let admin = admin().await?;
    let (_, read_only) = application_key(&admin, &["admin.servers.read"]).await?;
    let http = fake_daemon();

    let refusals = [
        (Method::POST, servers(""), "admin.servers.create"),
        (
            Method::POST,
            server_path(&f.server, "/suspend"),
            "admin.servers.suspend",
        ),
        (
            Method::POST,
            server_path(&f.server, "/unsuspend"),
            "admin.servers.unsuspend",
        ),
        (Method::PATCH, server_path(&f.server, ""), "admin.servers.update"),
        (
            Method::PATCH,
            server_path(&f.server, "/startup"),
            "admin.servers.startup",
        ),
        (
            Method::POST,
            server_path(&f.server, "/reinstall"),
            "admin.servers.reinstall",
        ),
        (
            Method::GET,
            server_path(&f.server, "/install-log"),
            "admin.servers.install_log",
        ),
        (
            Method::POST,
            server_path(&f.server, "/transfer"),
            "admin.servers.transfer",
        ),
        (
            Method::POST,
            server_path(&f.server, "/transfer/cancel"),
            "admin.servers.transfer",
        ),
        (Method::DELETE, server_path(&f.server, ""), "admin.servers.delete"),
        (Method::DELETE, servers("/bulk"), "admin.servers.delete"),
        (
            Method::POST,
            server_path(&f.server, "/allocations"),
            "admin.servers.update",
        ),
        (
            Method::PATCH,
            server_path(&f.server, "/allocations/primary"),
            "admin.servers.update",
        ),
    ];
    for (method, uri, permission) in refusals {
        app.request(method, uri)
            .token(&read_only)
            .json(json!({}))
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.code", "AuthorizationException")
            .assert_json_path("errors.0.detail", key_lacks(permission));
    }
    let (_, nodes_only) = application_key(&admin, &["admin.nodes.read"]).await?;
    app.get(servers("")).token(&nodes_only).await.assert_forbidden();
    app.get(server_path(&f.server, "/allocations"))
        .token(&nodes_only)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.servers.read"));

    // A Client key, even of an admin, and an owner who isn't an admin any more.
    let client_token = issue(&admin, &["*"], None).await?;
    app.get(servers("")).token(&client_token).await.assert_forbidden();
    let (_, owner_token) = application_key(&admin, &["*"]).await?;
    let mut demoted = admin.clone();
    update!(demoted { is_admin: false }).await?;
    app.delete(server_path(&f.server, ""))
        .token(&owner_token)
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "Application API keys require an active administrator account.",
        );
    app.post(server_path(&f.server, "/transfer"))
        .await
        .assert_unauthorized();

    assert!(Server::find(f.server.id).await?.is_some());
    http.assert_nothing_sent();

    Ok(())
}

// ---------------------------------------------------------------- provisioning

fn create_body(f: &Fixture, owner: &User, allocation: &Allocation) -> Value {
    json!({
        "name": "fra-paper-01",
        "user_id": owner.id,
        "node_id": f.node.id,
        "cargo_id": f.cargo.id,
        "allocation_id": allocation.id,
        "memory_mib": 2048,
        "cpu_limit": 200,
        "disk_mib": 10240,
    })
}

#[laravel::test]
async fn servers_are_created_on_online_nodes_and_pushed(app: Application) -> laravel::Result<()> {
    let f = online_fixture().await?;
    let (_, token) = full_key().await?;
    let customer = user().await?;
    let allocation = free_allocation(&f, 25600).await?;
    let http = fake_daemon().with(SYNC_URL, ok());

    let mut body = create_body(&f, &customer, &allocation);
    body["docker_image"] = json!("ghcr.io/java:17");
    let response = app.post(servers("")).token(&token).json(body).await;
    response
        .assert_created()
        .assert_json_path("object", "server")
        .assert_json_path("attributes.name", "fra-paper-01")
        .assert_json_path("attributes.status", "installing")
        .assert_json_path("attributes.backup_limit", 0)
        .assert_json_path("attributes.database_limit", 0)
        .assert_json_path("attributes.docker_image", "ghcr.io/java:17")
        .assert_json_path("attributes.allocation.id", allocation.id)
        .assert_json_path("attributes.user.id", customer.id)
        .assert_json_path("attributes.node.online", true)
        .assert_json_path("attributes.cargo.id", f.cargo.id)
        .assert_json_path("meta.daemon_synced", true);
    let id = response.json()["attributes"]["id"].as_i64().unwrap();
    assert_eq!(Allocation::find_or_fail(allocation.id).await?.server_id, Some(id));
    http.assert_sent(|request| {
        request.url().ends_with("/api/daemon/servers/sync")
            && request.has_header("authorization", &format!("Bearer {DAEMON_TOKEN}"))
            && request.data()["server"]["id"] == id
    });

    // skyportd refuses: still created, not synced.
    let _http = fake_daemon().with(SYNC_URL, 500);
    let second = free_allocation(&f, 25601).await?;
    app.post(servers(""))
        .token(&token)
        .json(create_body(&f, &customer, &second))
        .await
        .assert_created()
        .assert_json_path("meta.daemon_synced", false);

    Ok(())
}

#[laravel::test]
async fn server_creation_is_validated(app: Application) -> laravel::Result<()> {
    let f = online_fixture().await?;
    let (_, token) = full_key().await?;
    let customer = user().await?;
    let http = fake_daemon();

    let response = app.post(servers("")).token(&token).json(json!({})).await;
    response.assert_unprocessable();
    assert_eq!(
        error_fields(&response.json()),
        [
            "name",
            "user_id",
            "node_id",
            "cargo_id",
            "allocation_id",
            "memory_mib",
            "cpu_limit",
            "disk_mib"
        ]
    );
    response.assert_json_path("errors.0.detail", "Please enter a server name.");

    let mut body = create_body(&f, &customer, &f.allocation);
    body["user_id"] = json!(999999);
    body["memory_mib"] = json!(0);
    app.post(servers(""))
        .token(&token)
        .json(body)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "Please choose a valid user.")
        .assert_json_path("errors.1.detail", "The memory limit must be at least 1 MiB.");

    let free = free_allocation(&f, 25602).await?;
    let mut body = create_body(&f, &customer, &free);
    body["docker_image"] = json!("evil/image:latest");
    app.post(servers(""))
        .token(&token)
        .json(body)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "docker_image")
        .assert_json_path("errors.0.detail", "Please choose a valid Docker image for this cargo.");

    // The allocation is the fixture server's primary.
    app.post(servers(""))
        .token(&token)
        .json(create_body(&f, &customer, &f.allocation))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.code", "HttpException")
        .assert_json_path(
            "errors.0.detail",
            "The selected allocation is already assigned to another server.",
        );

    let mut node = f.node.clone();
    update!(node {
        last_seen_at: Some(laravel::now().timestamp() - 600.seconds())
    })
    .await?;
    app.post(servers(""))
        .token(&token)
        .json(create_body(&f, &customer, &free))
        .await
        .assert_unprocessable()
        .assert_json_path(
            "errors.0.detail",
            "The selected node is not online. Servers can only be created on nodes that are currently connected.",
        );
    assert_eq!(Server::query().count().await?, 1);
    http.assert_nothing_sent();

    Ok(())
}

// ---------------------------------------------------------------- changes

fn update_body(f: &Fixture, owner: &User) -> Value {
    json!({
        "name": "Renamed",
        "user_id": owner.id,
        "node_id": f.node.id,
        "cargo_id": f.cargo.id,
        "allocation_id": f.allocation.id,
        "memory_mib": 4096,
        "cpu_limit": 100,
        "disk_mib": 20480,
        "backup_limit": 2,
    })
}

#[laravel::test]
async fn servers_are_updated_and_a_new_owner_revokes_the_subusers(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (admin, token) = full_key().await?;
    let http = fake_daemon().with(SYNC_URL, ok());
    subuser(&f, &["control.console"]).await?;

    app.patch(server_path(&f.server, ""))
        .token(&token)
        .json(update_body(&f, &f.owner))
        .await
        .assert_ok()
        .assert_json_path("attributes.name", "Renamed")
        .assert_json_path("attributes.memory_mib", 4096)
        .assert_json_path("attributes.backup_limit", 2)
        .assert_json_path("attributes.allocation.id", f.allocation.id)
        .assert_json_path("attributes.user.id", f.owner.id)
        .assert_json_path("meta.daemon_synced", true);
    assert_eq!(ServerUser::query().count().await?, 1);
    http.assert_sent(|request| is_sync_of(request, &f.server));

    let new_owner = user().await?;
    app.patch(server_path(&f.server, ""))
        .token(&token)
        .json(update_body(&f, &new_owner))
        .await
        .assert_ok()
        .assert_json_path("attributes.user_id", new_owner.id);
    assert_eq!(ServerUser::query().count().await?, 0);
    let activity = UserActivity::query()
        .filter(UserActivity::route_name.eq("api.v1.application.servers.update"))
        .filter(UserActivity::user_id.eq(admin.id))
        .order_by(UserActivity::id.desc())
        .first()
        .await?
        .expect("the update is logged");
    let context = activity.context.unwrap_or_default();
    assert_eq!(context["revoked_subusers_count"], 1, "{context}");
    assert_eq!(context["server_name"], "Renamed");

    let mut body = update_body(&f, &f.owner);
    body["node_id"] = json!(f.node.id + 1000);
    body["cargo_id"] = json!(f.cargo.id + 1000);
    let response = app.patch(server_path(&f.server, "")).token(&token).json(body).await;
    response
        .assert_unprocessable()
        .assert_json_path(
            "errors.0.detail",
            "The node cannot be changed after the server is created.",
        )
        .assert_json_path(
            "errors.1.detail",
            "The cargo cannot be changed after the server is created.",
        );
    assert_eq!(error_fields(&response.json()), ["node_id", "cargo_id"]);

    app.patch(server_path(&f.server, ""))
        .token(&token)
        .json(json!({}))
        .await
        .assert_unprocessable();
    app.patch(servers("/999999"))
        .token(&token)
        .json(update_body(&f, &f.owner))
        .await
        .assert_not_found();

    Ok(())
}

async fn cargo_with_jar_variable(f: &Fixture) -> laravel::Result<Cargo> {
    let mut cargo = f.cargo.clone();
    update!(cargo {
        variables: Some(json!([{
            "name": "Server Jar File",
            "env_variable": "SERVER_JARFILE",
            "default_value": "server.jar",
            "rules": r"required|regex:/^([\w._-]+)(\.jar|\.zip)$/",
        }]))
    })
    .await?;
    Ok(cargo)
}

#[laravel::test]
async fn startup_overrides_and_variables_are_updated(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    cargo_with_jar_variable(&f).await?;
    let (_, token) = full_key().await?;
    let http = fake_daemon().with(SYNC_URL, ok());

    app.patch(server_path(&f.server, "/startup"))
        .token(&token)
        .json(json!({ "startup_command": "java -Xms1G -jar server.jar" }))
        .await
        .assert_ok()
        .assert_json_path("attributes.startup_command_override", Value::Null)
        .assert_json_path("meta.daemon_synced", true);

    app.patch(server_path(&f.server, "/startup"))
        .token(&token)
        .json(json!({
            "startup_command_override": "java -jar custom.jar",
            "docker_image_override": "ghcr.io/java:17",
            "variables": { "SERVER_JARFILE": "custom.jar" },
        }))
        .await
        .assert_ok()
        .assert_json_path("attributes.startup_command_override", "java -jar custom.jar")
        .assert_json_path("attributes.docker_image_override", "ghcr.io/java:17")
        .assert_json_path("attributes.variables.SERVER_JARFILE", "custom.jar")
        .assert_json_path("attributes.cargo.id", f.cargo.id);
    let stored = Server::find_or_fail(f.server.id).await?;
    assert_eq!(stored.variables, Some(json!({ "SERVER_JARFILE": "custom.jar" })));
    http.assert_sent(|request| is_sync_of(request, &f.server));

    app.patch(server_path(&f.server, "/startup"))
        .token(&token)
        .json(json!({ "variables": { "SERVER_JARFILE": "not a jar" } }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "variables.SERVER_JARFILE");
    app.patch(server_path(&f.server, "/startup"))
        .token(&token)
        .json(json!({ "startup_command_override": "x".repeat(1001) }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "startup_command_override");

    Ok(())
}

#[laravel::test]
async fn suspension_is_scoped_to_one_server_and_retries_reach_the_daemon(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (admin, token) = full_key().await?;
    let (_, limited) = application_key(&admin, &["admin.servers.suspend"]).await?;
    let power = server_url(&f, "/power");
    let path = server_path(&f.server, "/suspend");
    let restore = server_path(&f.server, "/unsuspend");
    let http = fake_daemon().with(SYNC_URL, ok()).with(&power, ok());

    app.post(&path).await.assert_unauthorized();
    app.post(servers("/999999/suspend"))
        .token(&token)
        .await
        .assert_not_found();
    app.post(&path)
        .token(&limited)
        .await
        .assert_ok()
        .assert_json_path("attributes.id", f.server.id)
        .assert_json_path("attributes.suspended", true)
        .assert_json_missing_path("attributes.variables")
        .assert_json_path("meta.daemon_synced", true)
        .assert_json_path("meta.changed", true);
    http.assert_sent(|req| is_sync_of(req, &f.server) && req.data()["server"]["suspended"] == true);
    http.assert_sent(|req| req.url().ends_with(&power) && req.data()["signal"] == "kill");
    app.post(&restore).token(&limited).await.assert_forbidden();
    let stored = Server::find_or_fail(f.server.id).await?;
    assert!(stored.is_suspended());
    assert!(!User::find_or_fail(f.owner.id).await?.is_suspended());
    app.get(servers(""))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("data.0.attributes.suspended", true);
    app.get(server_path(&f.server, ""))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.suspended", true)
        .assert_json_path("attributes.status", f.server.status.as_str());

    app.post(&path)
        .token(&limited)
        .await
        .assert_ok()
        .assert_json_path("meta.changed", false);
    assert_eq!(
        Server::find_or_fail(f.server.id).await?.suspended_at,
        stored.suspended_at
    );
    http.assert_sent_count(4);
    for changed in [true, false] {
        app.post(&restore)
            .token(&token)
            .await
            .assert_ok()
            .assert_json_path("attributes.suspended", false)
            .assert_json_path("meta.changed", changed);
    }
    http.assert_sent_count(6);
    http.assert_sent(|req| is_sync_of(req, &f.server) && req.data()["server"]["suspended"] == false);
    assert!(!Server::find_or_fail(f.server.id).await?.is_suspended());
    let events = ServerEvent::query()
        .filter(ServerEvent::server_id.eq(f.server.id))
        .order_by(ServerEvent::id.asc())
        .get()
        .await?;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].kind, "suspended");
    assert_eq!(events[0].user_id, Some(admin.id));
    assert_eq!(events[1].kind, "unsuspended");
    Ok(())
}

#[laravel::test]
async fn suspension_reports_daemon_failures_and_can_be_retried(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (_, token) = full_key().await?;
    let power = server_url(&f, "/power");
    let path = server_path(&f.server, "/suspend");
    let _http = fake_daemon().with(SYNC_URL, ok()).with(&power, 500);
    app.post(&path)
        .token(&token)
        .await
        .assert_status(502)
        .assert_json_path("errors.0.code", "DaemonSuspensionError");
    assert!(Server::find_or_fail(f.server.id).await?.is_suspended());
    let _http = fake_daemon().with(SYNC_URL, 500).with(&power, ok());
    app.post(&path).token(&token).await.assert_status(502);
    let http = fake_daemon().with(SYNC_URL, ok()).with(&power, ok());
    app.post(&path)
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("meta.changed", false);
    http.assert_sent_count(2);
    Ok(())
}

#[laravel::test]
async fn reinstalls_go_to_skyportd(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (_, token) = full_key().await?;
    let http = fake_daemon().with(&server_url(&f, "/power"), ok());

    app.post(server_path(&f.server, "/reinstall"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "server")
        .assert_json_path("attributes.id", f.server.id)
        .assert_json_missing_path("attributes.node");
    http.assert_sent(|request| {
        request
            .url()
            .ends_with(&format!("/api/daemon/servers/{}/power", f.server.id))
            && request.data()["signal"] == "reinstall"
            && request.data()["protocol_version"] == 3
            && request.data()["uuid"] == NODE_UUID
    });

    let _http = fake_daemon().with(
        &server_url(&f, "/power"),
        client::response()
            .status(409)
            .json(json!({ "message": "Server is busy." })),
    );
    app.post(server_path(&f.server, "/reinstall"))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.code", "DaemonReinstallError")
        .assert_json_path("errors.0.detail", "Server is busy.");

    let mut transferring = f.server.clone();
    update!(transferring { status: "transferring" }).await?;
    let http = fake_daemon();
    app.post(server_path(&f.server, "/reinstall"))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path(
            "errors.0.detail",
            "This server is being transferred to another node. Power actions are unavailable until the transfer completes.",
        );
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn the_install_log_is_downloaded_from_skyportd(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (_, token) = full_key().await?;
    let http = fake_daemon().with(
        &server_url(&f, "/install-log*"),
        client::response().body("[install] ready\n"),
    );

    let response = app.get(server_path(&f.server, "/install-log")).token(&token).await;
    response
        .assert_ok()
        .assert_header("content-type", "text/plain; charset=utf-8")
        .assert_header("x-content-type-options", "nosniff")
        .assert_header(
            "content-disposition",
            &format!("attachment; filename=server-{}-install.log", f.server.id),
        )
        .assert_see("[install] ready");
    http.assert_sent(|request| request.method() == Method::GET && request.url().contains(&format!("uuid={NODE_UUID}")));

    let _http = fake_daemon().with(&server_url(&f, "/install-log*"), 404);
    app.get(server_path(&f.server, "/install-log"))
        .token(&token)
        .await
        .assert_status(502)
        .assert_json_path("errors.0.code", "InstallLogUnavailable")
        .assert_json_path(
            "errors.0.detail",
            "skyportd could not provide the install log for this server.",
        );

    Ok(())
}

// ---------------------------------------------------------------- deletion

#[laravel::test(app = with_fake_provisioner)]
async fn servers_are_deleted_from_skyportd_and_the_panel(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (_, token) = full_key().await?;
    let http = fake_daemon().with(&any_server_url(), ok());

    app.delete(server_path(&f.server, ""))
        .token(&token)
        .await
        .assert_no_content();
    assert!(Server::find(f.server.id).await?.is_none());
    assert_eq!(Allocation::find_or_fail(f.allocation.id).await?.server_id, None);
    http.assert_sent(|request| {
        request.method() == Method::DELETE && request.url().ends_with(&format!("/api/daemon/servers/{}", f.server.id))
    });

    // skyportd can't be reached: deleted anyway, and the response says so.
    let other = sibling(&f, "Beta", 25590).await?;
    let _http = fake_daemon().with(&any_server_url(), 500);
    app.delete(server_path(&other, ""))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "server_deletion")
        .assert_json_path("attributes.deleted", true)
        .assert_json_path("attributes.daemon_deleted", false)
        .assert_json_path("attributes.database_cleanup_failures", 0);
    assert!(Server::find(other.id).await?.is_none());
    app.delete(server_path(&other, ""))
        .token(&token)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test(app = with_fake_provisioner)]
async fn servers_are_deleted_in_bulk(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (_, token) = full_key().await?;
    let beta = sibling(&f, "Beta", 25591).await?;
    let gamma = sibling(&f, "Gamma", 25592).await?;
    let http = fake_daemon().with(&any_server_url(), ok());

    app.delete(servers("/bulk"))
        .token(&token)
        .json(json!({ "ids": [f.server.id, beta.id, beta.id] }))
        .await
        .assert_ok()
        .assert_json_path("object", "bulk_server_deletion")
        .assert_json_path("attributes.deleted_count", 2)
        .assert_json_path("attributes.remote_failures", 0)
        .assert_json_path("attributes.database_cleanup_failures", 0);
    http.assert_sent_count(2);
    assert_eq!(Server::query().count().await?, 1);

    let _http = fake_daemon().with(&any_server_url(), 500);
    app.delete(servers("/bulk"))
        .token(&token)
        .json(json!({ "ids": [gamma.id] }))
        .await
        .assert_ok()
        .assert_json_path("attributes.remote_failures", 1);

    for (body, field) in [
        (json!({}), "ids"),
        (json!({ "ids": [] }), "ids"),
        (json!({ "ids": [999999] }), "ids.0"),
    ] {
        app.delete(servers("/bulk"))
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.source.field", field);
    }

    Ok(())
}

// ---------------------------------------------------------------- allocations

#[laravel::test]
async fn server_extra_allocations_are_managed(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let mut server = f.server.clone();
    update!(server {
        allocation_limit: Some(0)
    })
    .await?;
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.servers.read", "admin.servers.update"]).await?;
    let extra1 = free_allocation(&f, 25566).await?;
    let extra2 = free_allocation(&f, 25567).await?;
    let foreign = foreign_fixture().await?;
    let foreign_allocation = create!(Allocation::factory() { node: &foreign.node, port: 25568_i64 }).await?;
    let http = fake_daemon().with(SYNC_URL, ok());

    app.get(server_path(&server, "/allocations"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.port", 25565)
        .assert_json_path("data.0.attributes.is_primary", true)
        .assert_json_path("meta.allocation_limit", 0)
        .assert_json_path("meta.effective_allocation_limit", 0)
        .assert_json_path("meta.extra_allocations_count", 0)
        .assert_json_path("meta.pagination.mode", "collection");

    app.post(server_path(&server, "/allocations"))
        .token(&token)
        .json(json!({ "allocation_id": extra1.id }))
        .await
        .assert_created()
        .assert_json_path("attributes.id", extra1.id)
        .assert_json_path("attributes.server_id", server.id)
        .assert_json_path("attributes.is_primary", false)
        .assert_json_path("meta.daemon_synced", true);
    http.assert_sent(|request| is_sync_of(request, &server));

    // The node's remaining free allocation.
    app.post(server_path(&server, "/allocations"))
        .token(&token)
        .await
        .assert_created()
        .assert_json_path("attributes.id", extra2.id);
    app.post(server_path(&server, "/allocations"))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "allocation")
        .assert_json_path(
            "errors.0.detail",
            "No available allocations on this node. Add more allocations to the node first.",
        );
    app.post(server_path(&server, "/allocations"))
        .token(&token)
        .json(json!({ "allocation_id": foreign_allocation.id }))
        .await
        .assert_unprocessable()
        .assert_json_path(
            "errors.0.detail",
            "The selected allocation does not belong to the server node.",
        );
    app.post(server_path(&server, "/allocations"))
        .token(&token)
        .json(json!({ "allocation_id": 999999 }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "allocation_id")
        .assert_json_path("errors.0.detail", "The selected allocation is invalid.");

    app.get(server_path(&server, "?include=allocations"))
        .token(&token)
        .await
        .assert_json_count_at("attributes.allocations", 3);
    app.get(server_path(&server, "/allocations"))
        .token(&token)
        .await
        .assert_json_count_at("data", 3)
        .assert_json_path("meta.extra_allocations_count", 2);

    app.patch(server_path(&server, "/allocations/primary"))
        .token(&token)
        .json(json!({ "allocation_id": extra1.id }))
        .await
        .assert_ok()
        .assert_json_path("attributes.id", extra1.id)
        .assert_json_path("attributes.is_primary", true)
        .assert_json_path("meta.daemon_synced", true)
        .assert_json_path("meta.unchanged", false);
    assert_eq!(Server::find_or_fail(server.id).await?.allocation_id, Some(extra1.id));
    app.patch(server_path(&server, "/allocations/primary"))
        .token(&token)
        .json(json!({ "allocation_id": extra1.id }))
        .await
        .assert_ok()
        .assert_json_path("meta.unchanged", true);

    app.patch(server_path(&server, "/allocations/primary"))
        .token(&token)
        .json(json!({ "allocation_id": foreign_allocation.id }))
        .await
        .assert_not_found()
        .assert_json_path("errors.0.detail", "The requested allocation could not be found.");
    app.patch(server_path(&server, "/allocations/primary"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "Please select an allocation.");
    app.delete(server_path(&server, &format!("/allocations/{}", foreign_allocation.id)))
        .token(&token)
        .await
        .assert_not_found();
    app.delete(server_path(&server, "/allocations/999999"))
        .token(&token)
        .await
        .assert_not_found();

    // The primary stays.
    app.delete(server_path(&server, &format!("/allocations/{}", extra1.id)))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "The primary allocation cannot be deleted.");
    app.delete(server_path(&server, &format!("/allocations/{}", extra2.id)))
        .token(&token)
        .await
        .assert_no_content();
    assert_eq!(Allocation::find_or_fail(extra2.id).await?.server_id, None);

    let (_, read_only) = application_key(&admin, &["admin.servers.read"]).await?;
    app.post(server_path(&server, "/allocations"))
        .token(&read_only)
        .json(json!({}))
        .await
        .assert_forbidden();
    app.delete(server_path(&server, &format!("/allocations/{}", f.allocation.id)))
        .token(&read_only)
        .await
        .assert_forbidden();

    Ok(())
}

// ---------------------------------------------------------------- transfers

const TARGET_FQDN: &str = "dst.example.test";

/// An online target node with a callback token and a free allocation.
async fn target(f: &Fixture) -> laravel::Result<(Node, Allocation)> {
    let node = create!(Node::factory() {
        location_id: f.node.location_id,
        fqdn: TARGET_FQDN,
        daemon_port: 2800_i64,
        daemon_uuid: Some("550e8400-e29b-41d4-a716-446655440502".to_owned()),
        status: "online",
        last_seen_at: Some(laravel::now().timestamp()),
    })
    .await?;
    create!(NodeCredential::factory() {
        node: &node,
        daemon_callback_token: Some("dst-callback-token"),
    })
    .await?;
    let allocation = create!(Allocation::factory() { node: &node }).await?;
    Ok((node, allocation))
}

#[laravel::test]
async fn transfers_are_started_with_202_and_the_transfer(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (target_node, target_allocation) = target(&f).await?;
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.servers.transfer"]).await?;
    let http = fake_daemon().with(&server_url(&f, "/transfer"), ok());

    let response = app
        .post(server_path(&f.server, "/transfer"))
        .token(&token)
        .json(json!({ "target_node_id": target_node.id, "target_allocation_id": target_allocation.id }))
        .await;
    response.assert_status(202);
    let transfer = ServerTransfer::query()
        .filter(ServerTransfer::server_id.eq(f.server.id))
        .first()
        .await?
        .expect("a transfer");
    assert_eq!(
        response.json(),
        json!({
            "object": "server_transfer",
            "attributes": {
                "id": transfer.id,
                "server_id": f.server.id,
                "source_node_id": f.node.id,
                "target_node_id": target_node.id,
                "target_allocation_id": target_allocation.id,
                "status": "archiving",
                "progress": 0,
            },
        })
    );
    assert_eq!(Server::find_or_fail(f.server.id).await?.status, "transferring");
    http.assert_sent(|request| {
        request.url() == format!("https://{NODE_FQDN}:2800/api/daemon/servers/{}/transfer", f.server.id)
            && request.has_header("authorization", &format!("Bearer {DAEMON_TOKEN}"))
            && request.data()["action"] == "archive"
            && request.data()["transfer_id"] == transfer.id
    });
    http.assert_not_sent(|request| request.url().contains(TARGET_FQDN));

    Ok(())
}

#[laravel::test]
async fn transfer_requests_are_validated_and_refused(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (target_node, target_allocation) = target(&f).await?;
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.servers.transfer"]).await?;
    let http = fake_daemon();

    let response = app
        .post(server_path(&f.server, "/transfer"))
        .token(&token)
        .json(json!({}))
        .await;
    response.assert_unprocessable();
    assert_eq!(
        error_fields(&response.json()),
        ["target_node_id", "target_allocation_id"]
    );
    let response = app
        .post(server_path(&f.server, "/transfer"))
        .token(&token)
        .json(json!({ "target_node_id": 999999, "target_allocation_id": 999999 }))
        .await;
    assert_eq!(
        error_fields(&response.json()),
        ["target_node_id", "target_allocation_id"]
    );

    app.post(server_path(&f.server, "/transfer"))
        .token(&token)
        .json(json!({ "target_node_id": f.node.id, "target_allocation_id": target_allocation.id }))
        .await
        .assert_unprocessable()
        .assert_json_path("message", "The target node must be different from the current node.");

    // Another server's transfer has reserved the allocation.
    let other = sibling(&f, "Beta", 25593).await?;
    let reservation = create!(ServerTransfer::factory() {
        server: &other,
        source_node_id: f.node.id,
        target_node: &target_node,
        target_allocation: &target_allocation,
        status: "extracting",
    })
    .await?;
    app.post(server_path(&f.server, "/transfer"))
        .token(&token)
        .json(json!({ "target_node_id": target_node.id, "target_allocation_id": target_allocation.id }))
        .await
        .assert_unprocessable()
        .assert_json_path(
            "message",
            "The selected allocation is reserved for an in-progress server transfer.",
        );
    reservation.delete().await?;

    let mut offline = target_node.clone();
    update!(offline {
        status: "offline",
        last_seen_at: Some(laravel::now().timestamp() - 600.seconds())
    })
    .await?;
    app.post(server_path(&f.server, "/transfer"))
        .token(&token)
        .json(json!({ "target_node_id": target_node.id, "target_allocation_id": target_allocation.id }))
        .await
        .assert_unprocessable()
        .assert_json_path("message", "The target node is not online.");

    assert!(
        !ServerTransfer::query()
            .filter(ServerTransfer::server_id.eq(f.server.id))
            .exists()
            .await?
    );
    assert_eq!(Server::find_or_fail(f.server.id).await?.status, "offline");
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn transfers_are_cancelled_only_while_active(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (target_node, target_allocation) = target(&f).await?;
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.servers.transfer"]).await?;
    let http = fake_daemon()
        .with(&server_url(&f, "/transfer"), ok())
        .with(&format!("{TARGET_FQDN}:2800/api/daemon/servers/*"), ok());

    app.post(server_path(&f.server, "/transfer/cancel"))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.code", "NoActiveTransfer")
        .assert_json_path("errors.0.detail", "No active transfer found.");

    let completed = create!(ServerTransfer::factory() {
        server: &f.server,
        source_node_id: f.node.id,
        target_node: &target_node,
        target_allocation: &target_allocation,
        status: "completed",
    })
    .await?;
    app.post(server_path(&f.server, "/transfer/cancel"))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.code", "NoActiveTransfer");
    completed.delete().await?;

    let mut server = f.server.clone();
    update!(server { status: "transferring" }).await?;
    let active = create!(ServerTransfer::factory() {
        server: &f.server,
        source_node_id: f.node.id,
        target_node: &target_node,
        target_allocation: &target_allocation,
        status: "archiving",
    })
    .await?;
    let response = app.post(server_path(&f.server, "/transfer/cancel")).token(&token).await;
    response.assert_ok();
    assert_eq!(
        response.json(),
        json!({ "object": "server_transfer", "attributes": { "id": active.id, "status": "cancelled" } })
    );
    assert_eq!(ServerTransfer::find_or_fail(active.id).await?.status, "cancelled");
    assert_eq!(Server::find_or_fail(f.server.id).await?.status, "offline");
    http.assert_sent_count(2);
    http.assert_sent(|request| request.url().contains(TARGET_FQDN) && request.data()["action"] == "cancel");

    Ok(())
}
