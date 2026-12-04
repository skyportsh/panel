//! Ports of `tests/Feature/Admin/{NodesTest,NodeAllocationsTest,DestroyAllocationTest}.php`,
//! `NodeCredentialHiddenTest.php` and the node parts of `NodeFqdnSecurityTest.php`.

use app::models::{Allocation, Location, Node, NodeCredential, Server, ServerTransfer};
use app::support::hashing::sha256_hex;
use app::testing::{DAEMON_TOKEN, admin, daemon_url, enrolled_node, fake_daemon, user};
use laravel::http::client;
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::{SignedDuration, Timestamp};
use serde_json::{Value, json};

fn minutes_ago(minutes: i64) -> Timestamp {
    laravel::now().timestamp() - SignedDuration::from_mins(minutes)
}

fn node_form(name: &str, location: &Location, fqdn: &str) -> Vec<(&'static str, String)> {
    vec![
        ("name", name.to_owned()),
        ("location_id", location.id.to_string()),
        ("fqdn", fqdn.to_owned()),
        ("daemon_port", "2800".to_owned()),
        ("sftp_port", "3128".to_owned()),
        ("use_ssl", "0".to_owned()),
    ]
}

async fn node_at(location: &Location) -> laravel::Result<Node> {
    let location_id = location.id;
    Node::factory()
        .state(move |node, _| node.location_id(location_id))
        .create()
        .await
}

async fn allocation_on(node: &Node) -> laravel::Result<Allocation> {
    let node_id = node.id;
    Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id))
        .create()
        .await
}

async fn server_with_primary(node: &Node, allocation: &Allocation) -> laravel::Result<Server> {
    let (node_id, allocation_id) = (node.id, allocation.id);
    Server::factory()
        .state(move |server, _| server.node_id(node_id).allocation_id(Some(allocation_id)))
        .create()
        .await
}

#[laravel::test]
async fn non_admins_can_not_reach_nodes(app: Application) -> laravel::Result<()> {
    let user = user().await?;
    let location = Location::factory().create().await?;
    let node = node_at(&location).await?;
    let allocation = allocation_on(&node).await?;
    let path = format!("/admin/nodes/{}", node.id);

    app.get("/admin/nodes").acting_as(&user).await.assert_forbidden();
    app.post("/admin/nodes")
        .acting_as(&user)
        .form(node_form("Hack", &location, "hack.example.com"))
        .await
        .assert_forbidden();
    app.patch(&path)
        .acting_as(&user)
        .form(node_form("Hack", &location, "hack.example.com"))
        .await
        .assert_forbidden();
    app.post(format!("{path}/configure-token"))
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.post(format!("{path}/allocations"))
        .acting_as(&user)
        .form([("mode", "single"), ("bind_ip", "0.0.0.0"), ("port", "25565")])
        .await
        .assert_forbidden();
    app.delete(format!("{path}/allocations/{}", allocation.id))
        .acting_as(&user)
        .await
        .assert_forbidden();
    app.delete(format!("{path}/allocations/bulk-destroy"))
        .acting_as(&user)
        .json(json!({ "ids": [allocation.id] }))
        .await
        .assert_forbidden();
    app.delete(&path).acting_as(&user).await.assert_forbidden();
    app.delete("/admin/nodes/bulk-destroy")
        .acting_as(&user)
        .json(json!({ "ids": [node.id] }))
        .await
        .assert_forbidden();

    assert!(Node::find(node.id).await?.is_some());
    assert!(Allocation::find(allocation.id).await?.is_some());
    assert!(
        NodeCredential::query()
            .filter(NodeCredential::node_id.eq(node.id))
            .first()
            .await?
            .is_none()
    );

    Ok(())
}

#[laravel::test]
async fn admins_see_nodes_with_their_status_and_allocations(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let location = Location::factory().create().await?;
    let seen = minutes_ago(0);
    let location_id = location.id;
    let node = Node::factory()
        .state(move |node, _| {
            node.location_id(location_id)
                .daemon_uuid(Some("550e8400-e29b-41d4-a716-446655440000".to_owned()))
                .daemon_version(Some("1.2.3".to_owned()))
                .last_seen_at(Some(seen))
                .status("online")
        })
        .create()
        .await?;
    let node_id = node.id;
    let high = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).port(30001))
        .create()
        .await?;
    let low = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).port(30000))
        .create()
        .await?;
    server_with_primary(&node, &high).await?;

    app.get("/admin/nodes")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/nodes")
        .has_count("nodes.data", 1)
        .has_count("locations", 1)
        .equals("locations.0.name", location.name.as_str())
        .has("filters");

    app.get("/admin/nodes")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("nodes.data", 1)
        .equals("nodes.data.0.name", node.name.as_str())
        .equals("nodes.data.0.daemon_version", "1.2.3")
        .equals("nodes.data.0.connection_status", "online")
        .equals("nodes.data.0.last_seen_at", app::support::time::iso8601(&seen))
        .equals("nodes.data.0.location.name", location.name.as_str())
        .equals("nodes.data.0.allocations.0.id", low.id)
        .equals("nodes.data.0.allocations.0.is_assigned", false)
        .equals("nodes.data.0.allocations.1.id", high.id)
        .equals("nodes.data.0.allocations.1.is_assigned", true);

    // Three minutes of silence is offline; draft and configured nodes say so.
    let mut node = Node::find_or_fail(node.id).await?;
    update!(node {
        last_seen_at: Some(minutes_ago(3))
    })
    .await?;
    let page = app.get("/admin/nodes").acting_as(&admin).await;
    page.assert_inertia()
        .equals("nodes.data.0.connection_status", "offline");
    update!(node { status: "configured" }).await?;
    let page = app.get("/admin/nodes").acting_as(&admin).await;
    page.assert_inertia()
        .equals("nodes.data.0.connection_status", "configured");

    Ok(())
}

#[laravel::test]
async fn admins_search_and_page_through_nodes(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let berlin = Location::factory()
        .state(|location, _| location.name("Berlin").country("Germany"))
        .create()
        .await?;
    let berlin_id = berlin.id;
    Node::factory()
        .state(move |node, _| {
            node.location_id(berlin_id)
                .name("Berlin 01")
                .fqdn("berlin-01.example.com")
        })
        .create()
        .await?;
    Node::factory()
        .state(|node, _| node.name("Tokyo 01").fqdn("tokyo-01.example.com"))
        .create()
        .await?;

    for search in ["Berlin", "germany", "berlin-01.example"] {
        app.get(format!("/admin/nodes?search={search}"))
            .acting_as(&admin)
            .await
            .assert_inertia()
            .has_count("nodes.data", 1)
            .equals("nodes.data.0.name", "Berlin 01");
    }

    for number in 1..=11_i64 {
        let updated_at = minutes_ago(20 - number);
        Node::factory()
            .state(move |node, _| {
                node.location_id(berlin_id)
                    .name(format!("Node {number}"))
                    .updated_at(Some(updated_at))
            })
            .create()
            .await?;
    }
    app.get("/admin/nodes?search=Node&page=2")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("nodes.current_page", 2)
        .equals("nodes.last_page", 2)
        .equals("nodes.total", 11)
        .has_count("nodes.data", 1)
        .equals("nodes.data.0.name", "Node 1");

    Ok(())
}

#[laravel::test]
async fn admins_create_nodes(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let location = Location::factory().create().await?;

    app.post("/admin/nodes")
        .acting_as(&admin)
        .form([
            ("name", "Amsterdam 01"),
            ("location_id", location.id.to_string().as_str()),
            ("fqdn", "amsterdam-01.example.com"),
            ("daemon_port", "2800"),
            ("sftp_port", "3128"),
            ("use_ssl", "1"),
        ])
        .await
        .assert_redirect()
        .assert_session_has("success", "Node created.");

    let node = Node::query()
        .filter(Node::name.eq("Amsterdam 01"))
        .first()
        .await?
        .expect("the node should exist");
    assert_eq!(node.location_id, location.id);
    assert!(node.use_ssl);

    app.post("/admin/nodes")
        .acting_as(&admin)
        .from("/admin/nodes")
        .form([
            ("name", "Amsterdam 01"),
            ("location_id", "999999"),
            ("fqdn", "amsterdam-01.example.com"),
            ("daemon_port", "0"),
            ("sftp_port", "70000"),
        ])
        .await
        .assert_redirect_back_with_errors(&["name", "location_id", "fqdn", "daemon_port", "sftp_port"])
        .assert_session_has("errors.default.location_id.0", "Please choose a valid location.")
        .assert_session_has("errors.default.fqdn.0", "That FQDN is already in use.")
        .assert_session_has(
            "errors.default.daemon_port.0",
            "The daemon port must be between 1 and 65535.",
        )
        .assert_session_has(
            "errors.default.sftp_port.0",
            "The SFTP port must be between 1 and 65535.",
        );

    app.post("/admin/nodes")
        .acting_as(&admin)
        .from("/admin/nodes")
        .form([
            ("name", ""),
            ("location_id", ""),
            ("fqdn", ""),
            ("daemon_port", "2800"),
            ("sftp_port", "3128"),
        ])
        .await
        .assert_redirect_back_with_errors(&["name", "location_id", "fqdn"])
        .assert_session_has("errors.default.name.0", "Please enter a node name.")
        .assert_session_has("errors.default.location_id.0", "Please choose a location.")
        .assert_session_has("errors.default.fqdn.0", "Please enter the node FQDN.");

    Ok(())
}

#[laravel::test]
async fn updating_a_node_pushes_its_configuration_to_skyportd(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let mut node = enrolled_node().await?;
    update!(node {
        fqdn: "node-01.example.com",
        daemon_port: 2800,
        use_ssl: false,
        status: "online"
    })
    .await?;
    let other_location = Location::factory().create().await?;
    let http = http.with(
        &daemon_url(&node, "/api/daemon/configuration/sync"),
        json!({ "ok": true }),
    );

    app.patch(format!("/admin/nodes/{}", node.id))
        .acting_as(&admin)
        .form([
            ("name", "Updated Node"),
            ("location_id", other_location.id.to_string().as_str()),
            ("fqdn", "node-01.example.com"),
            ("daemon_port", "2900"),
            ("sftp_port", "3228"),
            ("use_ssl", "0"),
        ])
        .await
        .assert_redirect()
        .assert_session_has("success", "Node updated. skyportd applied the new configuration.")
        .assert_session_missing("warning");

    http.assert_sent(|request| {
        request.url() == "http://node-01.example.com:2800/api/daemon/configuration/sync"
            && request.has_header("authorization", &format!("Bearer {DAEMON_TOKEN}"))
            && request.data()["daemon_port"] == 2900
            && request.data()["sftp_port"] == 3228
            && request.data()["name"] == "Updated Node"
            && request.data()["location_name"] == other_location.name.as_str()
            && request.data()["uuid"] == "11111111-2222-3333-4444-555555555555"
    });

    let updated = Node::find_or_fail(node.id).await?;
    assert_eq!(updated.name, "Updated Node");
    assert_eq!(updated.location_id, other_location.id);
    assert_eq!(updated.daemon_port, 2900);
    assert_eq!(updated.sftp_port, 3228);
    assert!(!updated.use_ssl);

    // Its own name and FQDN aren't clashes; another node's are.
    let other = Node::factory().create().await?;
    app.patch(format!("/admin/nodes/{}", node.id))
        .acting_as(&admin)
        .from("/admin/nodes")
        .form(node_form(&other.name, &other_location, &other.fqdn))
        .await
        .assert_redirect_back_with_errors(&["name", "fqdn"]);

    Ok(())
}

#[laravel::test]
async fn a_failed_push_warns_that_the_node_needs_reconfiguring(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let node = enrolled_node().await?;
    let location = Location::find_or_fail(node.location_id).await?;
    let http = http.with(
        &daemon_url(&node, "/api/daemon/configuration/sync"),
        client::response().status(500).json(json!({})),
    );

    app.patch(format!("/admin/nodes/{}", node.id))
        .acting_as(&admin)
        .form(node_form("Updated Node", &location, &node.fqdn))
        .await
        .assert_redirect()
        .assert_session_has("success", "Node updated.")
        .assert_session_has(
            "warning",
            "skyportd could not be updated automatically. This node will need to be reconfigured.",
        );
    http.assert_sent_count(1);

    // A node that never enrolled isn't called at all.
    let draft = node_at(&location).await?;
    app.patch(format!("/admin/nodes/{}", draft.id))
        .acting_as(&admin)
        .form(node_form("Draft Node", &location, &draft.fqdn))
        .await
        .assert_session_has("success", "Node updated.")
        .assert_session_has(
            "warning",
            "skyportd could not be updated automatically. This node will need to be reconfigured.",
        );
    http.assert_sent_count(1);

    Ok(())
}

#[laravel::test]
async fn admins_issue_configuration_tokens(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let mut node = enrolled_node().await?;
    update!(node {
        status: "online",
        daemon_version: Some("1.0.0".to_owned())
    })
    .await?;

    let response = app
        .post(format!("/admin/nodes/{}/configure-token", node.id))
        .acting_as(&admin)
        .json(json!({}))
        .await;
    response
        .assert_ok()
        .assert_json_structure(json!(["token", "expires_at", "status"]))
        .assert_json_path("status", "configured");
    let token = response.json()["token"].as_str().unwrap_or_default().to_owned();
    assert_eq!(token.len(), 64);

    let node = Node::find_or_fail(node.id).await?;
    assert_eq!(node.status, "configured");
    assert_eq!(node.daemon_uuid, None);
    assert_eq!(node.daemon_version, None);
    let credential = NodeCredential::query()
        .filter(NodeCredential::node_id.eq(node.id))
        .first()
        .await?
        .expect("the credential should exist");
    assert_eq!(credential.enrollment_token_hash, Some(sha256_hex(token.as_bytes())));
    assert_eq!(credential.enrollment_used_at, None);
    assert!(credential.daemon_callback_token.is_none());
    assert!(
        credential
            .enrollment_expires_at
            .is_some_and(|expires| expires > laravel::now().timestamp())
    );

    // A node without a credential gets one.
    let fresh = Node::factory().create().await?;
    app.post(format!("/admin/nodes/{}/configure-token", fresh.id))
        .acting_as(&admin)
        .json(json!({}))
        .await
        .assert_ok();
    assert!(
        NodeCredential::query()
            .filter(NodeCredential::node_id.eq(fresh.id))
            .first()
            .await?
            .is_some_and(|credential| credential.enrollment_token_hash.is_some())
    );

    Ok(())
}

#[laravel::test]
async fn node_credential_secrets_are_never_serialized(_app: Application) -> laravel::Result<()> {
    let node = enrolled_node().await?;
    let mut credential = NodeCredential::query()
        .filter(NodeCredential::node_id.eq(node.id))
        .first()
        .await?
        .expect("the credential should exist");
    update!(credential {
        enrollment_token_hash: Some("a".repeat(64)),
        daemon_secret_hash: Some("b".repeat(64)),
    })
    .await?;

    let serialized = serde_json::to_string(&credential)?;
    assert!(!serialized.contains(DAEMON_TOKEN));
    assert!(!serialized.contains(&"a".repeat(64)));
    assert!(!serialized.contains(&"b".repeat(64)));
    for key in ["daemon_callback_token", "daemon_secret_hash", "enrollment_token_hash"] {
        assert!(!serialized.contains(key), "{key}");
    }

    Ok(())
}

#[laravel::test]
async fn admins_delete_and_bulk_delete_nodes(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = Node::factory().create().await?;

    app.delete(format!("/admin/nodes/{}", node.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", "Node deleted.");
    assert!(Node::find(node.id).await?.is_none());

    let nodes = Node::factory().count(2).create().await?;
    let ids: Vec<i64> = nodes.iter().map(|node| node.id).collect();
    app.delete("/admin/nodes/bulk-destroy")
        .acting_as(&admin)
        .from("/admin/nodes")
        .json(json!({ "ids": ids }))
        .await
        .assert_session_has("success", "2 nodes deleted.");
    assert_eq!(Node::query().filter(Node::id.is_in(&ids)).count().await?, 0);

    Ok(())
}

// ---------------------------------------------------------------- FQDN security

const MALICIOUS_FQDNS: [&str; 31] = [
    "169.254.169.254:80/latest/meta-data/iam/security-credentials/#",
    "169.254.169.254:80/latest/meta-data/?",
    "169.254.169.254",
    "169.254.0.1",
    "0.0.0.0",
    "evil@169.254.169.254",
    "http://node.example.com",
    "node.example.com/api/evil",
    "node.example.com\\evil",
    "node.example.com:8080",
    "node.example.com#frag",
    "node.example.com?foo=bar",
    "node.example.com\nevil.com",
    "node.example.com\r\nX-Injected: 1",
    "node .example.com",
    "2852039166",
    "169.254.43518",
    "0xa9fea9fe",
    "0xa9.0xfe.0xa9.0xfe",
    "169.254.0xa9fe",
    "0251.0376.0251.0376",
    "999.999.999.999",
    "metadata",
    "metadata.google.internal",
    "metadata.goog",
    "instance-data.ec2.internal",
    "[::1]",
    "::1",
    "node.example.com.",
    "-node.example.com",
    "node%2eexample.com",
];

#[laravel::test]
async fn nodes_reject_malicious_fqdns(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let location = Location::factory().create().await?;
    let location_id = location.id;
    let node = Node::factory()
        .state(move |node, _| node.location_id(location_id).fqdn("safe-node.example.com"))
        .create()
        .await?;

    for fqdn in MALICIOUS_FQDNS {
        app.post("/admin/nodes")
            .acting_as(&admin)
            .from("/admin/nodes")
            .form(node_form("Malicious Node", &location, fqdn))
            .await
            .assert_redirect_back_with_errors(&["fqdn"]);
        app.patch(format!("/admin/nodes/{}", node.id))
            .acting_as(&admin)
            .from("/admin/nodes")
            .form(node_form(&node.name, &location, fqdn))
            .await
            .assert_redirect_back_with_errors(&["fqdn"]);
    }

    assert!(
        Node::query()
            .filter(Node::name.eq("Malicious Node"))
            .first()
            .await?
            .is_none()
    );
    assert_eq!(Node::find_or_fail(node.id).await?.fqdn, "safe-node.example.com");

    Ok(())
}

#[laravel::test]
async fn nodes_accept_hostnames_and_ipv4_addresses(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let location = Location::factory().create().await?;

    for (index, fqdn) in [
        "node-01.example.com",
        "eu-west-1.nodes.skyport.sh",
        "localhost",
        "skyportd",
        "203.0.113.10",
        "192.168.1.50",
        "127.0.0.1",
    ]
    .into_iter()
    .enumerate()
    {
        app.post("/admin/nodes")
            .acting_as(&admin)
            .from("/admin/nodes")
            .form(node_form(&format!("Valid Node {index}"), &location, fqdn))
            .await
            .assert_redirect_back_without_errors();
        assert!(
            Node::query().filter(Node::fqdn.eq(fqdn)).first().await?.is_some(),
            "{fqdn}"
        );
    }

    Ok(())
}

#[laravel::test]
async fn a_poisoned_node_fqdn_is_never_called(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let admin = admin().await?;
    let mut node = enrolled_node().await?;
    // Written straight to the database, as an old or tampered row would be.
    update!(node {
        fqdn: "169.254.169.254:80/latest/meta-data/iam/security-credentials/#"
    })
    .await?;
    let location = Location::find_or_fail(node.location_id).await?;

    app.patch(format!("/admin/nodes/{}", node.id))
        .acting_as(&admin)
        .form(node_form("Fixed Node", &location, "fixed.example.com"))
        .await
        .assert_session_has("success", "Node updated.")
        .assert_session_has(
            "warning",
            "skyportd could not be updated automatically. This node will need to be reconfigured.",
        );
    http.assert_sent_count(0);

    Ok(())
}

// ---------------------------------------------------------------- allocations

#[laravel::test]
async fn admins_add_single_allocations_and_ranges(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = Node::factory()
        .state(|node, _| node.fqdn("node.example.com"))
        .create()
        .await?;
    let path = format!("/admin/nodes/{}/allocations", node.id);

    app.post(&path)
        .acting_as(&admin)
        .form([
            ("mode", "single"),
            ("bind_ip", "0.0.0.0"),
            ("ip_alias", ""),
            ("port", "25565"),
        ])
        .await
        .assert_redirect()
        .assert_session_has("success", "1 allocation created.");
    let single = Allocation::query()
        .filter(Allocation::node_id.eq(node.id))
        .first()
        .await?
        .expect("the allocation should exist");
    assert_eq!(single.port, 25565);
    assert_eq!(single.ip_alias.as_deref(), Some("node.example.com"));

    app.post(&path)
        .acting_as(&admin)
        .form([
            ("mode", "range"),
            ("bind_ip", "127.0.0.1"),
            ("ip_alias", "play.example.com"),
            ("start_port", "25565"),
            ("end_port", "25567"),
        ])
        .await
        .assert_session_has("success", "3 allocations created.");
    let ranged = Allocation::query()
        .filter(Allocation::node_id.eq(node.id))
        .filter(Allocation::bind_ip.eq("127.0.0.1"))
        .order_by(Allocation::port.asc())
        .get()
        .await?;
    assert_eq!(
        ranged.iter().map(|allocation| allocation.port).collect::<Vec<_>>(),
        [25565, 25566, 25567]
    );
    assert!(
        ranged
            .iter()
            .all(|allocation| allocation.ip_alias.as_deref() == Some("play.example.com"))
    );

    // Existing allocations are kept, not duplicated.
    app.post(&path)
        .acting_as(&admin)
        .form([("mode", "single"), ("bind_ip", "0.0.0.0"), ("port", "25565")])
        .await
        .assert_redirect();
    assert_eq!(
        Allocation::query()
            .filter(Allocation::node_id.eq(node.id))
            .count()
            .await?,
        4
    );

    Ok(())
}

#[laravel::test]
async fn allocation_requests_report_invalid_ports(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = Node::factory().create().await?;
    let path = format!("/admin/nodes/{}/allocations", node.id);

    type Fields<'a> = &'a [(&'a str, &'a str)];
    let cases: [(Fields, Fields); 4] = [
        (
            &[("mode", "single"), ("bind_ip", "0.0.0.0")],
            &[("port", "Please choose a port.")],
        ),
        (
            &[("mode", "range"), ("bind_ip", "0.0.0.0")],
            &[
                ("start_port", "Please choose a starting port."),
                ("end_port", "Please choose an ending port."),
            ],
        ),
        (
            &[
                ("mode", "range"),
                ("bind_ip", "0.0.0.0"),
                ("start_port", "2000"),
                ("end_port", "1999"),
            ],
            &[(
                "end_port",
                "The ending port must be greater than or equal to the starting port.",
            )],
        ),
        (
            &[
                ("mode", "range"),
                ("bind_ip", "0.0.0.0"),
                ("start_port", "2000"),
                ("end_port", "3000"),
            ],
            &[(
                "end_port",
                "Allocation port range cannot exceed 1000 ports per request.",
            )],
        ),
    ];
    for (form, errors) in cases {
        let fields: Vec<&str> = errors.iter().map(|(field, _)| *field).collect();
        let response = app
            .post(&path)
            .acting_as(&admin)
            .from("/admin/nodes")
            .form(form.to_vec())
            .await;
        response.assert_redirect_back_with_errors(&fields);
        for (field, message) in errors {
            response.assert_session_has(&format!("errors.default.{field}.0"), *message);
        }
    }

    app.post(&path)
        .acting_as(&admin)
        .from("/admin/nodes")
        .form([("mode", "both"), ("bind_ip", "not-an-ip"), ("port", "70000")])
        .await
        .assert_redirect_back_with_errors(&["mode", "bind_ip", "port"]);

    // A full range of 1000 ports is fine.
    app.post(&path)
        .acting_as(&admin)
        .form([
            ("mode", "range"),
            ("bind_ip", "0.0.0.0"),
            ("start_port", "2000"),
            ("end_port", "2999"),
        ])
        .await
        .assert_session_has("success", "1000 allocations created.");
    assert_eq!(
        Allocation::query()
            .filter(Allocation::node_id.eq(node.id))
            .count()
            .await?,
        1000
    );

    Ok(())
}

#[laravel::test]
async fn admins_delete_unassigned_allocations_only(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let location = Location::factory().create().await?;
    let node = node_at(&location).await?;
    let other_node = node_at(&location).await?;
    let free = allocation_on(&node).await?;
    let primary = allocation_on(&node).await?;
    let server = server_with_primary(&node, &primary).await?;
    let server_id = server.id;
    let node_id = node.id;
    let extra = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).server_id(Some(server_id)))
        .create()
        .await?;
    let reserved = allocation_on(&node).await?;
    let reserved_id = reserved.id;
    let other_server = Server::factory().create().await?;
    let other_server_id = other_server.id;
    let source_node_id = other_server.node_id;
    ServerTransfer::factory()
        .state(move |transfer, _| {
            transfer
                .server_id(other_server_id)
                .source_node_id(source_node_id)
                .target_node_id(node_id)
                .target_allocation_id(reserved_id)
                .status("transferring")
        })
        .create()
        .await?;

    for (allocation, message) in [
        (
            &primary,
            "This allocation is assigned to a server and cannot be deleted.",
        ),
        (&extra, "This allocation is assigned to a server and cannot be deleted."),
        (
            &reserved,
            "This allocation is reserved for an in-progress server transfer and cannot be deleted.",
        ),
    ] {
        app.delete(format!("/admin/nodes/{}/allocations/{}", node.id, allocation.id))
            .acting_as(&admin)
            .from("/admin/nodes")
            .await
            .assert_redirect_back_with_errors(&["allocation"])
            .assert_session_has("errors.default.allocation.0", message);
        assert!(Allocation::find(allocation.id).await?.is_some());
    }

    app.delete(format!("/admin/nodes/{}/allocations/{}", other_node.id, free.id))
        .acting_as(&admin)
        .from("/admin/nodes")
        .await
        .assert_redirect_back_with_errors(&["allocation"])
        .assert_session_has(
            "errors.default.allocation.0",
            "This allocation does not belong to this node.",
        );

    app.delete(format!("/admin/nodes/{}/allocations/{}", node.id, free.id))
        .acting_as(&admin)
        .await
        .assert_redirect()
        .assert_session_has("success", "Allocation deleted.");
    assert!(Allocation::find(free.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn bulk_allocation_deletes_are_all_or_nothing_and_node_scoped(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let location = Location::factory().create().await?;
    let node = node_at(&location).await?;
    let other_node = node_at(&location).await?;
    let path = format!("/admin/nodes/{}/allocations/bulk-destroy", node.id);

    let first = allocation_on(&node).await?;
    let primary = allocation_on(&node).await?;
    let server = server_with_primary(&node, &primary).await?;
    let (node_id, server_id) = (node.id, server.id);
    let extra = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).server_id(Some(server_id)))
        .create()
        .await?;

    app.delete(&path)
        .acting_as(&admin)
        .from("/admin/nodes")
        .json(json!({ "ids": [first.id, primary.id, extra.id] }))
        .await
        .assert_invalid(&["allocation"]);
    app.delete(&path)
        .acting_as(&admin)
        .from("/admin/nodes")
        .form([("ids[]", first.id.to_string()), ("ids[]", extra.id.to_string())])
        .await
        .assert_redirect_back_with_errors(&["allocation"])
        .assert_session_has(
            "errors.default.allocation.0",
            "1 allocation assigned to a server and cannot be deleted.",
        );
    assert!(Allocation::find(first.id).await?.is_some());

    let second = allocation_on(&node).await?;
    let third = allocation_on(&node).await?;
    let elsewhere = allocation_on(&other_node).await?;
    app.delete(&path)
        .acting_as(&admin)
        .from("/admin/nodes")
        .json(json!({ "ids": [first.id, second.id, third.id, elsewhere.id] }))
        .await
        .assert_session_has("success", "3 allocations deleted.");
    for allocation in [&first, &second, &third] {
        assert!(Allocation::find(allocation.id).await?.is_none());
    }
    assert!(Allocation::find(elsewhere.id).await?.is_some());

    app.delete(&path)
        .acting_as(&admin)
        .json(json!({ "ids": [999_999] }))
        .await
        .assert_invalid(&["ids.0"]);

    Ok(())
}

#[laravel::test]
async fn bulk_allocation_deletes_keep_allocations_reserved_by_a_transfer(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let location = Location::factory().create().await?;
    let node = node_at(&location).await?;
    let free = allocation_on(&node).await?;
    let reserved = allocation_on(&node).await?;
    let other_server = Server::factory().create().await?;
    let (node_id, reserved_id, other_server_id, source_node_id) =
        (node.id, reserved.id, other_server.id, other_server.node_id);
    ServerTransfer::factory()
        .state(move |transfer, _| {
            transfer
                .server_id(other_server_id)
                .source_node_id(source_node_id)
                .target_node_id(node_id)
                .target_allocation_id(reserved_id)
                .status("transferring")
        })
        .create()
        .await?;

    app.delete(format!("/admin/nodes/{}/allocations/bulk-destroy", node.id))
        .acting_as(&admin)
        .from("/admin/nodes")
        .json(json!({ "ids": [free.id, reserved.id] }))
        .await
        .assert_invalid(&["allocation"])
        .assert_json_path(
            "errors.allocation.0",
            "1 allocation assigned to a server and cannot be deleted.",
        );
    assert!(Allocation::find(free.id).await?.is_some());
    assert!(Allocation::find(reserved.id).await?.is_some());

    Ok(())
}

// ---------------------------------------------------------------- record page

#[laravel::test]
async fn admins_see_a_nodes_record_page(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let location = Location::factory().create().await?;
    let mut node = node_at(&location).await?;
    update!(node {
        memory_mib: 8192,
        memory_overallocate: 50,
        system_info: Some(json!({ "os": "Debian GNU/Linux 12", "cpu_threads": 8 }))
    })
    .await?;
    let allocation = allocation_on(&node).await?;
    let server = server_with_primary(&node, &allocation).await?;

    app.get(format!("/admin/nodes/{}?tab=servers", node.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("admin/nodes/show")
        .equals("node.name", node.name.as_str())
        .equals("node.memory_mib", 8192)
        .equals("node.maintenance_mode", false)
        .equals("node.system_info.os", "Debian GNU/Linux 12")
        .equals("tab", "servers")
        .has_count("servers", 1)
        .equals("servers.0.id", server.id)
        .equals("usage.memory_mib", server.memory_mib)
        .equals("usage.memory_ceiling", 12288)
        .equals("usage.disk_ceiling", Value::Null)
        .has("locations");

    app.get(format!("/admin/nodes/{}", node.id))
        .acting_as(&user().await?)
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn admins_set_node_limits_maintenance_and_description(app: Application) -> laravel::Result<()> {
    let _http = fake_daemon();
    let admin = admin().await?;
    let location = Location::factory().create().await?;
    let node = node_at(&location).await?;
    let mut form = node_form(&node.name, &location, &node.fqdn);
    form.extend([
        ("description", "  Ryzen 9 box in Frankfurt  ".to_owned()),
        ("memory_mib", "65536".to_owned()),
        ("memory_overallocate", "10".to_owned()),
        ("disk_mib", "512000".to_owned()),
        ("disk_overallocate", "0".to_owned()),
        ("maintenance_mode", "1".to_owned()),
    ]);

    app.patch(format!("/admin/nodes/{}", node.id))
        .acting_as(&admin)
        .form(form)
        .await
        .assert_redirect();
    let updated = Node::find_or_fail(node.id).await?;
    assert_eq!(updated.description.as_deref(), Some("Ryzen 9 box in Frankfurt"));
    assert_eq!(updated.memory_mib, 65536);
    assert_eq!(updated.memory_overallocate, 10);
    assert_eq!(updated.disk_mib, 512000);
    assert!(updated.maintenance_mode);

    // Leaving the new fields out keeps them; bad values are refused.
    app.patch(format!("/admin/nodes/{}", node.id))
        .acting_as(&admin)
        .form(node_form(&node.name, &location, &node.fqdn))
        .await
        .assert_redirect();
    let kept = Node::find_or_fail(node.id).await?;
    assert_eq!(kept.memory_mib, 65536);
    assert!(kept.maintenance_mode);

    let mut bad = node_form(&node.name, &location, &node.fqdn);
    bad.extend([
        ("memory_mib", "-1".to_owned()),
        ("disk_overallocate", "5000".to_owned()),
    ]);
    app.patch(format!("/admin/nodes/{}", node.id))
        .acting_as(&admin)
        .from("/admin/nodes")
        .form(bad)
        .await
        .assert_redirect_back_with_errors(&["memory_mib", "disk_overallocate"]);

    Ok(())
}

#[laravel::test]
async fn deleting_a_node_from_its_page_returns_to_the_list(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let node = Node::factory().create().await?;

    app.delete(format!("/admin/nodes/{}", node.id))
        .acting_as(&admin)
        .from(&format!("/admin/nodes/{}?tab=danger", node.id))
        .await
        .assert_redirect_to("/admin/nodes")
        .assert_session_has("success", "Node deleted.");
    assert!(Node::find(node.id).await?.is_none());

    Ok(())
}
