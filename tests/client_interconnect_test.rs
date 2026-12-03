//! Ports of `ServerInterconnectTest` (area B).

mod client_support;

use app::models::{Allocation, Interconnect, Node, Server, User};
use app::testing::fake_daemon;
use client_support::*;
use laravel::testing::prelude::*;
use serde_json::json;

/// Another server of `owner` named `name` on `node_id`.
async fn server_on(node_id: i64, owner: &User, name: &str) -> laravel::Result<Server> {
    let allocation = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id))
        .create()
        .await?;
    let (owner_id, name, allocation_id) = (owner.id, name.to_owned(), allocation.id);
    Server::factory()
        .state(move |server, _| {
            server
                .node_id(node_id)
                .user_id(owner_id)
                .allocation_id(Some(allocation_id))
                .name(name.clone())
        })
        .create()
        .await
}

async fn beta(f: &Fixture) -> laravel::Result<Server> {
    server_on(f.node.id, &f.owner, "Beta").await
}

/// An interconnect of the fixture's owner on its node, with `members` in it.
async fn network(f: &Fixture, name: &str, members: &[i64]) -> laravel::Result<Interconnect> {
    let (user_id, node_id, name) = (f.owner.id, f.node.id, name.to_owned());
    let interconnect = Interconnect::factory()
        .state(move |interconnect, _| interconnect.user_id(user_id).node_id(node_id).name(name.clone()))
        .create()
        .await?;
    for member in members {
        interconnect.servers().attach(*member).await?;
    }
    Ok(interconnect)
}

async fn member_count(interconnect: &Interconnect) -> laravel::Result<u64> {
    interconnect.servers().query().count().await
}

fn url(f: &Fixture, path: &str) -> String {
    format!("/server/{}/networking/interconnect{path}", f.server.id)
}

#[laravel::test]
async fn server_owner_can_view_the_interconnect_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let beta = beta(&f).await?;
    let shared = network(&f, "shared-net", &[f.server.id, beta.id]).await?;
    network(&f, "a-other", &[beta.id]).await?;
    let elsewhere = Node::factory().create().await?;
    let (owner_id, elsewhere_id) = (f.owner.id, elsewhere.id);
    Interconnect::factory()
        .state(move |interconnect, _| interconnect.user_id(owner_id).node_id(elsewhere_id))
        .create()
        .await?;

    app.get(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .component("server/networking/interconnect")
        .equals("server.id", f.server.id)
        .equals("isOwner", true)
        .equals("canManage", true)
        .has_count("eligibleServers", 2)
        .equals("eligibleServers.0.name", "Alpha")
        .has_count("interconnects", 2)
        .equals("interconnects.0.name", "a-other")
        .equals("interconnects.0.is_member", false)
        .equals("interconnects.1.id", shared.id)
        .equals("interconnects.1.is_member", true)
        .equals(
            "interconnects.1.servers.1",
            json!({ "id": beta.id, "name": "Beta", "status": beta.status }),
        );

    Ok(())
}

#[laravel::test]
async fn other_users_cannot_view_the_interconnect_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let stranger = app::testing::user().await?;

    app.get(url(&f, "")).acting_as(&stranger).await.assert_status(403);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_create_an_interconnect(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(SYNC_URL, ok());

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "my-network" }))
        .await
        .assert_redirect()
        .assert_session_has("success", "Interconnect created.");

    let interconnect = Interconnect::first_where(Interconnect::user_id.eq(f.owner.id))
        .await?
        .expect("created");
    assert_eq!(interconnect.name, "my-network");
    assert_eq!(interconnect.node_id, f.node.id);
    let members = interconnect.servers().query().get().await?;
    assert_eq!(
        members.iter().map(|member| member.id).collect::<Vec<_>>(),
        vec![f.server.id]
    );
    http.assert_sent(|request| {
        is_sync_of(request, &f.server)
            && request.data()["server"]["interconnects"] == json!([{ "id": interconnect.id, "name": "my-network" }])
    });

    Ok(())
}

#[laravel::test]
async fn cannot_create_duplicate_interconnect_name_on_same_node(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    network(&f, "my-network", &[]).await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "my-network" }))
        .await
        .assert_status(422)
        .assert_json_path(
            "errors.name.0",
            "An interconnect with this name already exists on this node.",
        );
    assert_eq!(Interconnect::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn interconnect_name_must_be_alphanumeric_with_dashes_and_underscores(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;

    for (name, message) in [
        (
            "invalid name!",
            "The name may only contain letters, numbers, dashes, and underscores.",
        ),
        ("", "Please enter a network name."),
    ] {
        app.post(url(&f, ""))
            .acting_as(&f.owner)
            .json(json!({ "name": name }))
            .await
            .assert_status(422)
            .assert_json_path("errors.name.0", message);
    }
    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .json(json!({ "name": "a".repeat(65) }))
        .await
        .assert_invalid(&["name"]);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_join_an_existing_interconnect(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(SYNC_URL, ok());
    let beta = beta(&f).await?;
    let shared = network(&f, "shared-net", &[beta.id]).await?;

    app.post(url(&f, &format!("/{}/join", shared.id)))
        .acting_as(&f.owner)
        .await
        .assert_redirect()
        .assert_session_has("success", "Joined interconnect.");
    assert_eq!(member_count(&shared).await?, 2);
    http.assert_sent_count(1);

    app.post(url(&f, &format!("/{}/join", shared.id)))
        .acting_as(&f.owner)
        .await
        .assert_session_has("success", "Already a member.");
    http.assert_sent_count(1);

    Ok(())
}

#[laravel::test]
async fn cannot_join_another_owners_interconnect(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let node_id = f.node.id;
    let foreign = Interconnect::factory()
        .state(move |interconnect, _| interconnect.node_id(node_id))
        .create()
        .await?;

    for path in ["join", "leave"] {
        app.post(url(&f, &format!("/{}/{path}", foreign.id)))
            .acting_as(&f.owner)
            .header("accept", "application/json")
            .await
            .assert_status(422)
            .assert_json_path(
                "message",
                "This interconnect does not belong to this server's owner on this node.",
            );
    }
    app.post(url(&f, "/999999/join"))
        .acting_as(&f.owner)
        .await
        .assert_status(404);
    assert_eq!(member_count(&foreign).await?, 0);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_leave_an_interconnect(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    let beta = beta(&f).await?;
    let shared = network(&f, "shared-net", &[f.server.id, beta.id]).await?;

    app.post(url(&f, &format!("/{}/leave", shared.id)))
        .acting_as(&f.owner)
        .await
        .assert_redirect()
        .assert_session_has("success", "Left interconnect.");
    assert_eq!(member_count(&shared).await?, 1);

    Ok(())
}

#[laravel::test]
async fn leaving_the_last_server_deletes_the_interconnect(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    let solo = network(&f, "solo-net", &[f.server.id]).await?;

    app.post(url(&f, &format!("/{}/leave", solo.id)))
        .acting_as(&f.owner)
        .await
        .assert_session_has("success", "Left and deleted empty interconnect.");
    assert!(Interconnect::find(solo.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn server_owner_can_add_another_server_to_an_interconnect(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(SYNC_URL, ok());
    let beta = beta(&f).await?;
    let shared = network(&f, "shared-net", &[f.server.id]).await?;
    let add = url(&f, &format!("/{}/add-server", shared.id));

    app.post(&add)
        .acting_as(&f.owner)
        .json(json!({ "server_id": beta.id }))
        .await
        .assert_redirect()
        .assert_session_has("success", "Beta added to interconnect.");
    assert_eq!(member_count(&shared).await?, 2);
    http.assert_sent(|request| is_sync_of(request, &beta));

    app.post(&add)
        .acting_as(&f.owner)
        .json(json!({ "server_id": beta.id }))
        .await
        .assert_session_has("success", "Server is already a member.");
    app.post(&add)
        .acting_as(&f.owner)
        .json(json!({ "server_id": 999_999 }))
        .await
        .assert_status(422)
        .assert_invalid(&["server_id"]);
    app.post(&add)
        .acting_as(&f.owner)
        .json(json!({}))
        .await
        .assert_status(422)
        .assert_invalid(&["server_id"]);

    Ok(())
}

#[laravel::test]
async fn cannot_add_or_remove_servers_of_other_nodes_or_owners(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    let other_node = Node::factory().create().await?;
    let elsewhere = server_on(other_node.id, &f.owner, "Elsewhere").await?;
    let other_owner = app::testing::user().await?;
    let foreign = server_on(f.node.id, &other_owner, "Foreign").await?;
    let shared = network(&f, "shared-net", &[f.server.id]).await?;
    shared.servers().attach(foreign.id).await?;

    for (path, target) in [
        ("add-server", elsewhere.id),
        ("remove-server", elsewhere.id),
        ("remove-server", foreign.id),
        ("add-server", foreign.id),
    ] {
        app.post(url(&f, &format!("/{}/{path}", shared.id)))
            .acting_as(&f.owner)
            .json(json!({ "server_id": target }))
            .await
            .assert_status(422)
            .assert_json_path(
                "message",
                "The server must belong to the same owner and be on the same node.",
            );
    }
    assert_eq!(member_count(&shared).await?, 2);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_remove_a_server_from_an_interconnect(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(SYNC_URL, ok());
    let beta = beta(&f).await?;
    let shared = network(&f, "shared-net", &[f.server.id, beta.id]).await?;
    let remove = url(&f, &format!("/{}/remove-server", shared.id));

    app.post(&remove)
        .acting_as(&f.owner)
        .json(json!({ "server_id": beta.id }))
        .await
        .assert_redirect()
        .assert_session_has("success", "Server removed from interconnect.");
    assert_eq!(member_count(&shared).await?, 1);
    http.assert_sent(|request| is_sync_of(request, &beta) && request.data()["server"]["interconnects"] == json!([]));

    app.post(&remove)
        .acting_as(&f.owner)
        .json(json!({ "server_id": f.server.id }))
        .await
        .assert_session_has("success", "Server removed and empty interconnect deleted.");
    assert!(Interconnect::find(shared.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn server_owner_can_delete_an_interconnect(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(SYNC_URL, ok());
    let beta = beta(&f).await?;
    let doomed = network(&f, "delete-me", &[f.server.id, beta.id]).await?;

    app.delete(url(&f, &format!("/{}", doomed.id)))
        .acting_as(&f.owner)
        .await
        .assert_redirect()
        .assert_session_has("success", "Interconnect deleted.");
    assert!(Interconnect::find(doomed.id).await?.is_none());
    http.assert_sent(|request| is_sync_of(request, &f.server));
    http.assert_sent(|request| is_sync_of(request, &beta));

    Ok(())
}

#[laravel::test]
async fn admin_can_view_and_manage_interconnects_for_any_server(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    beta(&f).await?;
    let admin = app::testing::admin().await?;

    app.get(url(&f, ""))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("isOwner", false)
        .equals("canManage", true)
        .has_count("eligibleServers", 2);
    app.post(url(&f, ""))
        .acting_as(&admin)
        .json(json!({ "name": "admin-net" }))
        .await
        .assert_redirect()
        .assert_session_has("success", "Interconnect created.");
    let created = Interconnect::first_where(Interconnect::name.eq("admin-net"))
        .await?
        .expect("created");
    assert_eq!(created.user_id, f.owner.id);

    Ok(())
}

#[laravel::test]
async fn subusers_cannot_manage_interconnects(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(SYNC_URL, ok());
    let beta = beta(&f).await?;
    let subuser = subuser(&f, &["settings"]).await?;
    let shared = network(&f, "shared-net", &[f.server.id, beta.id]).await?;
    network(&f, "other-net", &[beta.id]).await?;

    app.get(url(&f, ""))
        .acting_as(&subuser)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("canManage", false)
        .equals("isOwner", false)
        .has_count("eligibleServers", 0)
        .has_count("interconnects", 1)
        .equals("interconnects.0.id", shared.id)
        .has_count("interconnects.0.servers", 1)
        .equals("interconnects.0.servers.0.id", f.server.id);

    app.post(url(&f, ""))
        .acting_as(&subuser)
        .json(json!({ "name": "subuser-net" }))
        .await
        .assert_status(403);
    app.post(url(&f, ""))
        .acting_as(&subuser)
        .json(json!({ "name": "bad name!" }))
        .await
        .assert_status(403);
    for path in ["join", "leave"] {
        app.post(url(&f, &format!("/{}/{path}", shared.id)))
            .acting_as(&subuser)
            .header("accept", "application/json")
            .await
            .assert_status(403)
            .assert_json_path(
                "message",
                "Only the server owner or an administrator can manage interconnects.",
            );
    }
    for path in ["add-server", "remove-server"] {
        app.post(url(&f, &format!("/{}/{path}", shared.id)))
            .acting_as(&subuser)
            .json(json!({ "server_id": beta.id }))
            .await
            .assert_status(403);
    }
    app.delete(url(&f, &format!("/{}", shared.id)))
        .acting_as(&subuser)
        .await
        .assert_status(403);

    assert_eq!(member_count(&shared).await?, 2);
    assert!(
        Interconnect::first_where(Interconnect::name.eq("subuser-net"))
            .await?
            .is_none()
    );
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn subusers_without_settings_read_cannot_view_the_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let subuser = subuser(&f, &["console"]).await?;

    app.get(url(&f, "")).acting_as(&subuser).await.assert_status(403);

    Ok(())
}
