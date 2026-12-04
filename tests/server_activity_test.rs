//! The per-server activity log: events skyportd reports through `POST /api/daemon/activity`, and
//! the server's activity page.

use app::config::skyport::PROTOCOL_VERSION;
use app::models::{Allocation, Node, NodeCredential, Server, ServerActivity, ServerUser, User};
use app::services::panel_version;
use app::support::hashing::sha256_hex;
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";
const SECRET: &str = "daemon-secret";

async fn node_with_secret(uuid: &str, secret: &str) -> laravel::Result<Node> {
    let node = create!(Node::factory() {
        daemon_uuid: Some(uuid.to_owned()),
    })
    .await?;
    create!(NodeCredential::factory() {
        node: &node,
        daemon_secret_hash: Some(sha256_hex(secret.as_bytes())),
    })
    .await?;
    Ok(node)
}

async fn server_on(node: &Node, owner: &User) -> laravel::Result<Server> {
    let allocation = create!(Allocation::factory() { node: node }).await?;
    create!(Server::factory() {
        node: node,
        user: owner,
        allocation_id: Some(allocation.id),
    })
    .await
}

fn report(events: Value) -> Value {
    json!({
        "uuid": UUID,
        "version": panel_version::current(),
        "protocol_version": PROTOCOL_VERSION,
        "events": events,
    })
}

async fn activity_of(server: &Server) -> laravel::Result<Vec<ServerActivity>> {
    ServerActivity::query()
        .filter(ServerActivity::server_id.eq(server.id))
        .order_by(ServerActivity::id)
        .get()
        .await
}

#[laravel::test]
async fn nodes_report_activity_for_their_own_servers(app: Application) -> laravel::Result<()> {
    let owner = User::factory().create().await?;
    let node = node_with_secret(UUID, SECRET).await?;
    let server = server_on(&node, &owner).await?;
    let other_node = node_with_secret("6ba7b810-9dad-11d1-80b4-00c04fd430c8", "other-secret").await?;
    let foreign = server_on(&other_node, &owner).await?;
    let now = laravel::now().timestamp().as_second();

    app.post("/api/daemon/activity")
        .token(SECRET)
        .json(report(json!([
            {
                "server_id": server.id,
                "user_id": owner.id,
                "event": "server:console.command",
                "ip": "203.0.113.9",
                "metadata": { "command": "say hi" },
                "timestamp": now,
            },
            {
                "server_id": server.id,
                "user_id": 999_999,
                "event": "server:sftp.write",
                "ip": "not an ip",
                "metadata": { "files": ["/server.properties"] },
                "timestamp": now,
            },
            { "server_id": server.id, "event": "server:made-up", "timestamp": now },
            { "server_id": foreign.id, "event": "server:power.start", "timestamp": now },
            { "nonsense": true },
        ])))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "ok": true, "recorded": 2 }));

    let entries = activity_of(&server).await?;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].event, "server:console.command");
    assert_eq!(entries[0].user_id, Some(owner.id));
    assert_eq!(entries[0].ip.as_deref(), Some("203.0.113.9"));
    assert_eq!(entries[0].properties, Some(json!({ "command": "say hi" })));
    assert_eq!(entries[1].user_id, None, "unknown users are dropped");
    assert_eq!(entries[1].ip, None, "malformed addresses are dropped");
    assert!(activity_of(&foreign).await?.is_empty());

    app.post("/api/daemon/activity")
        .token("wrong-secret")
        .json(report(json!([])))
        .await
        .assert_unauthorized();
    app.post("/api/daemon/activity")
        .json(report(json!([])))
        .await
        .assert_unauthorized();

    Ok(())
}

#[laravel::test]
async fn owners_see_their_servers_activity_without_addresses(app: Application) -> laravel::Result<()> {
    let owner = User::factory().create().await?;
    let node = node_with_secret(UUID, SECRET).await?;
    let server = server_on(&node, &owner).await?;
    create!(ServerActivity {
        server_id: server.id,
        user_id: Some(owner.id),
        event: "server:console.command",
        ip: Some("203.0.113.9".to_owned()),
        properties: Some(json!({ "command": "stop" })),
    })
    .await?;
    create!(ServerActivity {
        server_id: server.id,
        user_id: Some(owner.id),
        event: "client.servers.files.write",
        ip: Some("203.0.113.9".to_owned()),
        properties: Some(json!({ "description": "Saved a file", "impersonator_id": 1 })),
    })
    .await?;

    let page = format!("/server/{}/activity", server.id);
    app.get(&page)
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_inertia()
        .component("server/activity")
        .has_count("activity.data", 2)
        .equals("activity.data.0.description", "Saved a file")
        .equals("activity.data.0.source", "panel")
        .equals("activity.data.0.properties", json!({}))
        .equals("activity.data.0.ip", Value::Null)
        .equals("activity.data.1.description", "Sent a console command")
        .equals("activity.data.1.properties.command", "stop");

    app.get(format!("{page}?source=console"))
        .acting_as(&owner)
        .await
        .assert_inertia()
        .equals("filters.source", "console")
        .has_count("activity.data", 1)
        .equals("activity.data.0.event", "server:console.command");

    let admin = User::factory().admin().create().await?;
    app.get(&page)
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("activity.data.0.ip", "203.0.113.9");

    Ok(())
}

#[laravel::test]
async fn subusers_need_the_activity_permission(app: Application) -> laravel::Result<()> {
    let owner = User::factory().create().await?;
    let node = node_with_secret(UUID, SECRET).await?;
    let server = server_on(&node, &owner).await?;
    let page = format!("/server/{}/activity", server.id);

    let viewer = User::factory().create().await?;
    create!(ServerUser::factory() {
        server: &server,
        user: &viewer,
        email: viewer.email.clone(),
        permissions: json!(["activity.read"]),
    })
    .await?;
    let console_only = User::factory().create().await?;
    create!(ServerUser::factory() {
        server: &server,
        user: &console_only,
        email: console_only.email.clone(),
        permissions: json!(["control.console"]),
    })
    .await?;
    let stranger = User::factory().create().await?;

    app.get(&page).acting_as(&viewer).await.assert_ok();
    app.get(&page).acting_as(&console_only).await.assert_forbidden();
    app.get(&page).acting_as(&stranger).await.assert_forbidden();

    Ok(())
}
