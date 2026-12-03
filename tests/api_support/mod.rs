//! Shared fixtures for the Client API server resource tests: the client page fixture
//! (`client_support`) plus API keys. A test file declares `mod client_support; mod api_support;`.
#![allow(dead_code)]

use app::models::{Allocation, ApiKey, Server, User};
use app::services::api_keys::{self, NewApiKey};
use app::services::database_provisioner::FakeDatabaseProvisioner;
use laravel::Application;
use laravel::container::Inject;
use laravel::model::update;

use crate::client_support::{Fixture, fixture_with_status};

/// Issues a Client key for `user` with `permissions`, scoped to `allowed_servers` when given.
pub async fn issue(user: &User, permissions: &[&str], allowed_servers: Option<Vec<i64>>) -> laravel::Result<String> {
    let (_, token) = api_keys::create(
        user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Key".to_owned(),
            permissions: permissions.iter().map(|permission| (*permission).to_owned()).collect(),
            allowed_servers,
            ..NewApiKey::default()
        },
    )
    .await?
    .expect("the key is valid");
    Ok(token)
}

/// `clientApiFixture`: a running server with backup and database limits of 3 and an allocation
/// limit of 5, and a full (`*`) Client key for its owner.
pub async fn api_fixture() -> laravel::Result<(Fixture, String)> {
    let f = fixture_with_status("running").await?;
    let mut server = f.server.clone();
    update!(server {
        backup_limit: 3,
        database_limit: 3,
        allocation_limit: Some(5),
        docker_image: Some("ghcr.io/java:21".to_owned())
    })
    .await?;
    let token = issue(&f.owner, &["*"], None).await?;

    Ok((Fixture { server, ..f }, token))
}

/// `/api/v1/client/servers/{server}{path}`.
pub fn api(f: &Fixture, path: &str) -> String {
    format!("/api/v1/client/servers/{}{path}", f.server.id)
}

/// Another server of the fixture's owner on the same node, with its own primary allocation.
pub async fn sibling(f: &Fixture, name: &str, port: i64) -> laravel::Result<Server> {
    let node_id = f.node.id;
    let mut allocation = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).bind_ip("203.0.113.10").port(port))
        .create()
        .await?;
    let (owner_id, cargo_id, allocation_id, name) = (f.owner.id, f.cargo.id, allocation.id, name.to_owned());
    let server = Server::factory()
        .state(move |server, _| {
            server
                .node_id(node_id)
                .cargo_id(cargo_id)
                .user_id(owner_id)
                .allocation_id(Some(allocation_id))
                .name(name.clone())
                .status("offline")
        })
        .create()
        .await?;
    update!(allocation {
        server_id: Some(server.id)
    })
    .await?;
    Ok(server)
}

/// A free allocation on the fixture's node.
pub async fn free_allocation(f: &Fixture, port: i64) -> laravel::Result<Allocation> {
    let node_id = f.node.id;
    Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).bind_ip("0.0.0.0").port(port))
        .create()
        .await
}

/// An application whose database provisioner is a [`FakeDatabaseProvisioner`].
pub fn with_fake_provisioner() -> Application {
    app::testing::configure()
        .with_services(|app| {
            FakeDatabaseProvisioner::register(app);
        })
        .create()
}

pub async fn provisioner() -> laravel::Result<Inject<FakeDatabaseProvisioner>> {
    laravel::resolve::<FakeDatabaseProvisioner>().await
}

/// The detail of a key lacking a route's permission (`RequireApiPermission`).
pub fn key_lacks(permission: &str) -> String {
    format!("This API key does not have the required permission ({permission}).")
}

pub const NOT_SCOPED: &str = "This API key is not authorized to access this server.";
pub const USER_DENIED: &str = "You do not have permission to perform this action.";
pub const UNAUTHORIZED: &str = "This action is unauthorized.";

/// Another owner's server on another (unenrolled) node, for cross-tenant checks.
pub async fn foreign_fixture() -> laravel::Result<Fixture> {
    use app::models::{Cargo, Node};

    let node = Node::factory().create().await?;
    let cargo = Cargo::factory()
        .state(|cargo, _| cargo.docker_images(Some(serde_json::json!({ "Java 21": "ghcr.io/java:21" }))))
        .create()
        .await?;
    let node_id = node.id;
    let mut allocation = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id))
        .create()
        .await?;
    let owner = app::testing::user().await?;
    let (cargo_id, owner_id, allocation_id) = (cargo.id, owner.id, allocation.id);
    let server = Server::factory()
        .state(move |server, _| {
            server
                .node_id(node_id)
                .cargo_id(cargo_id)
                .user_id(owner_id)
                .allocation_id(Some(allocation_id))
                .name("Foreign")
                .status("running")
        })
        .create()
        .await?;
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

/// Issues an Application key for the admin `user` with `permissions`.
pub async fn application_key(user: &User, permissions: &[&str]) -> laravel::Result<(ApiKey, String)> {
    Ok(api_keys::create(
        user,
        ApiKey::TYPE_APPLICATION,
        NewApiKey {
            name: "Application key".to_owned(),
            permissions: permissions.iter().map(|permission| (*permission).to_owned()).collect(),
            ..NewApiKey::default()
        },
    )
    .await?
    .expect("the key is valid"))
}

/// `/api/v1/application{path}`.
pub fn app_api(path: &str) -> String {
    format!("/api/v1/application{path}")
}

/// The `source.field` of every error in an API error body.
pub fn error_fields(body: &serde_json::Value) -> Vec<String> {
    body["errors"]
        .as_array()
        .map(|errors| {
            errors
                .iter()
                .filter_map(|error| error["source"]["field"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}
