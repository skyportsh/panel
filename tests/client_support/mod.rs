//! Shared fixtures for the client server page tests (area B).
#![allow(dead_code)]

use app::models::{Allocation, Cargo, Node, Server, ServerUser, User};
use app::testing::enrolled_node;
use laravel::model::update;
use serde_json::{Value, json};

pub const NODE_FQDN: &str = "node.example.com";
pub const NODE_UUID: &str = "11111111-2222-3333-4444-555555555555";

/// An enrolled node at `https://node.example.com:2800`, a server `Alpha` on it owned by `owner`,
/// with a primary allocation `203.0.113.10:25565`.
pub struct Fixture {
    pub node: Node,
    pub cargo: Cargo,
    pub allocation: Allocation,
    pub owner: User,
    pub server: Server,
}

pub async fn fixture() -> laravel::Result<Fixture> {
    fixture_with_status("offline").await
}

pub async fn fixture_with_status(status: &str) -> laravel::Result<Fixture> {
    let mut node = enrolled_node().await?;
    update!(node {
        fqdn: NODE_FQDN,
        daemon_port: 2800,
        use_ssl: true
    })
    .await?;
    let cargo = Cargo::factory()
        .state(|cargo, _| {
            cargo.name("Paper").docker_images(Some(
                json!({ "Java 17": "ghcr.io/java:17", "Java 21": "ghcr.io/java:21" }),
            ))
        })
        .create()
        .await?;
    let node_id = node.id;
    let allocation = Allocation::factory()
        .state(move |allocation, _| {
            allocation
                .node_id(node_id)
                .bind_ip("203.0.113.10")
                .ip_alias(Some("play.example.test".to_owned()))
                .port(25565)
        })
        .create()
        .await?;
    let owner = app::testing::user().await?;
    let (cargo_id, owner_id, allocation_id, status) = (cargo.id, owner.id, allocation.id, status.to_owned());
    let server = Server::factory()
        .state(move |server, _| {
            server
                .node_id(node_id)
                .cargo_id(cargo_id)
                .user_id(owner_id)
                .allocation_id(Some(allocation_id))
                .name("Alpha")
                .status(status.clone())
        })
        .create()
        .await?;
    let mut allocation = allocation;
    update!(allocation {
        server_id: Some(server.id)
    })
    .await?;

    Ok(Fixture {
        node,
        cargo,
        allocation,
        owner,
        server,
    })
}

/// Gives `user` access to `server` as a subuser with `permissions`.
pub async fn share(server: &Server, user: &User, permissions: &[&str]) -> laravel::Result<ServerUser> {
    let (server_id, user_id, email, permissions) = (server.id, user.id, user.email.clone(), json!(permissions));
    ServerUser::factory()
        .state(move |subuser, _| {
            subuser
                .server_id(server_id)
                .user_id(Some(user_id))
                .email(email.clone())
                .permissions(permissions.clone())
        })
        .create()
        .await
}

/// A subuser of the fixture's server with `permissions`.
pub async fn subuser(fixture: &Fixture, permissions: &[&str]) -> laravel::Result<User> {
    let user = app::testing::user().await?;
    share(&fixture.server, &user, permissions).await?;
    Ok(user)
}

/// The fake daemon URL pattern for a server endpoint of the fixture's node.
pub fn server_url(fixture: &Fixture, path: &str) -> String {
    format!("{NODE_FQDN}:2800/api/daemon/servers/{}{path}", fixture.server.id)
}

pub fn ok() -> Value {
    json!({ "ok": true })
}

/// The fake daemon URL pattern for the configuration sync endpoint.
pub const SYNC_URL: &str = "node.example.com:2800/api/daemon/servers/sync";

/// Whether a faked request was a configuration sync of the fixture's server.
pub fn is_sync_of(request: &laravel::http::client::Request, server: &Server) -> bool {
    request.url() == "https://node.example.com:2800/api/daemon/servers/sync"
        && request.data()["server"]["id"] == server.id
}
