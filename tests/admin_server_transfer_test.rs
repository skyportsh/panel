//! Starting and cancelling server transfers from the admin area, ported from
//! `ServerTransferControllersTest.php` (the `admin.servers.transfer` and
//! `admin.servers.transfer.cancel` routes).

mod client_support;

use app::models::{Allocation, Node, NodeCredential, Server, ServerTransfer};
use app::testing::{DAEMON_TOKEN, admin, fake_daemon};
use client_support::*;
use laravel::http::client;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::json;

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

fn transfer_path(server: &Server, suffix: &str) -> String {
    format!("/admin/servers/{}/transfer{suffix}", server.id)
}

fn form(node: &Node, allocation: &Allocation) -> [(&'static str, String); 2] {
    [
        ("target_node_id", node.id.to_string()),
        ("target_allocation_id", allocation.id.to_string()),
    ]
}

async fn transfer_in(
    f: &Fixture,
    node: &Node,
    allocation: &Allocation,
    status: &str,
) -> laravel::Result<ServerTransfer> {
    create!(ServerTransfer::factory() {
        server: &f.server,
        source_node_id: f.node.id,
        target_node: node,
        target_allocation: allocation,
        status: status,
        progress: Some(45),
    })
    .await
}

#[laravel::test]
async fn non_admins_get_403_on_the_transfer_routes(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (node, allocation) = target(&f).await?;
    let http = fake_daemon();

    app.post(transfer_path(&f.server, ""))
        .acting_as(&f.owner)
        .form(form(&node, &allocation))
        .await
        .assert_forbidden();
    app.post(transfer_path(&f.server, "/cancel"))
        .acting_as(&f.owner)
        .await
        .assert_forbidden();
    app.post(transfer_path(&f.server, ""))
        .form(form(&node, &allocation))
        .await
        .assert_redirect_to("/login");

    assert_eq!(ServerTransfer::query().count().await?, 0);
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn transfer_requests_need_an_existing_target_node_and_allocation(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (node, allocation) = target(&f).await?;
    let admin = admin().await?;
    let http = fake_daemon();

    let node_id = node.id.to_string();
    let allocation_id = allocation.id.to_string();
    type Case<'a> = (Vec<(&'a str, &'a str)>, &'a [&'a str]);
    let cases: [Case<'_>; 5] = [
        (vec![], &["target_node_id", "target_allocation_id"]),
        (vec![("target_allocation_id", &allocation_id)], &["target_node_id"]),
        (vec![("target_node_id", &node_id)], &["target_allocation_id"]),
        (
            vec![("target_node_id", "999999"), ("target_allocation_id", &allocation_id)],
            &["target_node_id"],
        ),
        (
            vec![("target_node_id", &node_id), ("target_allocation_id", "999999")],
            &["target_allocation_id"],
        ),
    ];
    for (fields, errors) in cases {
        app.post(transfer_path(&f.server, ""))
            .acting_as(&admin)
            .from("/admin/servers")
            .form(fields)
            .await
            .assert_redirect_back_with_errors(errors);
    }

    assert_eq!(ServerTransfer::query().count().await?, 0);
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn admins_start_a_transfer_and_the_source_daemon_archives(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (node, allocation) = target(&f).await?;
    let admin = admin().await?;
    let http = fake_daemon().with(&server_url(&f, "/transfer"), ok());

    app.post(transfer_path(&f.server, ""))
        .acting_as(&admin)
        .from("/admin/servers")
        .form(form(&node, &allocation))
        .await
        .assert_redirect_to("/admin/servers")
        .assert_session_has("success", "Server transfer initiated.");

    let transfer = ServerTransfer::query()
        .filter(ServerTransfer::server_id.eq(f.server.id))
        .first()
        .await?
        .expect("a transfer");
    assert_eq!(transfer.status, "archiving");
    assert_eq!(transfer.source_node_id, f.node.id);
    assert_eq!(transfer.target_node_id, node.id);
    assert_eq!(transfer.target_allocation_id, allocation.id);
    assert_eq!(transfer.progress, Some(0));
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
async fn a_source_daemon_refusal_is_flashed_as_a_warning(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (node, allocation) = target(&f).await?;
    let admin = admin().await?;
    let _http = fake_daemon().with(
        &server_url(&f, "/transfer"),
        client::response()
            .status(500)
            .json(json!({ "message": "Insufficient disk space for archive." })),
    );

    app.post(transfer_path(&f.server, ""))
        .acting_as(&admin)
        .from("/admin/servers")
        .form(form(&node, &allocation))
        .await
        .assert_redirect_to("/admin/servers")
        .assert_session_has("warning", "Insufficient disk space for archive.");

    let transfer = ServerTransfer::query()
        .filter(ServerTransfer::server_id.eq(f.server.id))
        .first()
        .await?
        .expect("a transfer");
    assert_eq!(transfer.status, "failed");
    assert_eq!(transfer.error.as_deref(), Some("Insufficient disk space for archive."));
    assert_eq!(Server::find_or_fail(f.server.id).await?.status, "offline");

    Ok(())
}

#[laravel::test]
async fn transfers_to_an_offline_node_are_refused(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (mut node, allocation) = target(&f).await?;
    update!(node {
        status: "offline",
        last_seen_at: Some(laravel::now().timestamp() - 600.seconds())
    })
    .await?;
    let admin = admin().await?;
    let http = fake_daemon();

    app.post(transfer_path(&f.server, ""))
        .acting_as(&admin)
        .from("/admin/servers")
        .json(json!({ "target_node_id": node.id, "target_allocation_id": allocation.id }))
        .await
        .assert_unprocessable()
        .assert_json_path("message", "The target node is not online.");

    let show_path = format!("/admin/servers/{}?tab=transfer", f.server.id);
    app.post(transfer_path(&f.server, ""))
        .acting_as(&admin)
        .from(&show_path)
        .header("x-inertia", "true")
        .form(form(&node, &allocation))
        .await
        .assert_redirect_to(&show_path)
        .assert_invalid(&["transfer"]);

    app.get(transfer_path(&f.server, ""))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_json_path("transfer", serde_json::Value::Null);

    assert_eq!(ServerTransfer::query().count().await?, 0);
    assert_eq!(Server::find_or_fail(f.server.id).await?.status, "offline");
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn admins_cancel_an_active_transfer_on_both_daemons(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (node, allocation) = target(&f).await?;
    let admin = admin().await?;
    let http = fake_daemon()
        .with(&server_url(&f, "/transfer"), ok())
        .with(&format!("{TARGET_FQDN}:2800/api/daemon/servers/*"), ok());
    let mut server = f.server.clone();
    update!(server { status: "transferring" }).await?;
    let transfer = transfer_in(&f, &node, &allocation, "transferring").await?;

    app.post(transfer_path(&f.server, "/cancel"))
        .acting_as(&admin)
        .from("/admin/servers")
        .await
        .assert_redirect_to("/admin/servers")
        .assert_session_has("success", "Transfer cancelled.");

    let cancelled = ServerTransfer::find_or_fail(transfer.id).await?;
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(
        cancelled.error.as_deref(),
        Some("Transfer was cancelled by an administrator.")
    );
    assert_eq!(Server::find_or_fail(f.server.id).await?.status, "offline");
    for (fqdn, token) in [(NODE_FQDN, DAEMON_TOKEN), (TARGET_FQDN, "dst-callback-token")] {
        http.assert_sent(|request| {
            request
                .url()
                .ends_with(&format!("://{fqdn}:2800/api/daemon/servers/{}/transfer", f.server.id))
                && request.has_header("authorization", &format!("Bearer {token}"))
                && request.data()["action"] == "cancel"
                && request.data()["transfer_id"] == transfer.id
        });
    }

    Ok(())
}

#[laravel::test]
async fn cancelling_without_an_active_transfer_flashes_a_warning(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let (node, allocation) = target(&f).await?;
    let admin = admin().await?;
    let http = fake_daemon();

    for status in [None, Some("completed"), Some("failed"), Some("cancelled")] {
        let finished = match status {
            Some(status) => Some(transfer_in(&f, &node, &allocation, status).await?),
            None => None,
        };

        app.post(transfer_path(&f.server, "/cancel"))
            .acting_as(&admin)
            .from("/admin/servers")
            .await
            .assert_redirect_to("/admin/servers")
            .assert_session_has("warning", "No active transfer found.");

        if let Some(finished) = finished {
            assert_eq!(ServerTransfer::find_or_fail(finished.id).await?.status, status.unwrap());
            finished.delete().await?;
        }
    }
    http.assert_nothing_sent();

    Ok(())
}
