//! Port of `tests/Feature/Admin/ServersTest.php` and the admin server parts of
//! `NodeFqdnSecurityTest.php`. Starting and cancelling transfers from the admin area is tested in
//! `admin_server_transfer_test.rs`.

use app::models::{Allocation, Cargo, Interconnect, Node, Server, ServerEvent, ServerTransfer, ServerUser, User};
use app::testing::{DAEMON_TOKEN, admin, daemon_url, enrolled_node, fake_daemon, user};
use laravel::http::Method;
use laravel::http::client;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const DAEMON_UUID: &str = "11111111-2222-3333-4444-555555555555";

/// An enrolled node that checked in just now.
async fn online_node() -> laravel::Result<Node> {
    let mut node = enrolled_node().await?;
    update!(node {
        status: "online",
        last_seen_at: Some(laravel::now().timestamp())
    })
    .await?;
    Ok(node)
}

async fn allocation_on(node: &Node) -> laravel::Result<Allocation> {
    let node_id = node.id;
    Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id))
        .create()
        .await
}

/// A server on `node` holding a fresh primary allocation.
async fn server_on(node: &Node) -> laravel::Result<(Server, Allocation)> {
    let mut allocation = allocation_on(node).await?;
    let (node_id, allocation_id) = (node.id, allocation.id);
    let server = Server::factory()
        .state(move |server, _| server.node_id(node_id).allocation_id(Some(allocation_id)))
        .create()
        .await?;
    update!(allocation {
        server_id: Some(server.id)
    })
    .await?;

    Ok((server, allocation))
}

async fn cargo_with_variables() -> laravel::Result<Cargo> {
    Cargo::factory()
        .state(|cargo, _| {
            cargo
                .docker_images(Some(
                    json!({ "Java 21": "example/java:21", "Java 17": "example/java:17" }),
                ))
                .variables(Some(json!([
                    {
                        "name": "Server Jar File",
                        "env_variable": "SERVER_JARFILE",
                        "default_value": "server.jar",
                        "rules": r"required|regex:/^([\w._-]+)(\.jar|\.zip)$/",
                    },
                    {
                        "name": "Minecraft Version",
                        "env_variable": "MINECRAFT_VERSION",
                        "default_value": "latest",
                        "rules": "nullable|string|max:32",
                    },
                ])))
        })
        .create()
        .await
}

fn server_form(owner: &User, node: &Node, cargo: &Cargo, allocation: &Allocation) -> Value {
    json!({
        "name": "Paper Survival",
        "user_id": owner.id,
        "node_id": node.id,
        "cargo_id": cargo.id,
        "allocation_id": allocation.id,
        "memory_mib": 4096,
        "cpu_limit": 200,
        "disk_mib": 20480,
        "backup_limit": 2,
        "database_limit": 4,
    })
}

fn update_form(server: &Server, allocation_id: i64) -> Value {
    json!({
        "name": "Updated Server",
        "user_id": server.user_id,
        "node_id": server.node_id,
        "cargo_id": server.cargo_id,
        "allocation_id": allocation_id,
        "memory_mib": 8192,
        "cpu_limit": 400,
        "disk_mib": 40960,
        "backup_limit": 5,
    })
}

#[laravel::test]
async fn non_admins_can_not_reach_servers(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let user = user().await?;
    let node = enrolled_node().await?;
    let (server, allocation) = server_on(&node).await?;
    let path = format!("/admin/servers/{}", server.id);

    app.get("/admin/servers").acting_as(&user).await.assert_forbidden();
    app.get(format!("{path}/install-log"))
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.get(format!("{path}/transfer"))
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.post(format!("{path}/reinstall"))
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.post("/admin/servers")
        .acting_as(&user)
        .json(json!({}))
        .await
        .assert_forbidden();
    app.patch(&path)
        .acting_as(&user)
        .json(json!({}))
        .await
        .assert_forbidden();
    app.patch(format!("{path}/startup"))
        .acting_as(&user)
        .json(json!({}))
        .await
        .assert_forbidden();
    app.post(format!("{path}/allocations"))
        .acting_as(&user)
        .json(json!({}))
        .await
        .assert_forbidden();
    app.patch(format!("{path}/allocations/primary"))
        .acting_as(&user)
        .json(json!({ "allocation_id": allocation.id }))
        .await
        .assert_forbidden();
    app.delete(format!("{path}/allocations/{}", allocation.id))
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.delete(&path).acting_as(&user).await.assert_forbidden();
    app.delete("/admin/servers/bulk-destroy")
        .acting_as(&user)
        .json(json!({ "ids": [server.id] }))
        .await
        .assert_forbidden();

    assert!(Server::find(server.id).await?.is_some());
    http.assert_sent_count(0);

    Ok(())
}

#[laravel::test]
async fn admins_see_search_and_page_through_servers(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let (server, primary) = server_on(&node).await?;
    let (server_id, node_id) = (server.id, node.id);
    let extra = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).server_id(Some(server_id)).port(1))
        .create()
        .await?;
    let free = allocation_on(&node).await?;

    let page = app.get("/admin/servers").acting_as(&admin).await;
    page.assert_ok()
        .assert_inertia()
        .component("admin/servers")
        .has_count("servers.data", 1)
        .equals("servers.data.0.id", server.id)
        .equals("servers.data.0.allocation.id", primary.id)
        .has_count("servers.data.0.allocations", 2)
        .equals("servers.data.0.allocations.0.id", primary.id)
        .equals("servers.data.0.allocations.0.is_primary", true)
        .equals("servers.data.0.allocations.1.id", extra.id)
        .equals("servers.data.0.transfer", Value::Null)
        .equals("servers.data.0.variables", json!({}))
        .has_count("users", 2)
        .has_count("nodes", 1)
        .has_count("cargo", 1)
        .has_count("allocations", 3)
        .has("filters");
    let options = page.assert_inertia().prop("allocations").cloned().unwrap_or_default();
    let option = |id: i64| {
        options
            .as_array()
            .and_then(|items| items.iter().find(|item| item["id"] == id))
            .cloned()
    };
    assert_eq!(
        option(extra.id).map(|item| item["server_id"].clone()),
        Some(json!(server.id))
    );
    assert_eq!(option(free.id).map(|item| item["server_id"].clone()), Some(Value::Null));

    let owner = User::find_or_fail(server.user_id).await?;
    for search in [server.name.as_str(), owner.email.as_str(), node.name.as_str()] {
        app.get(format!("/admin/servers?search={}", search.replace(' ', "%20")))
            .acting_as(&admin)
            .await
            .assert_inertia()
            .has_count("servers.data", 1);
    }
    app.get("/admin/servers?search=nothing-matches")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("servers.data", 0);

    // A server whose primary allocation is gone still renders.
    let mut lost = Server::find_or_fail(server.id).await?;
    update!(lost { allocation_id: None }).await?;
    app.get("/admin/servers")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("servers.data.0.allocation", Value::Null);

    for _ in 0..10 {
        Server::factory().create().await?;
    }
    app.get("/admin/servers?page=2")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("servers.current_page", 2)
        .equals("servers.total", 11)
        .has_count("servers.data", 1);

    Ok(())
}

#[laravel::test]
async fn admins_create_servers_and_push_them_to_skyportd(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let owner = user().await?;
    let node = online_node().await?;
    let cargo = Cargo::factory().create().await?;
    let allocation = allocation_on(&node).await?;
    let http = http.with(&daemon_url(&node, "/api/daemon/servers/sync"), json!({ "ok": true }));

    app.post("/admin/servers")
        .acting_as(&admin)
        .json(server_form(&owner, &node, &cargo, &allocation))
        .await
        .assert_redirect()
        .assert_session_has("success", "Server created. skyportd saved the server state.");

    let server = Server::query()
        .filter(Server::name.eq("Paper Survival"))
        .first()
        .await?
        .expect("the server should exist");
    assert_eq!(server.user_id, owner.id);
    assert_eq!(server.allocation_id, Some(allocation.id));
    assert_eq!(server.backup_limit, 2);
    assert_eq!(server.database_limit, 4);
    assert_eq!(server.status, "installing");
    assert_eq!(
        Allocation::find_or_fail(allocation.id).await?.server_id,
        Some(server.id)
    );

    http.assert_sent(|request| {
        request.url().ends_with(&daemon_url(&node, "/api/daemon/servers/sync"))
            && request.has_header("authorization", &format!("Bearer {DAEMON_TOKEN}"))
            && request.data()["uuid"] == DAEMON_UUID
            && request.data()["server"]["id"] == server.id
            && request.data()["server"]["allocation"]["port"] == allocation.port
            && request.data()["server"]["cargo"]["startup_command"] == json!(cargo.startup_command)
    });

    Ok(())
}

#[laravel::test]
async fn server_creation_needs_a_free_allocation_on_an_online_node(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let owner = user().await?;
    let node = online_node().await?;
    let cargo = Cargo::factory().create().await?;
    let (holder, primary) = server_on(&node).await?;
    let (node_id, holder_id) = (node.id, holder.id);
    let extra = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).server_id(Some(holder_id)))
        .create()
        .await?;
    let mut legacy_primary = primary.clone();
    update!(legacy_primary { server_id: None }).await?;

    for taken in [&extra, &legacy_primary] {
        app.post("/admin/servers")
            .acting_as(&admin)
            .json(server_form(&owner, &node, &cargo, taken))
            .await
            .assert_status(422);
    }

    let other_node = Node::factory().create().await?;
    let elsewhere = allocation_on(&other_node).await?;
    app.post("/admin/servers")
        .acting_as(&admin)
        .json(server_form(&owner, &node, &cargo, &elsewhere))
        .await
        .assert_status(422);

    // Free allocation, but the node is offline.
    let offline = Node::factory().create().await?;
    let free = allocation_on(&offline).await?;
    app.post("/admin/servers")
        .acting_as(&admin)
        .json(server_form(&owner, &offline, &cargo, &free))
        .await
        .assert_status(422);

    assert_eq!(Server::query().count().await?, 1);
    http.assert_sent_count(0);

    Ok(())
}

#[laravel::test]
async fn admins_choose_the_docker_image_and_variables(app: Application) -> laravel::Result<()> {
    let _http = fake_daemon();
    let admin = admin().await?;
    let owner = user().await?;
    let node = online_node().await?;
    let cargo = cargo_with_variables().await?;
    let allocation = allocation_on(&node).await?;

    let mut invalid = server_form(&owner, &node, &cargo, &allocation);
    invalid["docker_image"] = json!("example/other:1");
    invalid["variables"] = json!({ "SERVER_JARFILE": "not a jar" });
    app.post("/admin/servers")
        .acting_as(&admin)
        .json(invalid)
        .await
        .assert_invalid(&["docker_image", "variables.SERVER_JARFILE"]);
    assert_eq!(Server::query().count().await?, 0);

    let mut form = server_form(&owner, &node, &cargo, &allocation);
    form["docker_image"] = json!("example/java:17");
    form["variables"] = json!({ "SERVER_JARFILE": "server.jar", "MINECRAFT_VERSION": "1.21.4", "UNKNOWN": "x" });
    app.post("/admin/servers")
        .acting_as(&admin)
        .from("/admin/servers")
        .json(form)
        .await
        .assert_redirect()
        .assert_session_has(
            "warning",
            "skyportd could not be updated automatically. This server will need to be synced later.",
        );

    let server = Server::query().first().await?.expect("the server should exist");
    assert_eq!(server.docker_image.as_deref(), Some("example/java:17"));
    assert_eq!(server.variables, Some(json!({ "MINECRAFT_VERSION": "1.21.4" })));

    let payload = app::services::server_configuration::payload(&server)
        .await?
        .expect("the server has a primary allocation");
    let resolved: Vec<(Value, Value)> = payload["cargo"]["variables"]
        .as_array()
        .map(|variables| {
            variables
                .iter()
                .map(|variable| (variable["env_variable"].clone(), variable["default_value"].clone()))
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(
        resolved,
        [
            (json!("SERVER_JARFILE"), json!("server.jar")),
            (json!("MINECRAFT_VERSION"), json!("1.21.4"))
        ]
    );

    Ok(())
}

#[laravel::test]
async fn admins_change_startup_settings_and_variables(app: Application) -> laravel::Result<()> {
    let _http = fake_daemon();
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let cargo = cargo_with_variables().await?;
    let (server, _) = server_on(&node).await?;
    let mut server = server;
    update!(server {
        cargo_id: cargo.id,
        variables: Some(json!({ "MINECRAFT_VERSION": "1.20.1" }))
    })
    .await?;
    let path = format!("/admin/servers/{}/startup", server.id);

    app.patch(&path)
        .acting_as(&admin)
        .from("/admin/servers")
        .json(json!({ "variables": { "SERVER_JARFILE": "paper.jar" }, "startup_command_override": "./custom.sh" }))
        .await
        .assert_redirect_back_without_errors()
        .assert_session_has("success", "Startup settings updated.")
        .assert_session_has("warning", "skyportd could not be updated automatically.");
    let updated = Server::find_or_fail(server.id).await?;
    assert_eq!(
        updated.variables,
        Some(json!({ "MINECRAFT_VERSION": "1.20.1", "SERVER_JARFILE": "paper.jar" }))
    );
    assert_eq!(updated.startup_command_override.as_deref(), Some("./custom.sh"));

    app.patch(&path)
        .acting_as(&admin)
        .from("/admin/servers")
        .form([("variables[MINECRAFT_VERSION]", "")])
        .await
        .assert_redirect_back_without_errors();
    let updated = Server::find_or_fail(server.id).await?;
    assert_eq!(
        updated
            .variables
            .as_ref()
            .map(|values| values["MINECRAFT_VERSION"].clone()),
        Some(json!(""))
    );
    assert_eq!(updated.startup_command_override, None);

    app.patch(&path)
        .acting_as(&admin)
        .json(json!({ "variables": { "SERVER_JARFILE": "nope" } }))
        .await
        .assert_invalid(&["variables.SERVER_JARFILE"]);
    app.patch(&path)
        .acting_as(&admin)
        .json(json!({ "variables": "text" }))
        .await
        .assert_invalid(&["variables"]);

    Ok(())
}

#[laravel::test]
async fn admins_update_servers_and_sync_skyportd(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let (server, primary) = server_on(&node).await?;
    let new_primary = allocation_on(&node).await?;
    let http = http.with(&daemon_url(&node, "/api/daemon/servers/sync"), json!({ "ok": true }));

    app.patch(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .json(update_form(&server, new_primary.id))
        .await
        .assert_redirect()
        .assert_session_has("success", "Server updated. skyportd saved the new server state.");

    let updated = Server::find_or_fail(server.id).await?;
    assert_eq!(updated.name, "Updated Server");
    assert_eq!(updated.memory_mib, 8192);
    assert_eq!(updated.backup_limit, 5);
    assert_eq!(updated.database_limit, server.database_limit);
    assert_eq!(updated.allocation_id, Some(new_primary.id));
    assert_eq!(Allocation::find_or_fail(primary.id).await?.server_id, None);
    assert_eq!(
        Allocation::find_or_fail(new_primary.id).await?.server_id,
        Some(server.id)
    );
    http.assert_sent(|request| {
        request.data()["server"]["limits"]["memory_mib"] == 8192
            && request.data()["server"]["allocation"]["id"] == new_primary.id
    });

    // The node and cargo are fixed.
    let other_node = Node::factory().create().await?;
    let other_cargo = Cargo::factory().create().await?;
    let mut moved = update_form(&server, new_primary.id);
    moved["node_id"] = json!(other_node.id);
    moved["cargo_id"] = json!(other_cargo.id);
    app.patch(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .from("/admin/servers")
        .json(moved)
        .await
        .assert_invalid(&["node_id", "cargo_id"]);
    app.patch(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .from("/admin/servers")
        .form([
            ("node_id", other_node.id.to_string()),
            ("cargo_id", other_cargo.id.to_string()),
        ])
        .await
        .assert_redirect_back_with_errors(&["name"]);

    // Another server's allocation can't become this one's primary.
    let (_, taken) = server_on(&node).await?;
    app.patch(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .json(update_form(&server, taken.id))
        .await
        .assert_status(422);
    assert_eq!(
        Server::find_or_fail(server.id).await?.allocation_id,
        Some(new_primary.id)
    );

    Ok(())
}

#[laravel::test]
async fn a_new_owner_drops_the_old_owners_interconnects_and_subusers(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let (server, primary) = server_on(&node).await?;
    let old_owner_id = server.user_id;
    let node_id = node.id;
    let lonely = Interconnect::factory()
        .state(move |interconnect, _| interconnect.user_id(old_owner_id).node_id(node_id))
        .create()
        .await?;
    let shared = Interconnect::factory()
        .state(move |interconnect, _| interconnect.user_id(old_owner_id).node_id(node_id))
        .create()
        .await?;
    let (sibling, _) = server_on(&node).await?;
    server.interconnects().attach([lonely.id, shared.id]).await?;
    sibling.interconnects().attach([shared.id]).await?;
    let server_id = server.id;
    ServerUser::factory()
        .state(move |subuser, _| subuser.server_id(server_id))
        .create()
        .await?;
    let http = http.with(&daemon_url(&node, "/api/daemon/servers/sync"), json!({ "ok": true }));

    // Keeping the owner keeps both.
    app.patch(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .json(update_form(&server, primary.id))
        .await
        .assert_redirect();
    assert_eq!(
        ServerUser::query()
            .filter(ServerUser::server_id.eq(server.id))
            .count()
            .await?,
        1
    );
    assert!(Interconnect::find(lonely.id).await?.is_some());

    let new_owner = user().await?;
    let mut form = update_form(&server, primary.id);
    form["user_id"] = json!(new_owner.id);
    app.patch(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .json(form)
        .await
        .assert_session_has("success", "Server updated. skyportd saved the new server state.");

    assert_eq!(Server::find_or_fail(server.id).await?.user_id, new_owner.id);
    assert_eq!(
        ServerUser::query()
            .filter(ServerUser::server_id.eq(server.id))
            .count()
            .await?,
        0
    );
    assert!(Interconnect::find(lonely.id).await?.is_none());
    assert!(Interconnect::find(shared.id).await?.is_some());
    http.assert_sent(|request| {
        request.data()["server"]["user"]["id"] == new_owner.id && request.data()["server"]["interconnects"] == json!([])
    });

    Ok(())
}

#[laravel::test]
async fn admins_add_promote_and_release_extra_allocations(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let (server, primary) = server_on(&node).await?;
    let specific = allocation_on(&node).await?;
    let node_id = node.id;
    let automatic = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).port(1))
        .create()
        .await?;
    let http = http.with(&daemon_url(&node, "/api/daemon/servers/sync"), json!({ "ok": true }));
    let path = format!("/admin/servers/{}/allocations", server.id);

    app.post(&path)
        .acting_as(&admin)
        .json(json!({ "allocation_id": specific.id }))
        .await
        .assert_session_has("success", "Allocation added. skyportd saved the new server state.");
    assert_eq!(Allocation::find_or_fail(specific.id).await?.server_id, Some(server.id));

    app.post(&path)
        .acting_as(&admin)
        .json(json!({}))
        .await
        .assert_session_has("success", "Allocation added. skyportd saved the new server state.");
    assert_eq!(Allocation::find_or_fail(automatic.id).await?.server_id, Some(server.id));

    app.post(&path)
        .acting_as(&admin)
        .json(json!({ "allocation_id": specific.id }))
        .await
        .assert_status(422);
    app.post(&path)
        .acting_as(&admin)
        .from("/admin/servers")
        .json(json!({}))
        .await
        .assert_invalid(&["allocation"]);

    app.patch(format!("{path}/primary"))
        .acting_as(&admin)
        .json(json!({ "allocation_id": specific.id }))
        .await
        .assert_session_has(
            "success",
            "Primary allocation updated. skyportd saved the new server state.",
        );
    assert_eq!(Server::find_or_fail(server.id).await?.allocation_id, Some(specific.id));
    assert_eq!(Allocation::find_or_fail(primary.id).await?.server_id, Some(server.id));
    app.patch(format!("{path}/primary"))
        .acting_as(&admin)
        .json(json!({ "allocation_id": specific.id }))
        .await
        .assert_session_has("success", "Primary allocation unchanged.");

    app.delete(format!("{path}/{}", specific.id))
        .acting_as(&admin)
        .await
        .assert_status(422);
    app.delete(format!("{path}/{}", automatic.id))
        .acting_as(&admin)
        .await
        .assert_session_has("success", "Allocation released. skyportd saved the new server state.");
    assert_eq!(Allocation::find_or_fail(automatic.id).await?.server_id, None);

    http.assert_sent(|request| request.data()["server"]["allocation"]["id"] == specific.id);

    Ok(())
}

#[laravel::test]
async fn admins_delete_servers_from_skyportd(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let (server, allocation) = server_on(&node).await?;
    let http = http.with(
        &daemon_url(&node, "/api/daemon/servers/*"),
        json!({ "ok": true, "volume_purged": true }),
    );

    app.delete(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", "Server deleted. skyportd removed the server state.");
    assert!(Server::find(server.id).await?.is_none());
    assert_eq!(Allocation::find_or_fail(allocation.id).await?.server_id, None);
    http.assert_sent(|request| {
        request.method() == Method::DELETE
            && request
                .url()
                .ends_with(&daemon_url(&node, &format!("/api/daemon/servers/{}", server.id)))
            && request.data()["purge_volume"] == true
    });

    let (first, _) = server_on(&node).await?;
    let (second, _) = server_on(&node).await?;
    app.delete("/admin/servers/bulk-destroy")
        .acting_as(&admin)
        .from("/admin/servers")
        .json(json!({ "ids": [first.id, second.id] }))
        .await
        .assert_session_has("success", "2 servers deleted.")
        .assert_session_missing("warning");
    assert_eq!(Server::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn failed_remote_deletes_still_delete_with_a_warning(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let (server, _) = server_on(&node).await?;
    let _http = http.with(
        &daemon_url(&node, "/api/daemon/servers/*"),
        client::response().status(500).json(json!({})),
    );

    app.delete(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .await
        .assert_session_has("success", "Server deleted.")
        .assert_session_has(
            "warning",
            "skyportd could not be updated automatically. This server may still exist on the node until it is reconciled.",
        );
    assert!(Server::find(server.id).await?.is_none());

    let (other, _) = server_on(&node).await?;
    app.delete("/admin/servers/bulk-destroy")
        .acting_as(&admin)
        .json(json!({ "ids": [other.id] }))
        .await
        .assert_session_has("success", "1 server deleted.")
        .assert_session_has("warning", "Some servers or databases could not be cleaned up remotely.");

    Ok(())
}

#[laravel::test]
async fn admins_download_install_logs_and_request_reinstalls(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let (server, _) = server_on(&node).await?;
    let http = http
        .with(
            &daemon_url(&node, &format!("/api/daemon/servers/{}/install-log*", server.id)),
            client::response().body("[system] Preparing volume directory...\n[install] Downloading files...\n"),
        )
        .with(
            &daemon_url(&node, &format!("/api/daemon/servers/{}/power", server.id)),
            json!({ "ok": true }),
        );

    let response = app
        .get(format!("/admin/servers/{}/install-log", server.id))
        .acting_as(&admin)
        .await;
    response
        .assert_ok()
        .assert_header("content-type", "text/plain; charset=utf-8")
        .assert_header("x-content-type-options", "nosniff")
        .assert_see("[install] Downloading files...");
    http.assert_sent(|request| {
        request.method() == Method::GET
            && request
                .url()
                .contains(&format!("/api/daemon/servers/{}/install-log", server.id))
            && request.has_header("authorization", &format!("Bearer {DAEMON_TOKEN}"))
            && request.url().contains(&format!("uuid={DAEMON_UUID}"))
    });

    app.post(format!("/admin/servers/{}/reinstall", server.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has(
            "success",
            "Server reinstall requested. skyportd will clear the server files and install it again.",
        );
    http.assert_sent(|request| {
        request.method() == Method::POST
            && request
                .url()
                .ends_with(&daemon_url(&node, &format!("/api/daemon/servers/{}/power", server.id)))
            && request.data()["signal"] == "reinstall"
            && request.data()["uuid"] == DAEMON_UUID
    });

    // A node that never enrolled.
    let draft = Node::factory().create().await?;
    let (unreachable, _) = server_on(&draft).await?;
    app.get(format!("/admin/servers/{}/install-log", unreachable.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("warning", "skyportd could not provide the install log for this server.");
    app.post(format!("/admin/servers/{}/reinstall", unreachable.id))
        .acting_as(&admin)
        .await
        .assert_session_has("warning", "Power controls are not available for this server yet.");

    Ok(())
}

#[laravel::test]
async fn reinstalls_report_what_the_daemon_said(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let (refused, _) = server_on(&node).await?;
    let (silent, _) = server_on(&node).await?;
    let (unreachable, _) = server_on(&node).await?;
    let (mut moving, _) = server_on(&node).await?;
    update!(moving { status: "transferring" }).await?;
    let http = http
        .with(
            &daemon_url(&node, &format!("/api/daemon/servers/{}/power", refused.id)),
            client::response()
                .status(409)
                .json(json!({ "message": "The server is already installing." })),
        )
        .with(
            &daemon_url(&node, &format!("/api/daemon/servers/{}/power", silent.id)),
            client::response().status(500).json(json!({})),
        )
        .with(
            &daemon_url(&node, &format!("/api/daemon/servers/{}/power", unreachable.id)),
            client::failed_connection(),
        );

    for (server, warning) in [
        (&refused, "The server is already installing."),
        (&silent, "The daemon rejected the power action."),
        (&unreachable, "Failed to contact the daemon for this server."),
        (
            &moving,
            "This server is being transferred to another node. Power actions are unavailable until the transfer completes.",
        ),
    ] {
        app.post(format!("/admin/servers/{}/reinstall", server.id))
            .acting_as(&admin)
            .await
            .assert_redirect()
            .assert_session_has("warning", warning)
            .assert_session_missing("success");
    }
    http.assert_sent_count(3);
    http.assert_not_sent(|request| request.url().contains(&format!("/servers/{}/", moving.id)));

    Ok(())
}

#[laravel::test]
async fn deletes_on_daemons_that_keep_the_files_still_count(_app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let node = enrolled_node().await?;
    let (old_daemon, _) = server_on(&node).await?;
    let (unreadable, _) = server_on(&node).await?;
    let (refused, _) = server_on(&node).await?;
    let _http = http
        .with(
            &daemon_url(&node, &format!("/api/daemon/servers/{}", old_daemon.id)),
            json!({ "ok": true }),
        )
        .with(
            &daemon_url(&node, &format!("/api/daemon/servers/{}", unreadable.id)),
            client::response().body("deleted"),
        )
        .with(
            &daemon_url(&node, &format!("/api/daemon/servers/{}", refused.id)),
            client::response().status(404).json(json!({})),
        );

    assert!(app::daemon::admin::delete_server(&old_daemon).await);
    assert!(app::daemon::admin::delete_server(&unreadable).await);
    assert!(!app::daemon::admin::delete_server(&refused).await);

    // A server whose node is gone can't be reached.
    let mut orphan = Server::find_or_fail(old_daemon.id).await?;
    orphan.node_id = node.id + 1000;
    assert!(!app::daemon::admin::delete_server(&orphan).await);

    Ok(())
}

#[laravel::test]
async fn a_poisoned_node_fqdn_fails_closed(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let mut node = enrolled_node().await?;
    update!(node {
        fqdn: "169.254.169.254:80/latest/meta-data/#"
    })
    .await?;
    let (server, _) = server_on(&node).await?;

    app.post(format!("/admin/servers/{}/reinstall", server.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("warning", "The node has an invalid FQDN.");
    app.get(format!("/admin/servers/{}/install-log", server.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("warning", "skyportd could not provide the install log for this server.");
    assert!(!app::daemon::admin::push_server(&server, None).await?);
    assert!(!app::daemon::admin::delete_server(&server).await);
    http.assert_sent_count(0);

    Ok(())
}

#[laravel::test]
async fn the_transfer_endpoint_shows_the_latest_transfer(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let target = Node::factory().state(|node, _| node.name("Target")).create().await?;
    let (server, _) = server_on(&node).await?;

    app.get(format!("/admin/servers/{}/transfer", server.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_json_path("transfer", Value::Null);

    let target_allocation = allocation_on(&target).await?;
    let (server_id, source_id, target_id, allocation_id) = (server.id, node.id, target.id, target_allocation.id);
    let transfer = ServerTransfer::factory()
        .state(move |transfer, _| {
            transfer
                .server_id(server_id)
                .source_node_id(source_id)
                .target_node_id(target_id)
                .target_allocation_id(allocation_id)
                .status("transferring")
                .progress(Some(40))
        })
        .create()
        .await?;

    app.get(format!("/admin/servers/{}/transfer", server.id))
        .acting_as(&admin)
        .await
        .assert_json_path("transfer.id", transfer.id)
        .assert_json_path("transfer.status", "transferring")
        .assert_json_path("transfer.is_active", true)
        .assert_json_path("transfer.progress", 40)
        .assert_json_path("transfer.target_node", "Target")
        .assert_json_path("transfer.source_cleanup", Value::Null);
    app.get("/admin/servers")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("servers.data.0.transfer.id", transfer.id);

    Ok(())
}

#[laravel::test]
async fn nodes_refuse_servers_past_their_limits_or_in_maintenance(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let owner = user().await?;
    let mut node = online_node().await?;
    let cargo = Cargo::factory().create().await?;
    let (existing, _) = server_on(&node).await?;
    let mut existing = existing;
    update!(existing {
        memory_mib: 4096,
        disk_mib: 10240
    })
    .await?;
    // 6144 MiB with 25% overallocation: 7680 MiB, 3584 MiB of it free.
    update!(node {
        memory_mib: 6144,
        memory_overallocate: 25
    })
    .await?;
    let http = http.with(&daemon_url(&node, "/api/daemon/servers/sync"), json!({ "ok": true }));

    let allocation = allocation_on(&node).await?;
    app.post("/admin/servers")
        .acting_as(&admin)
        .json(server_form(&owner, &node, &cargo, &allocation))
        .await
        .assert_status(422);
    assert_eq!(Server::query().count().await?, 1);

    let mut form = server_form(&owner, &node, &cargo, &allocation);
    form["memory_mib"] = json!(3584);
    app.post("/admin/servers")
        .acting_as(&admin)
        .json(form.clone())
        .await
        .assert_redirect()
        .assert_session_has("success", "Server created. skyportd saved the server state.");
    assert_eq!(Server::query().count().await?, 2);

    // Disk is limited on its own, and maintenance refuses everything.
    update!(node {
        memory_mib: 0,
        disk_mib: 20000,
        disk_overallocate: 0
    })
    .await?;
    let second = allocation_on(&node).await?;
    let mut form = server_form(&owner, &node, &cargo, &second);
    form["disk_mib"] = json!(20000);
    app.post("/admin/servers")
        .acting_as(&admin)
        .json(form.clone())
        .await
        .assert_status(422);
    update!(node {
        disk_mib: 0,
        maintenance_mode: true
    })
    .await?;
    app.post("/admin/servers")
        .acting_as(&admin)
        .json(form)
        .await
        .assert_status(422);
    assert_eq!(Server::query().count().await?, 2);
    http.assert_sent_count(1);

    Ok(())
}

#[laravel::test]
async fn resizing_a_server_respects_its_nodes_limits(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let mut node = online_node().await?;
    let (server, allocation) = server_on(&node).await?;
    let mut server = server;
    update!(server {
        memory_mib: 4096,
        disk_mib: 10240
    })
    .await?;
    update!(node {
        memory_mib: 6144,
        maintenance_mode: true
    })
    .await?;
    let _http = http.with(&daemon_url(&node, "/api/daemon/servers/sync"), json!({ "ok": true }));

    // update_form asks for 8192 MiB: more than the node has.
    app.patch(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .json(update_form(&server, allocation.id))
        .await
        .assert_status(422);
    assert_eq!(Server::find_or_fail(server.id).await?.memory_mib, 4096);

    // Within the limit it passes, even while the node is in maintenance.
    let mut form = update_form(&server, allocation.id);
    form["memory_mib"] = json!(6144);
    app.patch(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .json(form)
        .await
        .assert_redirect();
    assert_eq!(Server::find_or_fail(server.id).await?.memory_mib, 6144);

    Ok(())
}

// ---------------------------------------------------------------- record page and suspension

#[laravel::test]
async fn admins_see_a_servers_record_page(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = online_node().await?;
    let (server, allocation) = server_on(&node).await?;

    app.get(format!("/admin/servers/{}?tab=startup", server.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/servers/show")
        .equals("server.id", server.id)
        .equals("server.allocation.id", allocation.id)
        .equals("server.suspended_at", Value::Null)
        .equals("tab", "startup")
        .has("users")
        .has("nodes")
        .has("allocations")
        .has("cargo");

    app.get(format!("/admin/servers/{}", server.id))
        .acting_as(&user().await?)
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn admins_suspend_servers_which_stops_them(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = online_node().await?;
    let (server, _) = server_on(&node).await?;
    let power = daemon_url(&node, &format!("/api/daemon/servers/{}/power", server.id));
    let sync = daemon_url(&node, "/api/daemon/servers/sync");
    let http = fake_daemon()
        .with(&power, json!({ "ok": true }))
        .with(&sync, json!({ "ok": true }));

    app.post(format!("/admin/servers/{}/suspend", server.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", format!("{} has been suspended.", server.name))
        .assert_session_missing("warning");
    assert!(Server::find_or_fail(server.id).await?.is_suspended());
    http.assert_sent(|request| request.url().ends_with(&power) && request.data()["signal"] == "kill");
    http.assert_sent(|request| {
        request.url().ends_with(&sync)
            && request.data()["server"]["id"] == server.id
            && request.data()["server"]["suspended"] == true
    });

    app.post(format!("/admin/servers/{}/suspend", server.id))
        .acting_as(&admin)
        .await
        .assert_session_has("success", format!("{} is already suspended.", server.name));

    app.post(format!("/admin/servers/{}/unsuspend", server.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", format!("{} has been unsuspended.", server.name))
        .assert_session_missing("warning");
    assert!(!Server::find_or_fail(server.id).await?.is_suspended());
    http.assert_sent(|request| {
        request.url().ends_with(&sync)
            && request.data()["server"]["id"] == server.id
            && request.data()["server"]["suspended"] == false
    });

    Ok(())
}

#[laravel::test]
async fn suspending_warns_when_skyportd_cannot_stop_the_server(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = online_node().await?;
    let (server, _) = server_on(&node).await?;
    let power = daemon_url(&node, &format!("/api/daemon/servers/{}/power", server.id));
    let _http = fake_daemon().with(&power, client::response().status(500).json(json!({})));

    app.post(format!("/admin/servers/{}/suspend", server.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has(
            "warning",
            "skyportd could not be reached to stop the server. It may keep running until it's stopped from the node.",
        );
    assert!(Server::find_or_fail(server.id).await?.is_suspended());

    Ok(())
}

#[laravel::test]
async fn deleting_a_server_from_its_page_returns_to_the_list(app: Application) -> laravel::Result<()> {
    let _http = fake_daemon();
    let admin = admin().await?;
    let node = online_node().await?;
    let (server, _) = server_on(&node).await?;

    app.delete(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .from(&format!("/admin/servers/{}?tab=danger", server.id))
        .await
        .assert_redirect_to("/admin/servers");
    assert!(Server::find(server.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn admins_can_skip_the_install_script(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let owner = user().await?;
    let node = online_node().await?;
    let cargo = Cargo::factory().create().await?;
    let allocation = allocation_on(&node).await?;
    let http = http.with(&daemon_url(&node, "/api/daemon/servers/sync"), json!({ "ok": true }));
    let mut form = server_form(&owner, &node, &cargo, &allocation);
    form["skip_install_script"] = json!(true);

    app.post("/admin/servers")
        .acting_as(&admin)
        .json(form)
        .await
        .assert_redirect()
        .assert_session_has("success", "Server created. skyportd saved the server state.");

    let server = Server::query()
        .filter(Server::name.eq("Paper Survival"))
        .first()
        .await?
        .expect("the server should exist");
    assert!(server.skip_install_script);
    http.assert_sent(|request| {
        request.url().ends_with(&daemon_url(&node, "/api/daemon/servers/sync"))
            && request.data()["server"]["id"] == server.id
            && request.data()["server"]["cargo"]["install_script"].is_null()
            && request.data()["server"]["cargo"]["install_container"] == json!(cargo.install_container)
    });

    let events = ServerEvent::query()
        .filter(ServerEvent::server_id.eq(server.id))
        .get()
        .await?;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "created");
    assert_eq!(events[0].user_id, Some(admin.id));
    assert_eq!(
        events[0].message.as_deref(),
        Some("Created without running the install script.")
    );

    // Turning it back off sends the script again.
    let mut form = update_form(&server, allocation.id);
    form["skip_install_script"] = json!(false);
    app.patch(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .json(form)
        .await
        .assert_redirect();
    assert!(!Server::find_or_fail(server.id).await?.skip_install_script);

    Ok(())
}

#[laravel::test]
async fn the_server_history_records_admin_actions(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = online_node().await?;
    let (mut server, _) = server_on(&node).await?;
    // Installed: an installing server would also show when its install started.
    update!(server { status: "offline" }).await?;
    let power = daemon_url(&node, &format!("/api/daemon/servers/{}/power", server.id));
    let _http = fake_daemon().with(&power, json!({ "ok": true }));

    for action in ["reinstall", "suspend", "unsuspend", "unsuspend"] {
        app.post(format!("/admin/servers/{}/{action}", server.id))
            .acting_as(&admin)
            .await
            .assert_redirect();
    }

    // Unsuspending a server that isn't suspended records nothing.
    app.get(format!("/admin/servers/{}?tab=history", server.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/servers/show")
        .equals("tab", "history")
        .has_count("history", 3)
        .equals("history.0.kind", "unsuspended")
        .equals("history.0.user.id", admin.id)
        .equals("history.0.user.name", admin.name.clone())
        .equals("history.1.kind", "suspended")
        .equals("history.2.kind", "reinstall_requested")
        .equals("installing_since", Value::Null);

    Ok(())
}

#[laravel::test]
async fn an_installing_server_shows_when_its_install_started(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = online_node().await?;
    let (server, _) = server_on(&node).await?;
    let mut server = server;
    update!(server { status: "installing" }).await?;
    let event = create!(ServerEvent::factory() {
        server_id: server.id,
        kind: "install_started",
    })
    .await?;

    app.get(format!("/admin/servers/{}", server.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .equals(
            "installing_since",
            app::support::time::iso8601_opt(event.created_at.as_ref()),
        )
        .has_count("history", 1)
        .equals("history.0.user", Value::Null);

    Ok(())
}

#[laravel::test]
async fn admins_can_sort_servers_by_name_and_creation_date(app: Application) -> laravel::Result<()> {
    use laravel::time::SignedDuration;

    let admin = admin().await?;
    let node = online_node().await?;
    let now = laravel::now().timestamp();
    let oldest = now - SignedDuration::from_hours(3);
    let middle = now - SignedDuration::from_hours(2);
    let newest = now - SignedDuration::from_hours(1);

    let charlie = Server::factory()
        .state(move |server, _| server.node_id(node.id).name("Charlie").created_at(Some(oldest)))
        .create()
        .await?;
    let alpha = Server::factory()
        .state(move |server, _| server.node_id(node.id).name("Alpha").created_at(Some(middle)))
        .create()
        .await?;
    let bravo = Server::factory()
        .state(move |server, _| server.node_id(node.id).name("Bravo").created_at(Some(newest)))
        .create()
        .await?;

    // Default sort is created_desc, and unknown sort values fall back to created_desc.
    for path in [
        "/admin/servers",
        "/admin/servers?sort=created_desc",
        "/admin/servers?sort=unknown",
    ] {
        app.get(path)
            .acting_as(&admin)
            .await
            .assert_ok()
            .assert_inertia()
            .equals("filters.sort", "created_desc")
            .equals("servers.data.0.id", bravo.id)
            .equals("servers.data.1.id", alpha.id)
            .equals("servers.data.2.id", charlie.id);
    }

    app.get("/admin/servers?sort=created_asc")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.sort", "created_asc")
        .equals("servers.data.0.id", charlie.id)
        .equals("servers.data.1.id", alpha.id)
        .equals("servers.data.2.id", bravo.id);

    app.get("/admin/servers?sort=name_asc")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.sort", "name_asc")
        .equals("servers.data.0.id", alpha.id)
        .equals("servers.data.1.id", bravo.id)
        .equals("servers.data.2.id", charlie.id);

    app.get("/admin/servers?sort=name_desc")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.sort", "name_desc")
        .equals("servers.data.0.id", charlie.id)
        .equals("servers.data.1.id", bravo.id)
        .equals("servers.data.2.id", alpha.id);

    // Remembered sort cookie applies when no query param is given, and query param overrides it.
    app.get("/admin/servers")
        .acting_as(&admin)
        .cookie("admin_server_sort", "name_asc")
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.sort", "name_asc")
        .equals("servers.data.0.id", alpha.id)
        .equals("servers.data.1.id", bravo.id)
        .equals("servers.data.2.id", charlie.id);

    app.get("/admin/servers?sort=created_asc")
        .acting_as(&admin)
        .cookie("admin_server_sort", "name_asc")
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.sort", "created_asc")
        .equals("servers.data.0.id", charlie.id)
        .equals("servers.data.1.id", alpha.id)
        .equals("servers.data.2.id", bravo.id);

    app.get("/admin/servers")
        .acting_as(&admin)
        .cookie("admin_server_sort", "unknown")
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.sort", "created_desc");

    Ok(())
}
