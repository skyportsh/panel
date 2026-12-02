//! Ports of `ServerAllocationsTest` (the client half; the admin assign cases belong to area A).

mod client_support;

use app::models::{Allocation, Server, ServerTransfer};
use app::services::app_settings;
use app::testing::fake_daemon;
use client_support::*;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::json;

async fn enable_allocations(limit: i64) -> laravel::Result<()> {
    app_settings::set_allocations_enabled(true).await?;
    app_settings::set_allocations_limit(limit).await
}

/// An allocation on the fixture's node at `port`, held by `server_id`.
async fn allocation(f: &Fixture, port: i64, server_id: Option<i64>) -> laravel::Result<Allocation> {
    let node_id = f.node.id;
    Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).port(port).server_id(server_id))
        .create()
        .await
}

async fn reserve_for_transfer(allocation: &Allocation, status: &str) -> laravel::Result<ServerTransfer> {
    let (allocation_id, node_id, status) = (allocation.id, allocation.node_id, status.to_owned());
    ServerTransfer::factory()
        .state(move |transfer, _| {
            transfer
                .target_allocation_id(allocation_id)
                .target_node_id(node_id)
                .status(status.clone())
        })
        .create()
        .await
}

fn url(f: &Fixture, path: &str) -> String {
    format!("/server/{}/networking/allocations{path}", f.server.id)
}

fn sync_ports(request: &laravel::http::client::Request) -> Vec<i64> {
    request.data()["server"]["allocations"]
        .as_array()
        .map(|allocations| {
            allocations
                .iter()
                .filter_map(|allocation| allocation["port"].as_i64())
                .collect()
        })
        .unwrap_or_default()
}

#[laravel::test]
async fn server_owner_can_view_the_allocations_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let extra = allocation(&f, 25566, Some(f.server.id)).await?;
    enable_allocations(4).await?;

    app.get(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .component("server/networking/allocations")
        .equals("server.id", f.server.id)
        .equals("server.allocation_id", f.allocation.id)
        .has_count("allocations", 2)
        .equals(
            "allocations.0",
            json!({
                "id": f.allocation.id, "bind_ip": "203.0.113.10", "port": 25565,
                "ip_alias": "play.example.test", "is_primary": true,
            }),
        )
        .equals("allocations.1.id", extra.id)
        .equals("allocations.1.is_primary", false)
        .equals("allocationsEnabled", true)
        .equals("allocationsLimit", 4)
        .equals("currentAllocationCount", 1)
        .equals("usesGlobalLimit", true);

    let mut server = f.server.clone();
    update!(server {
        allocation_limit: Some(9)
    })
    .await?;
    app.get(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_inertia()
        .equals("allocationsLimit", 9)
        .equals("usesGlobalLimit", false);

    Ok(())
}

#[laravel::test]
async fn admins_and_readers_can_view_but_others_cannot(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let admin = app::testing::admin().await?;
    let reader = subuser(&f, &["allocation.read"]).await?;
    let stranger = app::testing::user().await?;
    let console = subuser(&f, &["console"]).await?;

    app.get(url(&f, "")).acting_as(&admin).await.assert_ok();
    app.get(url(&f, "")).acting_as(&reader).await.assert_ok();
    app.get(url(&f, "")).acting_as(&stranger).await.assert_status(403);
    app.get(url(&f, "")).acting_as(&console).await.assert_status(403);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_add_an_allocation_when_enabled(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(SYNC_URL, ok());
    enable_allocations(5).await?;
    let available = allocation(&f, 25566, None).await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_redirect()
        .assert_session_has("success", "Allocation added.");

    assert_eq!(
        Allocation::find_or_fail(available.id).await?.server_id,
        Some(f.server.id)
    );
    http.assert_sent(|request| is_sync_of(request, &f.server) && sync_ports(request) == vec![25565, 25566]);

    Ok(())
}

#[laravel::test]
async fn cannot_add_allocation_when_feature_is_disabled(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    allocation(&f, 25566, None).await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .await
        .assert_status(403)
        .assert_json_path("message", "Extra allocations are not enabled.");

    Ok(())
}

#[laravel::test]
async fn cannot_exceed_allocation_limit(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    enable_allocations(1).await?;
    allocation(&f, 25566, Some(f.server.id)).await?;
    let free = allocation(&f, 25567, None).await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .await
        .assert_status(422)
        .assert_json_path("message", "You have reached the maximum number of extra allocations.");
    assert_eq!(Allocation::find_or_fail(free.id).await?.server_id, None);

    Ok(())
}

#[laravel::test]
async fn returns_error_when_no_available_allocations_on_node(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    enable_allocations(5).await?;
    // Someone else's primary without allocations.server_id is not free either.
    let taken = allocation(&f, 25599, None).await?;
    let (node_id, cargo_id, taken_id) = (f.node.id, f.cargo.id, taken.id);
    Server::factory()
        .state(move |server, _| server.node_id(node_id).cargo_id(cargo_id).allocation_id(Some(taken_id)))
        .create()
        .await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .header("referer", url(&f, ""))
        .await
        .assert_redirect_to(url(&f, ""))
        .assert_invalid(&["allocation"]);

    Ok(())
}

#[laravel::test]
async fn claiming_an_allocation_never_hands_out_an_active_transfer_target(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    enable_allocations(5).await?;
    let reserved = allocation(&f, 25570, None).await?;
    reserve_for_transfer(&reserved, "transferring").await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_invalid(&["allocation"]);
    assert_eq!(Allocation::find_or_fail(reserved.id).await?.server_id, None);

    Ok(())
}

#[laravel::test]
async fn allocations_from_finished_transfers_can_be_claimed_again(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    enable_allocations(5).await?;
    let released = allocation(&f, 25571, None).await?;
    reserve_for_transfer(&released, "failed").await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_session_has("success", "Allocation added.");
    assert_eq!(
        Allocation::find_or_fail(released.id).await?.server_id,
        Some(f.server.id)
    );

    Ok(())
}

#[laravel::test]
async fn claiming_an_allocation_backfills_legacy_primary_allocation_ownership(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    enable_allocations(5).await?;
    let mut primary = f.allocation.clone();
    update!(primary { server_id: None::<i64> }).await?;
    allocation(&f, 25580, None).await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_session_has("success", "Allocation added.");
    assert_eq!(
        Allocation::find_or_fail(f.allocation.id).await?.server_id,
        Some(f.server.id)
    );

    Ok(())
}

#[laravel::test]
async fn server_with_its_own_limit_ignores_the_global_limit(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    enable_allocations(0).await?;
    let mut server = f.server.clone();
    update!(server {
        allocation_limit: Some(1)
    })
    .await?;
    let free = allocation(&f, 25591, None).await?;

    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_session_has("success", "Allocation added.");
    assert_eq!(Allocation::find_or_fail(free.id).await?.server_id, Some(f.server.id));

    Ok(())
}

#[laravel::test]
async fn server_owner_can_change_primary_allocation(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(SYNC_URL, ok());
    let second = allocation(&f, 25566, Some(f.server.id)).await?;

    app.patch(url(&f, "/primary"))
        .acting_as(&f.owner)
        .json(json!({ "allocation_id": second.id }))
        .await
        .assert_redirect()
        .assert_session_has(
            "success",
            "Primary allocation updated. skyportd saved the new server state.",
        );

    assert_eq!(Server::find_or_fail(f.server.id).await?.allocation_id, Some(second.id));
    http.assert_sent(|request| {
        is_sync_of(request, &f.server) && request.data()["server"]["allocation"]["port"] == 25566
    });

    app.patch(url(&f, "/primary"))
        .acting_as(&f.owner)
        .json(json!({ "allocation_id": second.id }))
        .await
        .assert_session_has("success", "Primary allocation unchanged.");
    http.assert_sent_count(1);

    Ok(())
}

#[laravel::test]
async fn primary_changes_warn_when_the_daemon_is_not_updated(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, laravel::http::client::response().status(500));
    let second = allocation(&f, 25566, Some(f.server.id)).await?;

    app.patch(url(&f, "/primary"))
        .acting_as(&f.owner)
        .json(json!({ "allocation_id": second.id }))
        .await
        .assert_session_has("success", "Primary allocation updated.")
        .assert_session_has(
            "warning",
            "skyportd could not be updated automatically. This server will need to be synced later.",
        );

    Ok(())
}

#[laravel::test]
async fn changing_primary_preserves_the_old_primary_allocation(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    let mut primary = f.allocation.clone();
    update!(primary { server_id: None::<i64> }).await?;
    let second = allocation(&f, 25566, Some(f.server.id)).await?;

    app.patch(url(&f, "/primary"))
        .acting_as(&f.owner)
        .json(json!({ "allocation_id": second.id }))
        .await
        .assert_redirect();

    assert_eq!(
        Allocation::find_or_fail(f.allocation.id).await?.server_id,
        Some(f.server.id)
    );
    app.get(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("allocations", 2);

    Ok(())
}

#[laravel::test]
async fn primary_allocation_input_is_validated(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let other = allocation(&f, 30000, None).await?;

    app.patch(url(&f, "/primary"))
        .acting_as(&f.owner)
        .json(json!({ "allocation_id": other.id }))
        .await
        .assert_status(422)
        .assert_json_path("message", "This allocation does not belong to this server.");
    app.patch(url(&f, "/primary"))
        .acting_as(&f.owner)
        .json(json!({}))
        .await
        .assert_status(422)
        .assert_json_path("errors.allocation_id.0", "Please select an allocation.");
    app.patch(url(&f, "/primary"))
        .acting_as(&f.owner)
        .json(json!({ "allocation_id": 999_999 }))
        .await
        .assert_status(422)
        .assert_json_path("errors.allocation_id.0", "The selected allocation is invalid.");

    Ok(())
}

#[laravel::test]
async fn server_owner_can_release_a_non_primary_allocation(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(SYNC_URL, ok());
    let second = allocation(&f, 25566, Some(f.server.id)).await?;

    app.delete(url(&f, &format!("/{}", second.id)))
        .acting_as(&f.owner)
        .await
        .assert_redirect()
        .assert_session_has("success", "Allocation released.");

    assert_eq!(Allocation::find_or_fail(second.id).await?.server_id, None);
    http.assert_sent(|request| is_sync_of(request, &f.server) && sync_ports(request) == vec![25565]);

    Ok(())
}

#[laravel::test]
async fn cannot_delete_the_primary_or_another_servers_allocation(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let other = allocation(&f, 30000, None).await?;

    app.delete(url(&f, &format!("/{}", f.allocation.id)))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .await
        .assert_status(422)
        .assert_json_path("message", "The primary allocation cannot be deleted.");
    app.delete(url(&f, &format!("/{}", other.id)))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .await
        .assert_status(422)
        .assert_json_path("message", "This allocation does not belong to this server.");
    app.delete(url(&f, "/999999"))
        .acting_as(&f.owner)
        .await
        .assert_status(404);

    Ok(())
}

#[laravel::test]
async fn old_owner_cannot_reclaim_reassigned_allocation(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon();
    // An administrator moved the server to another allocation and gave the old one to a victim.
    let replacement = allocation(&f, 25570, Some(f.server.id)).await?;
    let mut server = f.server.clone();
    update!(server {
        allocation_id: Some(replacement.id)
    })
    .await?;
    let (node_id, cargo_id, old_id) = (f.node.id, f.cargo.id, f.allocation.id);
    let victim = Server::factory()
        .state(move |server, _| server.node_id(node_id).cargo_id(cargo_id).allocation_id(Some(old_id)))
        .create()
        .await?;
    let mut old = f.allocation.clone();
    update!(old {
        server_id: Some(victim.id)
    })
    .await?;

    app.patch(url(&f, "/primary"))
        .acting_as(&f.owner)
        .json(json!({ "allocation_id": f.allocation.id }))
        .await
        .assert_status(422);

    assert_eq!(
        Server::find_or_fail(f.server.id).await?.allocation_id,
        Some(replacement.id)
    );
    assert_eq!(
        Server::find_or_fail(victim.id).await?.allocation_id,
        Some(f.allocation.id)
    );
    assert_eq!(
        Allocation::find_or_fail(f.allocation.id).await?.server_id,
        Some(victim.id)
    );
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn cannot_hijack_or_release_another_servers_primary_even_with_stale_server_id(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon();
    let stolen = allocation(&f, 25580, Some(f.server.id)).await?;
    let (node_id, cargo_id, stolen_id) = (f.node.id, f.cargo.id, stolen.id);
    let victim = Server::factory()
        .state(move |server, _| {
            server
                .node_id(node_id)
                .cargo_id(cargo_id)
                .allocation_id(Some(stolen_id))
                .status("running")
        })
        .create()
        .await?;

    app.get(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("allocations", 1)
        .equals("allocations.0.id", f.allocation.id);
    app.patch(url(&f, "/primary"))
        .acting_as(&f.owner)
        .json(json!({ "allocation_id": stolen.id }))
        .await
        .assert_status(422)
        .assert_json_path("message", "This allocation is assigned to another server.");
    app.delete(url(&f, &format!("/{}", stolen.id)))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .await
        .assert_status(422)
        .assert_json_path("message", "This allocation is assigned to another server.");

    assert_eq!(
        Server::find_or_fail(f.server.id).await?.allocation_id,
        Some(f.allocation.id)
    );
    assert_eq!(Server::find_or_fail(victim.id).await?.allocation_id, Some(stolen.id));
    assert_eq!(Allocation::find_or_fail(stolen.id).await?.server_id, Some(f.server.id));
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn viewing_allocations_does_not_mutate_allocation_ownership(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let mut primary = f.allocation.clone();
    update!(primary { server_id: None::<i64> }).await?;

    app.get(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("allocations", 1)
        .equals("allocations.0.id", f.allocation.id)
        .equals("allocations.0.is_primary", true);
    assert_eq!(Allocation::find_or_fail(f.allocation.id).await?.server_id, None);

    Ok(())
}

#[laravel::test]
async fn subuser_allocation_permissions_are_enforced(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    enable_allocations(5).await?;
    allocation(&f, 25590, None).await?;
    let second = allocation(&f, 25566, Some(f.server.id)).await?;
    let reader = subuser(&f, &["allocation.read"]).await?;
    let creator = subuser(&f, &["allocation.create"]).await?;
    let updater = subuser(&f, &["allocation.update"]).await?;
    let deleter = subuser(&f, &["allocation.delete"]).await?;

    app.post(url(&f, "")).acting_as(&reader).await.assert_status(403);
    app.patch(url(&f, "/primary"))
        .acting_as(&reader)
        .json(json!({}))
        .await
        .assert_status(403);
    app.delete(url(&f, &format!("/{}", second.id)))
        .acting_as(&updater)
        .await
        .assert_status(403);

    app.post(url(&f, ""))
        .acting_as(&creator)
        .await
        .assert_session_has("success", "Allocation added.");
    app.patch(url(&f, "/primary"))
        .acting_as(&updater)
        .json(json!({ "allocation_id": second.id }))
        .await
        .assert_status(302);
    app.patch(url(&f, "/primary"))
        .acting_as(&updater)
        .json(json!({ "allocation_id": f.allocation.id }))
        .await
        .assert_status(302);
    app.delete(url(&f, &format!("/{}", second.id)))
        .acting_as(&deleter)
        .await
        .assert_session_has("success", "Allocation released.");

    Ok(())
}

#[laravel::test]
async fn allocation_mutations_are_throttled(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;

    for _ in 0..20 {
        app.post(url(&f, "")).acting_as(&f.owner).await.assert_status(403);
    }
    app.post(url(&f, ""))
        .acting_as(&f.owner)
        .await
        .assert_too_many_requests();
    app.delete(url(&f, "/999999"))
        .acting_as(&f.owner)
        .await
        .assert_too_many_requests();
    app.get(url(&f, "")).acting_as(&f.owner).await.assert_ok();

    Ok(())
}
