//! Mounts: host directories admins bind into servers, their pages, and the sync that tells
//! skyportd about them.

use app::models::{Allocation, Mount, Node, Server};
use app::testing::{admin, daemon_url, enrolled_node, fake_daemon, user};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::json;

async fn server_on(node: &Node) -> laravel::Result<Server> {
    let allocation = create!(Allocation::factory() { node: node }).await?;
    let server = create!(Server::factory() {
        node: node,
        allocation_id: Some(allocation.id),
    })
    .await?;
    let mut allocation = allocation;
    update!(allocation {
        server_id: Some(server.id)
    })
    .await?;
    Ok(server)
}

#[laravel::test]
async fn non_admins_can_not_reach_mounts(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let mount = Mount::factory().create().await?;

    app.get("/admin/mounts").acting_as(&user).await.assert_forbidden();
    app.get(format!("/admin/mounts/{}", mount.id))
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.post("/admin/mounts")
        .acting_as(&user)
        .form([("name", "Sneaky"), ("source", "/etc"), ("target", "/mnt/etc")])
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn admins_create_mounts_with_safe_paths(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    let response = app
        .post("/admin/mounts")
        .acting_as(&admin)
        .form([
            ("name", "Maps"),
            ("description", "Shared maps"),
            ("source", "/srv/skyport/maps"),
            ("target", "/mnt/maps/"),
            ("read_only", "1"),
        ])
        .await;
    let mount = Mount::first_where(Mount::name.eq("Maps".to_owned()))
        .await?
        .expect("the mount was created");
    assert_eq!(mount.target, "/mnt/maps");
    assert!(mount.read_only);
    response
        .assert_redirect_to(format!("/admin/mounts/{}", mount.id))
        .assert_session_has("success", "Mount created.");

    for (source, target, field) in [
        ("srv/relative", "/mnt/a", "source"),
        ("/srv/../etc", "/mnt/a", "source"),
        ("/srv/a,readonly=false", "/mnt/a", "source"),
        ("/srv/a", "/", "target"),
        ("/srv/a", "/home/container", "target"),
        ("/srv/a", "relative", "target"),
    ] {
        app.post("/admin/mounts")
            .acting_as(&admin)
            .from("/admin/mounts")
            .form([("name", "Bad"), ("source", source), ("target", target)])
            .await
            .assert_redirect_back_with_errors(&[field]);
    }
    app.post("/admin/mounts")
        .acting_as(&admin)
        .from("/admin/mounts")
        .form([("name", "Maps"), ("source", "/srv/b"), ("target", "/mnt/b")])
        .await
        .assert_redirect_back_with_errors(&["name"]);
    assert_eq!(Mount::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn admins_list_and_view_mounts(app: Application) -> laravel::Result<()> {
    let _http = fake_daemon();
    let admin = admin().await?;
    let mount = create!(Mount::factory() { name: "Maps" }).await?;
    create!(Mount::factory() { name: "Plugins" }).await?;
    let node = enrolled_node().await?;
    let server = server_on(&node).await?;
    mount.servers().attach(server.id).await?;

    app.get("/admin/mounts")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/mounts")
        .has_count("mounts.data", 2)
        .equals("mounts.data.0.name", "Maps")
        .equals("mounts.data.0.servers_count", 1);
    app.get("/admin/mounts?search=plug")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("mounts.data", 1)
        .equals("mounts.data.0.name", "Plugins");
    app.get(format!("/admin/mounts/{}?tab=servers", mount.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/mounts/show")
        .equals("mount.name", "Maps")
        .equals("tab", "servers")
        .has_count("servers", 1)
        .equals("servers.0.id", server.id);

    Ok(())
}

#[laravel::test]
async fn attaching_a_mount_syncs_the_server_to_its_node(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let server = server_on(&node).await?;
    let mount = create!(Mount::factory() {
        name: "Maps",
        source: "/srv/skyport/maps",
        target: "/mnt/maps",
        read_only: true,
    })
    .await?;
    let http = fake_daemon().with(&daemon_url(&node, "/api/daemon/servers/sync"), json!({ "ok": true }));

    app.post(format!("/admin/servers/{}/mounts", server.id))
        .acting_as(&admin)
        .form([("mount_id", mount.id.to_string())])
        .await
        .assert_session_has("success", "Maps attached. The server uses it from its next start.");
    http.assert_sent(|request| {
        request.url().ends_with(&daemon_url(&node, "/api/daemon/servers/sync"))
            && request.data()["server"]["id"] == server.id
            && request.data()["server"]["mounts"]
                == json!([{ "source": "/srv/skyport/maps", "target": "/mnt/maps", "read_only": true }])
    });

    app.get(format!("/admin/servers/{}?tab=mounts", server.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("tab", "mounts")
        .has_count("mounts", 1)
        .equals("mounts.0.attached", true);

    app.post(format!("/admin/servers/{}/mounts", server.id))
        .acting_as(&admin)
        .form([("mount_id", mount.id.to_string())])
        .await
        .assert_session_has("success", "That mount is already attached.");

    app.delete(format!("/admin/servers/{}/mounts/{}", server.id, mount.id))
        .acting_as(&admin)
        .await
        .assert_session_has("success", "Maps detached.");
    assert!(mount.servers().query().get().await?.is_empty());
    http.assert_sent(|request| {
        request.url().ends_with(&daemon_url(&node, "/api/daemon/servers/sync"))
            && request.data()["server"]["mounts"] == json!([])
    });

    Ok(())
}

#[laravel::test]
async fn deleting_a_mount_detaches_it_everywhere(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let server = server_on(&node).await?;
    let mount = Mount::factory().create().await?;
    mount.servers().attach(server.id).await?;
    let http = fake_daemon().with(&daemon_url(&node, "/api/daemon/servers/sync"), json!({ "ok": true }));

    app.delete(format!("/admin/mounts/{}", mount.id))
        .acting_as(&admin)
        .await
        .assert_session_has("success", "Mount deleted.");
    assert!(Mount::find(mount.id).await?.is_none());
    http.assert_sent(|request| {
        request.url().ends_with(&daemon_url(&node, "/api/daemon/servers/sync"))
            && request.data()["server"]["mounts"] == json!([])
    });

    Ok(())
}
