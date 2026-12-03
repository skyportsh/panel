//! The Application API's locations, nodes and node allocations, ported from
//! `ApplicationApiTest.php` (CRUD, configuration token, allocation ranges and filters, allocation
//! validation), with the daemon push on node updates.

mod api_support;
mod client_support;

use api_support::*;
use app::models::{Allocation, Location, Node, NodeCredential, Server, ServerTransfer};
use app::testing::{DAEMON_TOKEN, admin, daemon_url, enrolled_node, fake_daemon};
use laravel::http::client;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::json;

async fn location(name: &str, country: &str) -> laravel::Result<Location> {
    let (name, country) = (name.to_owned(), country.to_owned());
    Location::factory()
        .state(move |location, _| location.name(name.clone()).country(country.clone()))
        .create()
        .await
}

async fn node_at(location: &Location, name: &str, fqdn: &str) -> laravel::Result<Node> {
    let (location_id, name, fqdn) = (location.id, name.to_owned(), fqdn.to_owned());
    Node::factory()
        .state(move |node, _| {
            node.location_id(location_id)
                .name(name.clone())
                .fqdn(fqdn.clone())
                .status("draft")
        })
        .create()
        .await
}

async fn allocation(node: &Node, ip: &str, port: i64) -> laravel::Result<Allocation> {
    let (node_id, ip) = (node.id, ip.to_owned());
    Allocation::factory()
        .state(move |allocation, _| {
            allocation
                .node_id(node_id)
                .bind_ip(ip.clone())
                .port(port)
                .ip_alias(Some("alias.example.com".to_owned()))
        })
        .create()
        .await
}

/// A server on `node` whose primary allocation is `primary` (`allocations.server_id` left empty).
async fn server_with_primary(node: &Node, primary: &Allocation) -> laravel::Result<Server> {
    let (node_id, allocation_id) = (node.id, primary.id);
    Server::factory()
        .state(move |server, _| server.node_id(node_id).allocation_id(Some(allocation_id)))
        .create()
        .await
}

// ---------------------------------------------------------------- locations

#[laravel::test]
async fn locations_are_listed_shown_and_searched(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.locations.read"]).await?;
    let frankfurt = location("Frankfurt", "DE").await?;
    let paris = location("Paris", "FR").await?;
    node_at(&frankfurt, "fra-1", "fra1.example.com").await?;
    node_at(&frankfurt, "fra-2", "fra2.example.com").await?;

    app.get(app_api("/locations"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("meta.pagination.total", 2)
        .assert_json_path("data.0.object", "location")
        .assert_json_path("data.0.attributes.id", frankfurt.id)
        .assert_json_path("data.0.attributes.name", "Frankfurt")
        .assert_json_path("data.0.attributes.country", "DE")
        .assert_json_path("data.0.attributes.nodes_count", 2)
        .assert_json_path("data.1.attributes.nodes_count", 0);
    app.get(app_api("/locations?search=Par"))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", paris.id);
    app.get(app_api(&format!("/locations/{}", frankfurt.id)))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "location")
        .assert_json_path("attributes.nodes_count", 2);
    app.get(app_api("/locations/999999"))
        .token(&token)
        .await
        .assert_not_found();

    let (_, nodes_only) = application_key(&admin, &["admin.nodes.read"]).await?;
    app.get(app_api("/locations"))
        .token(&nodes_only)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.locations.read"));

    Ok(())
}

#[laravel::test]
async fn locations_are_created_updated_and_deleted(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.locations.*"]).await?;

    let response = app
        .post(app_api("/locations"))
        .token(&token)
        .json(json!({ "name": "Frankfurt", "country": "DE" }))
        .await;
    response
        .assert_created()
        .assert_json_path("object", "location")
        .assert_json_path("attributes.name", "Frankfurt")
        .assert_json_missing_path("attributes.nodes_count");
    let id = response.json()["attributes"]["id"].as_i64().unwrap();

    let response = app
        .post(app_api("/locations"))
        .token(&token)
        .json(json!({ "name": "Frankfurt" }))
        .await;
    response
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "name")
        .assert_json_path("errors.0.detail", "That location name is already in use.")
        .assert_json_path("errors.1.source.field", "country")
        .assert_json_path("errors.1.detail", "Please choose a country.");

    app.patch(app_api(&format!("/locations/{id}")))
        .token(&token)
        .json(json!({ "name": "Frankfurt", "country": "Germany" }))
        .await
        .assert_ok()
        .assert_json_path("attributes.country", "Germany");
    let other = location("Paris", "FR").await?;
    app.patch(app_api(&format!("/locations/{id}")))
        .token(&token)
        .json(json!({ "name": "Paris", "country": "DE" }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "That location name is already in use.");
    app.patch(app_api(&format!("/locations/{id}")))
        .token(&token)
        .json(json!({ "name": "", "country": "DE" }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "Please enter a location name.");
    app.patch(app_api("/locations/999999"))
        .token(&token)
        .json(json!({ "name": "Ghost", "country": "DE" }))
        .await
        .assert_not_found();

    app.delete(app_api(&format!("/locations/{id}")))
        .token(&token)
        .await
        .assert_no_content();
    assert!(Location::find(id).await?.is_none());

    let third = location("Oslo", "NO").await?;
    app.delete(app_api("/locations/bulk"))
        .token(&token)
        .json(json!({ "ids": [other.id, third.id] }))
        .await
        .assert_ok()
        .assert_json_path("object", "bulk_location_deletion")
        .assert_json_path("attributes.deleted_count", 2);
    assert_eq!(Location::query().count().await?, 0);
    app.delete(app_api("/locations/bulk"))
        .token(&token)
        .json(json!({ "ids": [999999] }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "ids.0");
    app.delete(app_api("/locations/bulk"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "ids");

    let (_, reader) = application_key(&admin, &["admin.locations.read"]).await?;
    for (method, path) in [
        ("post", "/locations".to_owned()),
        ("patch", format!("/locations/{}", third.id)),
        ("delete", format!("/locations/{}", third.id)),
        ("delete", "/locations/bulk".to_owned()),
    ] {
        let request = match method {
            "post" => app.post(app_api(&path)),
            "patch" => app.patch(app_api(&path)),
            _ => app.delete(app_api(&path)),
        };
        request.token(&reader).json(json!({})).await.assert_forbidden();
    }

    Ok(())
}

// ---------------------------------------------------------------- nodes

#[laravel::test]
async fn nodes_are_listed_with_counts_filters_and_includes(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.nodes.read"]).await?;
    let frankfurt = location("Frankfurt", "DE").await?;
    let paris = location("Paris", "FR").await?;
    let fra = node_at(&frankfurt, "fra-1", "fra1.example.com").await?;
    let mut par = node_at(&paris, "par-1", "par1.example.com").await?;
    update!(par {
        status: "online",
        last_seen_at: laravel::now().timestamp()
    })
    .await?;
    let high = allocation(&fra, "0.0.0.0", 25570).await?;
    let low = allocation(&fra, "0.0.0.0", 25565).await?;
    server_with_primary(&fra, &low).await?;

    app.get(app_api("/nodes"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("data.0.object", "node")
        .assert_json_path("data.0.attributes.id", fra.id)
        .assert_json_path("data.0.attributes.location_id", frankfurt.id)
        .assert_json_path("data.0.attributes.fqdn", "fra1.example.com")
        .assert_json_path("data.0.attributes.status", "draft")
        .assert_json_path("data.0.attributes.connection_status", "draft")
        .assert_json_path("data.0.attributes.online", false)
        .assert_json_path("data.0.attributes.servers_count", 1)
        .assert_json_path("data.0.attributes.allocations_count", 2)
        .assert_json_missing_path("data.0.attributes.location")
        .assert_json_missing_path("data.0.attributes.allocations")
        .assert_json_path("data.1.attributes.connection_status", "online")
        .assert_json_path("data.1.attributes.online", true);

    app.get(app_api("/nodes?include=location,allocations"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("data.0.attributes.location.name", "Frankfurt")
        .assert_json_path("data.0.attributes.location.country", "DE")
        .assert_json_count_at("data.0.attributes.allocations", 2)
        .assert_json_path("data.0.attributes.allocations.0.id", low.id)
        .assert_json_path("data.0.attributes.allocations.0.is_assigned", true)
        .assert_json_path("data.0.attributes.allocations.1.id", high.id)
        .assert_json_path("data.0.attributes.allocations.1.is_assigned", false)
        .assert_json_count_at("data.1.attributes.allocations", 0);

    app.get(app_api(&format!("/nodes?location_id={}", paris.id)))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", par.id);
    app.get(app_api("/nodes?status=online"))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", par.id);
    app.get(app_api("/nodes?search=fra1"))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", fra.id);

    app.get(app_api(&format!("/nodes/{}", fra.id)))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.location.id", frankfurt.id)
        .assert_json_path("attributes.servers_count", 1)
        .assert_json_path("attributes.allocations_count", 2)
        .assert_json_missing_path("attributes.allocations");
    app.get(app_api(&format!("/nodes/{}?include=allocations", fra.id)))
        .token(&token)
        .await
        .assert_json_count_at("attributes.allocations", 2)
        .assert_json_path("attributes.allocations.0.port", 25565);
    app.get(app_api("/nodes/999999")).token(&token).await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn nodes_are_created_and_validated(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.nodes.create"]).await?;
    let frankfurt = location("Frankfurt", "DE").await?;

    let response = app
        .post(app_api("/nodes"))
        .token(&token)
        .json(json!({
            "name": "eu-node-1",
            "location_id": frankfurt.id,
            "fqdn": "eu1.example.com",
            "daemon_port": 2800,
            "sftp_port": 2022,
            "use_ssl": true,
        }))
        .await;
    response
        .assert_created()
        .assert_json_path("object", "node")
        .assert_json_path("attributes.name", "eu-node-1")
        .assert_json_path("attributes.use_ssl", true)
        .assert_json_path("attributes.sftp_port", 2022)
        .assert_json_path("attributes.status", "draft")
        .assert_json_path("attributes.location.name", "Frankfurt")
        .assert_json_missing_path("attributes.servers_count");
    let id = response.json()["attributes"]["id"].as_i64().unwrap();
    assert_eq!(Node::find_or_fail(id).await?.daemon_port, 2800);

    let response = app
        .post(app_api("/nodes"))
        .token(&token)
        .json(json!({
            "name": "eu-node-1",
            "location_id": 999999,
            "fqdn": "https://eu1.example.com:8080",
            "daemon_port": 0,
            "sftp_port": 70000,
        }))
        .await;
    response.assert_unprocessable();
    assert_eq!(
        error_fields(&response.json()),
        ["name", "location_id", "fqdn", "daemon_port", "sftp_port"]
    );
    response
        .assert_json_path("errors.1.detail", "Please choose a valid location.")
        .assert_json_path("errors.3.detail", "The daemon port must be between 1 and 65535.")
        .assert_json_path("errors.4.detail", "The SFTP port must be between 1 and 65535.");
    app.post(app_api("/nodes"))
        .token(&token)
        .json(json!({ "name": "eu-node-2", "location_id": frankfurt.id, "fqdn": "eu1.example.com", "daemon_port": 2800, "sftp_port": 2022 }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "fqdn")
        .assert_json_path("errors.0.detail", "That FQDN is already in use.");
    app.post(app_api("/nodes"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "Please enter a node name.");

    Ok(())
}

#[laravel::test]
async fn updating_a_node_pushes_its_configuration_to_skyportd(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.nodes.update"]).await?;
    let mut node = enrolled_node().await?;
    update!(node {
        fqdn: "node-01.example.com",
        daemon_port: 2800,
        use_ssl: false,
        status: "online"
    })
    .await?;
    let other_location = location("Paris", "FR").await?;
    let http = http.with(
        &daemon_url(&node, "/api/daemon/configuration/sync"),
        json!({ "ok": true }),
    );

    app.patch(app_api(&format!("/nodes/{}", node.id)))
        .token(&token)
        .json(json!({
            "name": "Updated Node",
            "location_id": other_location.id,
            "fqdn": "node-02.example.com",
            "daemon_port": 2900,
            "sftp_port": 3228,
            "use_ssl": true,
        }))
        .await
        .assert_ok()
        .assert_json_path("object", "node")
        .assert_json_path("attributes.name", "Updated Node")
        .assert_json_path("attributes.fqdn", "node-02.example.com")
        .assert_json_path("attributes.location.name", "Paris")
        .assert_json_path("meta.daemon_synced", true);

    // The daemon is told at its old address.
    http.assert_sent(|request| {
        request.url() == "http://node-01.example.com:2800/api/daemon/configuration/sync"
            && request.has_header("authorization", &format!("Bearer {DAEMON_TOKEN}"))
            && request.data()["fqdn"] == "node-02.example.com"
            && request.data()["daemon_port"] == 2900
            && request.data()["sftp_port"] == 3228
            && request.data()["use_ssl"] == true
            && request.data()["name"] == "Updated Node"
            && request.data()["location_name"] == "Paris"
            && request.data()["location_country"] == "FR"
            && request.data()["protocol_version"] == 3
            && request.data()["uuid"] == "11111111-2222-3333-4444-555555555555"
    });
    let updated = Node::find_or_fail(node.id).await?;
    assert_eq!(updated.daemon_port, 2900);
    assert!(updated.use_ssl);

    // Its own name and FQDN aren't clashes; another node's are.
    let other = node_at(&other_location, "other", "other.example.com").await?;
    let response = app
        .patch(app_api(&format!("/nodes/{}", node.id)))
        .token(&token)
        .json(json!({ "name": "other", "location_id": other_location.id, "fqdn": "other.example.com", "daemon_port": 2900, "sftp_port": 3228 }))
        .await;
    response.assert_unprocessable();
    assert_eq!(error_fields(&response.json()), ["name", "fqdn"]);
    app.patch(app_api(&format!("/nodes/{}", other.id)))
        .token(&application_key(&admin, &["admin.nodes.read"]).await?.1)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.nodes.update"));
    app.patch(app_api("/nodes/999999"))
        .token(&token)
        .json(json!({}))
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn a_failed_node_push_reports_daemon_synced_false(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.nodes.update"]).await?;
    let node = enrolled_node().await?;
    let location = Location::find_or_fail(node.location_id).await?;
    let http = fake_daemon().with(
        &daemon_url(&node, "/api/daemon/configuration/sync"),
        client::response().status(500).json(json!({})),
    );
    let body = |name: &str, fqdn: &str| json!({ "name": name, "location_id": location.id, "fqdn": fqdn, "daemon_port": 2800, "sftp_port": 2022 });

    app.patch(app_api(&format!("/nodes/{}", node.id)))
        .token(&token)
        .json(body("Renamed", &node.fqdn))
        .await
        .assert_ok()
        .assert_json_path("meta.daemon_synced", false);
    http.assert_sent_count(1);
    assert_eq!(Node::find_or_fail(node.id).await?.name, "Renamed");

    // A node that never enrolled isn't called.
    let draft = node_at(&location, "draft", "draft.example.com").await?;
    app.patch(app_api(&format!("/nodes/{}", draft.id)))
        .token(&token)
        .json(body("Draft", "draft.example.com"))
        .await
        .assert_ok()
        .assert_json_path("meta.daemon_synced", false);
    http.assert_sent_count(1);

    Ok(())
}

#[laravel::test]
async fn nodes_are_deleted_and_issue_configuration_tokens(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.nodes.delete", "admin.nodes.configure"]).await?;
    let frankfurt = location("Frankfurt", "DE").await?;
    let node = node_at(&frankfurt, "fra-1", "fra1.example.com").await?;

    let response = app
        .post(app_api(&format!("/nodes/{}/configuration-token", node.id)))
        .token(&token)
        .await;
    response
        .assert_created()
        .assert_json_path("object", "node_configuration_token")
        .assert_json_path("attributes.node_id", node.id)
        .assert_json_path("attributes.status", "configured");
    let body = response.json();
    let issued = body["attributes"]["token"].as_str().unwrap();
    assert!(!issued.is_empty());
    assert!(body["attributes"]["expires_at"].as_str().is_some());
    assert_eq!(Node::find_or_fail(node.id).await?.status, "configured");
    let credential = NodeCredential::query()
        .filter(NodeCredential::node_id.eq(node.id))
        .first()
        .await?
        .expect("a credential was issued");
    assert_eq!(
        credential.enrollment_token_hash.as_deref(),
        Some(app::support::hashing::sha256_hex(issued.as_bytes()).as_str())
    );
    app.post(app_api("/nodes/999999/configuration-token"))
        .token(&token)
        .await
        .assert_not_found();

    app.delete(app_api(&format!("/nodes/{}", node.id)))
        .token(&token)
        .await
        .assert_no_content();
    assert!(Node::find(node.id).await?.is_none());

    let first = node_at(&frankfurt, "a", "a.example.com").await?;
    let second = node_at(&frankfurt, "b", "b.example.com").await?;
    app.delete(app_api("/nodes/bulk"))
        .token(&token)
        .json(json!({ "ids": [first.id, second.id] }))
        .await
        .assert_ok()
        .assert_json_path("object", "bulk_node_deletion")
        .assert_json_path("attributes.deleted_count", 2);
    app.delete(app_api("/nodes/bulk"))
        .token(&token)
        .json(json!({ "ids": [first.id] }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "ids.0");

    let (_, reader) = application_key(&admin, &["admin.nodes.read"]).await?;
    app.post(app_api(&format!("/nodes/{}/configuration-token", first.id)))
        .token(&reader)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.nodes.configure"));

    Ok(())
}

// ---------------------------------------------------------------- allocations

#[laravel::test]
async fn allocations_are_listed_by_port_with_filters(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.allocations.read"]).await?;
    let frankfurt = location("Frankfurt", "DE").await?;
    let node = node_at(&frankfurt, "fra-1", "fra1.example.com").await?;
    let other = node_at(&frankfurt, "fra-2", "fra2.example.com").await?;
    let free = allocation(&node, "10.0.0.5", 25566).await?;
    let primary = allocation(&node, "0.0.0.0", 25565).await?;
    let mut assigned = allocation(&node, "0.0.0.0", 25567).await?;
    allocation(&other, "0.0.0.0", 25565).await?;
    let server = server_with_primary(&node, &primary).await?;
    update!(assigned {
        server_id: Some(server.id)
    })
    .await?;

    app.get(app_api(&format!("/nodes/{}/allocations", node.id)))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 3)
        .assert_json_path("data.0.object", "allocation")
        .assert_json_path("data.0.attributes.id", primary.id)
        .assert_json_path("data.0.attributes.node_id", node.id)
        .assert_json_path("data.0.attributes.server_id", serde_json::Value::Null)
        .assert_json_path("data.0.attributes.is_assigned", true)
        .assert_json_path("data.1.attributes.id", free.id)
        .assert_json_path("data.1.attributes.is_assigned", false)
        .assert_json_path("data.1.attributes.ip_alias", "alias.example.com")
        .assert_json_path("data.2.attributes.server_id", server.id);

    app.get(app_api(&format!("/nodes/{}/allocations?status=free", node.id)))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", free.id);
    app.get(app_api(&format!("/nodes/{}/allocations?status=assigned", node.id)))
        .token(&token)
        .await
        .assert_json_count_at("data", 2);
    app.get(app_api(&format!("/nodes/{}/allocations?assigned=0", node.id)))
        .token(&token)
        .await
        .assert_json_count_at("data", 1);
    app.get(app_api(&format!("/nodes/{}/allocations?assigned=1", node.id)))
        .token(&token)
        .await
        .assert_json_count_at("data", 2);
    // An unknown status doesn't filter.
    app.get(app_api(&format!("/nodes/{}/allocations?status=other", node.id)))
        .token(&token)
        .await
        .assert_json_count_at("data", 3);
    app.get(app_api(&format!("/nodes/{}/allocations?search=10.0.0", node.id)))
        .token(&token)
        .await
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", free.id);
    app.get(app_api(&format!(
        "/nodes/{}/allocations?status=assigned&search=25567",
        node.id
    )))
    .token(&token)
    .await
    .assert_json_count_at("data", 1)
    .assert_json_path("data.0.attributes.id", assigned.id);
    app.get(app_api("/nodes/999999/allocations"))
        .token(&token)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn allocations_are_created_singly_or_by_range(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.allocations.*"]).await?;
    let frankfurt = location("Frankfurt", "DE").await?;
    let node = node_at(&frankfurt, "fra-1", "fra1.example.com").await?;
    let existing = allocation(&node, "0.0.0.0", 25566).await?;

    app.post(app_api(&format!("/nodes/{}/allocations", node.id)))
        .token(&token)
        .json(json!({ "mode": "range", "bind_ip": "0.0.0.0", "start_port": 25565, "end_port": 25567 }))
        .await
        .assert_created()
        .assert_json_path("object", "list")
        .assert_json_path("meta.created_count", 3)
        .assert_json_path("meta.pagination.mode", "collection")
        .assert_json_path("data.0.attributes.port", 25565)
        .assert_json_path("data.0.attributes.ip_alias", "fra1.example.com")
        .assert_json_path("data.1.attributes.id", existing.id)
        .assert_json_path("data.1.attributes.ip_alias", "alias.example.com")
        .assert_json_path("data.2.attributes.port", 25567);
    assert_eq!(
        Allocation::query()
            .filter(Allocation::node_id.eq(node.id))
            .count()
            .await?,
        3
    );

    app.post(app_api(&format!("/nodes/{}/allocations", node.id)))
        .token(&token)
        .json(json!({ "mode": "single", "bind_ip": "10.0.0.1", "ip_alias": "play.example.com", "port": 30000 }))
        .await
        .assert_created()
        .assert_json_path("meta.created_count", 1)
        .assert_json_path("data.0.attributes.bind_ip", "10.0.0.1")
        .assert_json_path("data.0.attributes.ip_alias", "play.example.com")
        .assert_json_path("data.0.attributes.is_assigned", false);

    Ok(())
}

#[laravel::test]
async fn allocation_requests_are_validated(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.allocations.*"]).await?;
    let frankfurt = location("Frankfurt", "DE").await?;
    let node = node_at(&frankfurt, "fra-1", "fra1.example.com").await?;
    let url = app_api(&format!("/nodes/{}/allocations", node.id));

    app.post(&url)
        .token(&token)
        .json(json!({ "mode": "single", "bind_ip": "not-an-ip-address", "port": 25565 }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "bind_ip");
    app.post(&url)
        .token(&token)
        .json(json!({ "mode": "range", "bind_ip": "0.0.0.0", "start_port": 20000, "end_port": 22000 }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "end_port")
        .assert_json_path(
            "errors.0.detail",
            "Allocation port range cannot exceed 1000 ports per request.",
        );
    app.post(&url)
        .token(&token)
        .json(json!({ "mode": "range", "bind_ip": "0.0.0.0", "start_port": 20010, "end_port": 20000 }))
        .await
        .assert_unprocessable()
        .assert_json_path(
            "errors.0.detail",
            "The ending port must be greater than or equal to the starting port.",
        );
    let response = app
        .post(&url)
        .token(&token)
        .json(json!({ "mode": "range", "bind_ip": "0.0.0.0" }))
        .await;
    response.assert_unprocessable();
    assert_eq!(error_fields(&response.json()), ["start_port", "end_port"]);
    app.post(&url)
        .token(&token)
        .json(json!({ "mode": "single", "bind_ip": "0.0.0.0" }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "port")
        .assert_json_path("errors.0.detail", "Please choose a port.");
    app.post(&url)
        .token(&token)
        .json(json!({ "mode": "many", "bind_ip": "0.0.0.0", "port": 70000 }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "mode")
        .assert_json_path("errors.1.source.field", "port");
    assert_eq!(Allocation::query().count().await?, 0);

    let (_, reader) = application_key(&admin, &["admin.allocations.read"]).await?;
    app.post(&url)
        .token(&reader)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.allocations.create"));

    Ok(())
}

#[laravel::test]
async fn allocations_in_use_are_never_deleted(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let (_, token) = application_key(&admin, &["admin.allocations.delete"]).await?;
    let frankfurt = location("Frankfurt", "DE").await?;
    let node = node_at(&frankfurt, "fra-1", "fra1.example.com").await?;
    let other = node_at(&frankfurt, "fra-2", "fra2.example.com").await?;
    let primary = allocation(&node, "0.0.0.0", 25565).await?;
    let mut assigned = allocation(&node, "0.0.0.0", 25566).await?;
    let reserved = allocation(&node, "0.0.0.0", 25567).await?;
    let free = allocation(&node, "0.0.0.0", 25568).await?;
    let foreign = allocation(&other, "0.0.0.0", 25569).await?;
    let server = server_with_primary(&node, &primary).await?;
    update!(assigned {
        server_id: Some(server.id)
    })
    .await?;
    let (server_id, reserved_id, node_id) = (server.id, reserved.id, node.id);
    ServerTransfer::factory()
        .state(move |transfer, _| {
            transfer
                .server_id(server_id)
                .target_node_id(node_id)
                .target_allocation_id(reserved_id)
                .status("transferring")
        })
        .create()
        .await?;
    let delete = |allocation: &Allocation| app_api(&format!("/nodes/{}/allocations/{}", node.id, allocation.id));

    for (allocation, detail) in [
        (
            &primary,
            "This allocation is assigned to a server and cannot be deleted.",
        ),
        (
            &assigned,
            "This allocation is assigned to a server and cannot be deleted.",
        ),
        (
            &reserved,
            "This allocation is reserved for an in-progress server transfer and cannot be deleted.",
        ),
        (&foreign, "This allocation does not belong to this node."),
    ] {
        app.delete(delete(allocation))
            .token(&token)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.code", "ValidationException")
            .assert_json_path("errors.0.source.field", "allocation")
            .assert_json_path("errors.0.detail", detail);
    }
    app.delete(delete(&free)).token(&token).await.assert_no_content();
    assert!(Allocation::find(free.id).await?.is_none());
    app.delete(app_api(&format!("/nodes/{}/allocations/999999", node.id)))
        .token(&token)
        .await
        .assert_not_found();

    // In bulk, one allocation in use stops them all.
    let spare = allocation(&node, "0.0.0.0", 25570).await?;
    app.delete(app_api(&format!("/nodes/{}/allocations/bulk", node.id)))
        .token(&token)
        .json(json!({ "ids": [spare.id, primary.id, assigned.id, reserved.id] }))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "allocation")
        .assert_json_path(
            "errors.0.detail",
            "3 allocations assigned to a server and cannot be deleted.",
        );
    app.delete(app_api(&format!("/nodes/{}/allocations/bulk", node.id)))
        .token(&token)
        .json(json!({ "ids": [spare.id, primary.id] }))
        .await
        .assert_unprocessable()
        .assert_json_path(
            "errors.0.detail",
            "1 allocation assigned to a server and cannot be deleted.",
        );
    assert!(Allocation::find(spare.id).await?.is_some());

    // Another node's allocations are skipped.
    app.delete(app_api(&format!("/nodes/{}/allocations/bulk", node.id)))
        .token(&token)
        .json(json!({ "ids": [spare.id, foreign.id] }))
        .await
        .assert_ok()
        .assert_json_path("object", "bulk_allocation_deletion")
        .assert_json_path("attributes.deleted_count", 1);
    assert!(Allocation::find(spare.id).await?.is_none());
    assert!(Allocation::find(foreign.id).await?.is_some());
    app.delete(app_api(&format!("/nodes/{}/allocations/bulk", node.id)))
        .token(&token)
        .json(json!({ "ids": ["abc"] }))
        .await
        .assert_unprocessable();

    let (_, reader) = application_key(&admin, &["admin.allocations.read"]).await?;
    app.delete(delete(&foreign))
        .token(&reader)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("admin.allocations.delete"));

    Ok(())
}
