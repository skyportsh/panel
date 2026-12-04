//! Ports of the daemon API's PHP feature tests (`DaemonConfigurationTest`,
//! `DaemonServerHeartbeatTest`, `DaemonServerRuntimeTest` and `SftpAuthTest`): enrollment,
//! heartbeats, runtime callbacks with backup and transfer progress, server sync and SFTP auth.

use app::config::skyport::PROTOCOL_VERSION;
use app::http::handlers::daemon::sftp_auth;
use app::models::{Allocation, Backup, Node, NodeCredential, Server, ServerEvent, ServerTransfer, ServerUser, User};
use app::services::server_transfer::{self, Progress};
use app::services::{node_configuration, panel_version};
use app::support::hashing::sha256_hex;
use app::testing::{daemon_url, fake_daemon};
use laravel::http::Method;
use laravel::model::{create, update};
use laravel::rate_limit;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::{Value, json};

const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";
const SECRET: &str = "daemon-secret";
const SFTP_SECRET: &str = "sftp-daemon-secret";

/// The identity fields every daemon call carries, merged with `extra`.
fn identity(extra: Value) -> Value {
    let mut body = json!({
        "uuid": UUID,
        "version": panel_version::current(),
        "protocol_version": PROTOCOL_VERSION,
    });
    if let (Some(body), Value::Object(extra)) = (body.as_object_mut(), extra) {
        body.extend(extra);
    }
    body
}

fn incompatible() -> String {
    format!("This version of skyportd isn't compatible with Skyport panel protocol v{PROTOCOL_VERSION}.")
}

/// A node whose daemon holds `secret`, with the daemon UUID `uuid`.
async fn node_with_secret(uuid: Option<&str>, secret: &str) -> laravel::Result<Node> {
    let node = create!(Node::factory() {
        daemon_uuid: uuid.map(str::to_owned),
    })
    .await?;
    create!(NodeCredential::factory() {
        node: &node,
        daemon_secret_hash: Some(sha256_hex(secret.as_bytes())),
    })
    .await?;
    Ok(node)
}

/// A server on `node` with a primary allocation there.
async fn server_on(node: &Node, status: &str) -> laravel::Result<Server> {
    let allocation = create!(Allocation::factory() { node: node }).await?;
    let server = create!(Server::factory() {
        node: node,
        allocation_id: Some(allocation.id),
        status: status,
    })
    .await?;
    Ok(server)
}

/// `daemonRuntimeServer()`: an installing server on a node whose daemon holds [`SECRET`].
async fn runtime_server() -> laravel::Result<Server> {
    let node = node_with_secret(Some(UUID), SECRET).await?;
    server_on(&node, "installing").await
}

async fn enroll(app: &Application, node: &mut Node) -> laravel::Result<Value> {
    let issued = node_configuration::issue(node).await?;
    let response = app
        .post("/api/daemon/enroll")
        .json(identity(json!({ "token": issued.token })))
        .await;
    response.assert_created();
    Ok(response.json())
}

async fn fresh_server(server: &Server) -> laravel::Result<Server> {
    Server::find_or_fail(server.id).await
}

async fn fresh_node(node: &Node) -> laravel::Result<Node> {
    Node::find_or_fail(node.id).await
}

// ---------------------------------------------------------------- enrollment

#[laravel::test]
async fn daemon_can_enroll_with_a_valid_token(app: Application) -> laravel::Result<()> {
    let mut node = Node::factory().create().await?;
    let issued = node_configuration::issue(&mut node).await?;

    let response = app
        .post("/api/daemon/enroll")
        .json(identity(json!({
            "token": issued.token,
            "hostname": "node-ams-01",
            "reported_ip": "127.0.0.1",
            "os": "linux",
            "arch": "x86_64",
            "capabilities": { "docker": true, "metrics": true },
            "docker": { "version": "28.0.1" },
        })))
        .await;

    response
        .assert_created()
        .assert_json_structure(json!([
            {
                "configuration": [
                    "daemon_port", "fqdn", "location_country", "location_name", "name", "sftp_port", "updated_at",
                    "use_ssl",
                ],
            },
            "daemon_callback_token", "daemon_secret", "daemon_uuid", "heartbeat_interval_seconds", "node_id",
            "panel_time", "panel_version", "protocol_version", "task_poll_interval_seconds",
        ]))
        .assert_json_path("panel_version", panel_version::current())
        .assert_json_path("protocol_version", PROTOCOL_VERSION)
        .assert_json_path("daemon_uuid", UUID)
        .assert_json_path("node_id", node.id)
        .assert_json_path("heartbeat_interval_seconds", 30)
        .assert_json_path("task_poll_interval_seconds", 5);
    let body = response.json();
    for key in ["daemon_callback_token", "daemon_secret", "panel_time"] {
        assert!(body[key].as_str().is_some_and(|value| !value.is_empty()), "{key}");
    }

    let node = fresh_node(&node).await?;
    assert_eq!(node.status, "online");
    assert_eq!(node.daemon_uuid.as_deref(), Some(UUID));
    assert_eq!(node.daemon_version, Some(panel_version::current()));
    assert!(node.enrolled_at.is_some());

    // The token is spent.
    app.post("/api/daemon/enroll")
        .json(identity(json!({ "token": issued.token })))
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": "The enrollment token has already been used." }));

    Ok(())
}

#[laravel::test]
async fn panel_assigns_a_new_daemon_uuid_when_the_placeholder_is_used(app: Application) -> laravel::Result<()> {
    let mut node = Node::factory().create().await?;
    let issued = node_configuration::issue(&mut node).await?;

    let response = app
        .post("/api/daemon/enroll")
        .json(identity(json!({
            "token": issued.token,
            "uuid": node_configuration::DEFAULT_DAEMON_UUID,
        })))
        .await;

    response.assert_created();
    let assigned = response.json()["daemon_uuid"].as_str().unwrap().to_owned();
    assert_ne!(assigned, node_configuration::DEFAULT_DAEMON_UUID);
    assert_eq!(fresh_node(&node).await?.daemon_uuid, Some(assigned));

    Ok(())
}

#[laravel::test]
async fn daemon_cannot_enroll_with_an_invalid_or_expired_token(app: Application) -> laravel::Result<()> {
    app.post("/api/daemon/enroll")
        .json(identity(json!({ "token": "invalid-token" })))
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": "The enrollment token is invalid." }));

    let mut node = Node::factory().create().await?;
    let issued = node_configuration::issue(&mut node).await?;
    app.travel(61.minutes());
    app.post("/api/daemon/enroll")
        .json(identity(json!({ "token": issued.token })))
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": "The enrollment token has expired." }));

    Ok(())
}

#[laravel::test]
async fn daemon_enrollment_rejects_an_incompatible_protocol_version(app: Application) -> laravel::Result<()> {
    let mut node = Node::factory().create().await?;
    let issued = node_configuration::issue(&mut node).await?;

    app.post("/api/daemon/enroll")
        .json(identity(json!({ "token": issued.token, "protocol_version": 999 })))
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": incompatible() }));

    // The token still works with a compatible daemon.
    app.post("/api/daemon/enroll")
        .json(identity(json!({ "token": issued.token })))
        .await
        .assert_created();

    Ok(())
}

#[laravel::test]
async fn daemon_enrollment_validates_its_input(app: Application) {
    app.post("/api/daemon/enroll")
        .json(json!({ "token": "x", "uuid": UUID, "version": "1.0.0" }))
        .await
        .assert_unprocessable()
        .assert_invalid(&["protocol_version"]);

    app.post("/api/daemon/enroll")
        .json(json!({}))
        .await
        .assert_unprocessable()
        .assert_invalid(&["token", "uuid", "version", "protocol_version"]);

    app.post("/api/daemon/enroll")
        .json(identity(
            json!({ "token": "x", "uuid": "not-a-uuid", "capabilities": "yes", "docker": 3 }),
        ))
        .await
        .assert_unprocessable()
        .assert_invalid(&["uuid", "capabilities", "docker"]);
}

// ---------------------------------------------------------------- heartbeat

#[laravel::test]
async fn daemon_heartbeat_updates_last_seen_time(app: Application) -> laravel::Result<()> {
    let mut node = Node::factory().create().await?;
    let configuration = enroll(&app, &mut node).await?;
    let secret = configuration["daemon_secret"].as_str().unwrap();
    let node = fresh_node(&node).await?;

    app.post("/api/daemon/heartbeat")
        .json(identity(json!({})))
        .token(secret)
        .await
        .assert_successful()
        .assert_json(json!({
            "ok": true,
            "configuration": {
                "daemon_port": node.daemon_port,
                "fqdn": node.fqdn,
                "name": node.name,
                "sftp_port": node.sftp_port,
                "use_ssl": node.use_ssl,
            },
            "server_ids": [],
        }))
        .assert_json_path_where::<String>("configuration.updated_at", |value| !value.is_empty())
        .assert_json_path_where::<String>("last_seen_at", |value| !value.is_empty());

    let node = fresh_node(&node).await?;
    assert_eq!(node.daemon_version, Some(panel_version::current()));
    assert!(node.last_seen_at.is_some());

    Ok(())
}

#[laravel::test]
async fn daemon_heartbeat_persists_allowlisted_system_info(app: Application) -> laravel::Result<()> {
    let mut node = Node::factory().create().await?;
    let configuration = enroll(&app, &mut node).await?;
    let secret = configuration["daemon_secret"].as_str().unwrap();

    app.post("/api/daemon/heartbeat")
        .json(identity(json!({
            "system": {
                "os": "Debian GNU/Linux 12 (bookworm)",
                "kernel_version": "6.1.0-25-amd64",
                "arch": "x86_64",
                "cpu_threads": 8,
                "memory_mb": 16384,
                "docker_version": "27.1.1",
                "cgroup_driver": "systemd",
                "cgroup_version": "2",
                "storage_driver": "overlay2",
                "containers_running": 2,
                "containers_stopped": 0,
                "containers_total": 2,
                "unexpected_secret": "should-be-ignored",
            },
        })))
        .token(secret)
        .await
        .assert_successful();

    let system_info = fresh_node(&node).await?.system_info.unwrap();
    assert_eq!(system_info["os"], "Debian GNU/Linux 12 (bookworm)");
    assert_eq!(system_info["arch"], "x86_64");
    assert_eq!(system_info["cpu_threads"], 8);
    assert_eq!(system_info["memory_mb"], 16384);
    assert_eq!(system_info["docker_version"], "27.1.1");
    assert_eq!(system_info["containers_running"], 2);
    assert_eq!(system_info["containers_stopped"], 0);
    assert_eq!(system_info["containers_total"], 2);
    assert!(system_info.get("unexpected_secret").is_none());

    // A heartbeat without `system` keeps what was recorded.
    app.post("/api/daemon/heartbeat")
        .json(identity(json!({})))
        .token(secret)
        .await
        .assert_successful();
    assert_eq!(
        fresh_node(&node).await?.system_info.unwrap()["os"],
        "Debian GNU/Linux 12 (bookworm)"
    );

    // Invalid system facts are rejected.
    for system in [
        json!({ "cpu_threads": -5 }),
        json!({ "os": "x".repeat(300) }),
        json!({ "memory_mb": "lots" }),
        json!("not-an-object"),
    ] {
        app.post("/api/daemon/heartbeat")
            .json(identity(json!({ "system": system })))
            .token(secret)
            .await
            .assert_unprocessable();
    }

    Ok(())
}

#[laravel::test]
async fn daemon_heartbeat_rejects_bad_protocols_secrets_and_identities(app: Application) -> laravel::Result<()> {
    let mut node = Node::factory().create().await?;
    let configuration = enroll(&app, &mut node).await?;
    let secret = configuration["daemon_secret"].as_str().unwrap();

    app.post("/api/daemon/heartbeat")
        .json(identity(json!({ "protocol_version": 999 })))
        .token(secret)
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": incompatible() }));

    app.post("/api/daemon/heartbeat")
        .json(identity(json!({})))
        .token("invalid-secret")
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": "The daemon secret is invalid." }));

    app.post("/api/daemon/heartbeat")
        .json(identity(json!({ "uuid": "550e8400-e29b-41d4-a716-446655440001" })))
        .token(secret)
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": "The daemon identity does not match this node." }));

    app.post("/api/daemon/heartbeat")
        .json(identity(json!({})))
        .await
        .assert_unauthorized()
        .assert_json(json!({ "message": "Missing daemon secret." }));

    // The legacy callback token doesn't authenticate.
    app.post("/api/daemon/heartbeat")
        .json(identity(json!({})))
        .token(configuration["daemon_callback_token"].as_str().unwrap())
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": "The daemon secret is invalid." }));

    Ok(())
}

#[laravel::test]
async fn daemon_heartbeat_validates_before_authenticating(app: Application) {
    app.post("/api/daemon/heartbeat")
        .json(json!({ "uuid": UUID, "version": "1.0.0" }))
        .token("some-secret")
        .await
        .assert_unprocessable()
        .assert_invalid(&["protocol_version"]);

    app.post("/api/daemon/heartbeat")
        .json(json!({ "uuid": "nope", "version": "", "protocol_version": "three" }))
        .await
        .assert_unprocessable()
        .assert_invalid(&["uuid", "version", "protocol_version"]);
}

#[laravel::test]
async fn unauthenticated_daemon_api_requests_are_rate_limited_per_ip(app: Application) {
    for _ in 0..60 {
        app.post("/api/daemon/heartbeat")
            .json(identity(json!({})))
            .token("daemon-rate-limit-test")
            .await
            .assert_unprocessable();
    }

    app.post("/api/daemon/heartbeat")
        .json(identity(json!({})))
        .token("daemon-rate-limit-test")
        .await
        .assert_too_many_requests();

    // Another address has its own bucket.
    app.post("/api/daemon/heartbeat")
        .json(identity(json!({})))
        .token("daemon-rate-limit-test")
        .with_ip([203, 0, 113, 7])
        .await
        .assert_unprocessable();
}

#[laravel::test]
async fn daemon_enrollment_and_heartbeat_allow_mismatched_app_versions(app: Application) -> laravel::Result<()> {
    let mut node = Node::factory().create().await?;
    let issued = node_configuration::issue(&mut node).await?;

    let configuration = app
        .post("/api/daemon/enroll")
        .json(identity(json!({ "token": issued.token, "version": "1.0.0-alpha99" })))
        .await;
    configuration.assert_created();
    assert_eq!(
        fresh_node(&node).await?.daemon_version.as_deref(),
        Some("1.0.0-alpha99")
    );

    app.post("/api/daemon/heartbeat")
        .json(identity(json!({ "version": "1.0.0-alpha100" })))
        .token(configuration.json()["daemon_secret"].as_str().unwrap())
        .await
        .assert_successful();
    assert_eq!(
        fresh_node(&node).await?.daemon_version.as_deref(),
        Some("1.0.0-alpha100")
    );

    Ok(())
}

#[laravel::test]
async fn heartbeats_ignore_server_statuses_and_list_the_nodes_servers(app: Application) -> laravel::Result<()> {
    let node = node_with_secret(Some(UUID), SECRET).await?;
    let server = server_on(&node, "installing").await?;
    let other = server_on(&node, "offline").await?;
    server_on(&Node::factory().create().await?, "offline").await?;

    app.post("/api/daemon/heartbeat")
        .json(identity(
            json!({ "servers": [{ "id": server.id, "status": "running" }] }),
        ))
        .token(SECRET)
        .await
        .assert_successful()
        .assert_json_path("server_ids", json!([server.id, other.id]));

    assert_eq!(fresh_server(&server).await?.status, "installing");

    Ok(())
}

// ---------------------------------------------------------------- server sync

fn sync_url(server: &Server, uuid: &str, version: &str, protocol: impl std::fmt::Display) -> String {
    format!(
        "/api/daemon/servers/{}/sync?uuid={uuid}&version={version}&protocol_version={protocol}",
        server.id
    )
}

#[laravel::test]
async fn server_sync_enforces_the_protocol_version_and_allows_mismatched_app_versions(
    app: Application,
) -> laravel::Result<()> {
    let server = runtime_server().await?;

    app.get(sync_url(&server, UUID, "1.0.0-alpha99", PROTOCOL_VERSION))
        .token(SECRET)
        .await
        .assert_successful()
        .assert_json_path("server.id", server.id)
        .assert_json_path("server.node_id", server.node_id)
        .assert_json_path("server.status", "installing");

    app.get(sync_url(&server, UUID, &panel_version::current(), 999))
        .token(SECRET)
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": incompatible() }));

    Ok(())
}

#[laravel::test]
async fn server_sync_requires_a_matching_daemon_uuid(app: Application) -> laravel::Result<()> {
    let server = runtime_server().await?;
    let version = panel_version::current();

    app.get(sync_url(&server, UUID, &version, PROTOCOL_VERSION))
        .token(SECRET)
        .await
        .assert_successful()
        .assert_json_path("server.id", server.id);

    app.get(sync_url(
        &server,
        "550e8400-e29b-41d4-a716-446655440001",
        &version,
        PROTOCOL_VERSION,
    ))
    .token(SECRET)
    .await
    .assert_forbidden()
    .assert_json(json!({ "message": "The daemon identity does not match this node." }));

    let mut node = Node::find_or_fail(server.node_id).await?;
    update!(node {
        daemon_uuid: None::<String>
    })
    .await?;

    app.get(sync_url(&server, UUID, &version, PROTOCOL_VERSION))
        .token(SECRET)
        .await
        .assert_forbidden()
        .assert_json(json!({ "message": "The daemon identity does not match this node." }));

    Ok(())
}

#[laravel::test]
async fn server_sync_denies_other_daemons_and_malformed_queries(app: Application) -> laravel::Result<()> {
    let server = runtime_server().await?;
    let version = panel_version::current();
    let url = sync_url(&server, UUID, &version, PROTOCOL_VERSION);

    app.get(&url).await.assert_unauthorized();
    app.get(&url)
        .token("wrong-secret")
        .await
        .assert_unauthorized()
        .assert_json(json!({ "message": "The daemon secret is invalid." }));

    node_with_secret(Some("550e8400-e29b-41d4-a716-446655440009"), "other-secret").await?;
    app.get(sync_url(
        &server,
        "550e8400-e29b-41d4-a716-446655440009",
        &version,
        PROTOCOL_VERSION,
    ))
    .token("other-secret")
    .await
    .assert_forbidden();

    app.get(format!("/api/daemon/servers/{}/sync", server.id))
        .token(SECRET)
        .await
        .assert_unprocessable()
        .assert_invalid(&["uuid", "version", "protocol_version"]);

    app.get(sync_url(&server, "nope", &version, "three"))
        .token(SECRET)
        .await
        .assert_unprocessable()
        .assert_invalid(&["uuid", "protocol_version"]);

    app.get(format!(
        "/api/daemon/servers/999999/sync?uuid={UUID}&version={version}&protocol_version={PROTOCOL_VERSION}"
    ))
    .token(SECRET)
    .await
    .assert_not_found();

    Ok(())
}

// ---------------------------------------------------------------- runtime callbacks

fn runtime_url(server: &Server) -> String {
    format!("/api/daemon/servers/{}/runtime", server.id)
}

#[laravel::test]
async fn runtime_reports_build_the_server_history(app: Application) -> laravel::Result<()> {
    let server = runtime_server().await?;
    let report = |body: Value| app.post(runtime_url(&server)).json(identity(body)).token(SECRET);

    report(json!({ "status": "running" })).await.assert_successful();
    // The same state again adds nothing.
    report(json!({ "status": "running" })).await.assert_successful();
    report(json!({ "status": "offline", "last_error": "The server crashed twice within 60 seconds." }))
        .await
        .assert_successful();
    report(json!({ "status": "installing" })).await.assert_successful();
    report(json!({ "status": "install_failed", "last_error": "Installation timed out." }))
        .await
        .assert_successful();

    let events: Vec<(String, Option<String>, Option<i64>)> = ServerEvent::query()
        .filter(ServerEvent::server_id.eq(server.id))
        .order_by(ServerEvent::id.asc())
        .get()
        .await?
        .into_iter()
        .map(|event| (event.kind, event.message, event.user_id))
        .collect();
    assert_eq!(
        events,
        vec![
            ("installed".to_owned(), None, None),
            (
                "error".to_owned(),
                Some("The server crashed twice within 60 seconds.".to_owned()),
                None
            ),
            ("install_started".to_owned(), None, None),
            (
                "install_failed".to_owned(),
                Some("Installation timed out.".to_owned()),
                None
            ),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn daemon_can_report_an_install_failure(app: Application) -> laravel::Result<()> {
    let server = runtime_server().await?;

    app.post(runtime_url(&server))
        .json(identity(json!({
            "status": "install_failed",
            "last_error": "Installation failed with exit code 2.",
        })))
        .token(SECRET)
        .await
        .assert_successful()
        .assert_json(json!({
            "ok": true,
            "server": {
                "id": server.id,
                "last_error": "Installation failed with exit code 2.",
                "status": "install_failed",
            },
        }));

    let server = fresh_server(&server).await?;
    assert_eq!(server.status, "install_failed");
    assert_eq!(
        server.last_error.as_deref(),
        Some("Installation failed with exit code 2.")
    );

    Ok(())
}

#[laravel::test]
async fn daemon_can_update_runtime_state_and_clear_a_previous_error(app: Application) -> laravel::Result<()> {
    let mut server = runtime_server().await?;
    update!(server {
        last_error: "Server exited before startup completed.",
        status: "offline",
    })
    .await?;

    app.post(runtime_url(&server))
        .json(identity(json!({ "status": "running", "last_error": null })))
        .token(SECRET)
        .await
        .assert_successful()
        .assert_json(json!({
            "ok": true,
            "server": { "id": server.id, "last_error": null, "status": "running" },
        }));

    let server = fresh_server(&server).await?;
    assert_eq!(server.status, "running");
    assert_eq!(server.last_error, None);

    Ok(())
}

#[laravel::test]
async fn daemon_can_record_stopping_and_restarting_states(app: Application) -> laravel::Result<()> {
    let server = runtime_server().await?;

    for status in ["stopping", "restarting"] {
        app.post(runtime_url(&server))
            .json(identity(json!({ "status": status, "last_error": null })))
            .token(SECRET)
            .await
            .assert_successful()
            .assert_json_path("server.status", status);
        assert_eq!(fresh_server(&server).await?.status, status);
    }

    Ok(())
}

#[laravel::test]
async fn daemon_cannot_report_runtime_updates_for_a_server_on_another_node(app: Application) -> laravel::Result<()> {
    let server = runtime_server().await?;
    node_with_secret(Some("550e8400-e29b-41d4-a716-446655440001"), "other-daemon-secret").await?;

    app.post(runtime_url(&server))
        .json(identity(json!({
            "uuid": "550e8400-e29b-41d4-a716-446655440001",
            "status": "install_failed",
            "last_error": "Nope.",
        })))
        .token("other-daemon-secret")
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": "The server does not belong to this node." }));

    assert_eq!(fresh_server(&server).await?.status, "installing");

    Ok(())
}

#[laravel::test]
async fn runtime_callbacks_reject_bad_secrets_identities_and_input(app: Application) -> laravel::Result<()> {
    let server = runtime_server().await?;

    app.post(runtime_url(&server))
        .json(identity(json!({ "status": "running" })))
        .await
        .assert_unauthorized();
    app.post(runtime_url(&server))
        .json(identity(json!({ "status": "running" })))
        .token("wrong")
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": "The daemon secret is invalid." }));
    app.post(runtime_url(&server))
        .json(identity(json!({ "status": "running", "protocol_version": 2 })))
        .token(SECRET)
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": incompatible() }));
    app.post(runtime_url(&server))
        .json(identity(
            json!({ "status": "running", "uuid": "550e8400-e29b-41d4-a716-446655440001" }),
        ))
        .token(SECRET)
        .await
        .assert_unprocessable()
        .assert_json(json!({ "message": "The daemon identity does not match this node." }));

    // Validation runs before the secret is checked, as the PHP FormRequest does.
    app.post(runtime_url(&server))
        .json(identity(json!({
            "status": "exploded",
            "backup_status": "maybe",
            "transfer_status": "teleporting",
            "transfer_progress": 101,
            "transfer_archive_sha256": "abc",
            "backup_size_bytes": -1,
        })))
        .await
        .assert_unprocessable()
        .assert_invalid(&[
            "status",
            "backup_status",
            "transfer_status",
            "transfer_progress",
            "transfer_archive_sha256",
            "backup_size_bytes",
        ]);

    app.post("/api/daemon/servers/999999/runtime")
        .json(identity(json!({ "status": "running" })))
        .token(SECRET)
        .await
        .assert_not_found();

    assert_eq!(fresh_server(&server).await?.status, "installing");

    Ok(())
}

#[laravel::test]
async fn runtime_callbacks_record_backup_results(app: Application) -> laravel::Result<()> {
    let server = runtime_server().await?;
    let backup = create!(Backup::factory() { server: &server, status: "creating" }).await?;
    let foreign = create!(Backup::factory() { status: "creating" }).await?;

    app.post(runtime_url(&server))
        .json(identity(json!({
            "backup_id": backup.id,
            "backup_status": "completed",
            "backup_size_bytes": 4096,
        })))
        .token(SECRET)
        .await
        .assert_successful()
        .assert_json_path("server.status", "installing");

    let backup = Backup::find_or_fail(backup.id).await?;
    assert_eq!(backup.status, "completed");
    assert_eq!(backup.size_bytes, 4096);
    assert!(backup.completed_at.is_some());

    // A backup of another server is left alone.
    app.post(runtime_url(&server))
        .json(identity(json!({
            "backup_id": foreign.id,
            "backup_status": "failed",
            "backup_error": "disk full",
        })))
        .token(SECRET)
        .await
        .assert_successful();
    assert_eq!(Backup::find_or_fail(foreign.id).await?.status, "creating");

    Ok(())
}

#[laravel::test]
async fn backup_callbacks_keep_the_completion_time_and_may_carry_a_status(app: Application) -> laravel::Result<()> {
    let mut server = runtime_server().await?;
    update!(server {
        last_error: "Old error.",
    })
    .await?;
    let finished = laravel::now().timestamp() - 2.hours();
    let backup = create!(Backup::factory() {
        server: &server,
        status: "restoring",
        size_bytes: 2048,
        completed_at: Some(finished),
    })
    .await?;

    // A failed restore keeps when the archive was made and its size.
    app.post(runtime_url(&server))
        .json(identity(json!({
            "backup_id": backup.id,
            "backup_status": "failed",
            "backup_error": "restore failed",
            "status": "offline",
            "last_error": null,
        })))
        .token(SECRET)
        .await
        .assert_successful()
        .assert_json_path("server.status", "offline")
        .assert_json_path("server.last_error", Value::Null);
    let backup = Backup::find_or_fail(backup.id).await?;
    assert_eq!(backup.status, "failed");
    assert_eq!(backup.size_bytes, 2048);
    assert_eq!(backup.error.as_deref(), Some("restore failed"));
    assert_eq!(backup.completed_at.map(|at| at.as_second()), Some(finished.as_second()));

    // A callback with neither a status, a backup nor a transfer only records the error.
    app.post(runtime_url(&server))
        .json(identity(json!({ "last_error": "Out of memory." })))
        .token(SECRET)
        .await
        .assert_successful()
        .assert_json_path("server.status", "offline")
        .assert_json_path("server.last_error", "Out of memory.");
    let server = fresh_server(&server).await?;
    assert_eq!(server.status, "offline");
    assert_eq!(server.last_error.as_deref(), Some("Out of memory."));

    Ok(())
}

// ---------------------------------------------------------------- transfers

struct TransferSetup {
    server: Server,
    source_allocation: Allocation,
    target_node: Node,
    target_allocation: Allocation,
}

/// A server on the runtime node holding its primary allocation, and a target node with a free
/// allocation. The target daemon has the callback token `target-callback-token`.
async fn transfer_setup(server_status: &str) -> laravel::Result<TransferSetup> {
    let mut server = runtime_server().await?;
    let mut source_allocation = Allocation::find_or_fail(server.allocation_id.unwrap()).await?;
    update!(source_allocation {
        server_id: Some(server.id)
    })
    .await?;
    update!(server { status: server_status }).await?;

    let target_node = create!(Node::factory() {
        daemon_uuid: Some("550e8400-e29b-41d4-a716-446655440013".to_owned()),
        fqdn: "target-node.example.test",
    })
    .await?;
    create!(NodeCredential::factory() {
        node: &target_node,
        daemon_callback_token: Some("target-callback-token"),
    })
    .await?;
    let target_allocation = create!(Allocation::factory() { node: &target_node }).await?;

    Ok(TransferSetup {
        server,
        source_allocation,
        target_node,
        target_allocation,
    })
}

async fn transfer(setup: &TransferSetup, status: &str) -> laravel::Result<ServerTransfer> {
    create!(ServerTransfer::factory() {
        server: &setup.server,
        source_node_id: setup.server.node_id,
        target_node: &setup.target_node,
        target_allocation: &setup.target_allocation,
        status: status,
    })
    .await
}

async fn other_server_on_target(setup: &mut TransferSetup) -> laravel::Result<Server> {
    let other = create!(Server::factory() {
        node: &setup.target_node,
        allocation_id: Some(setup.target_allocation.id),
        status: "running",
    })
    .await?;
    update!(setup.target_allocation { server_id: Some(other.id) }).await?;
    Ok(other)
}

async fn report_transfer(app: &Application, server: &Server, transfer: &ServerTransfer, extra: Value) {
    let mut body = json!({ "transfer_id": transfer.id });
    body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    app.post(runtime_url(server))
        .json(identity(body))
        .token(SECRET)
        .await
        .assert_successful();
}

#[laravel::test]
async fn a_replayed_completion_for_a_cancelled_transfer_does_not_hijack_the_target_allocation(
    app: Application,
) -> laravel::Result<()> {
    let http = fake_daemon();
    let mut setup = transfer_setup("running").await?;
    let cancelled = transfer(&setup, "cancelled").await?;
    let mut cancelled_row = cancelled.clone();
    update!(cancelled_row {
        error: "Transfer was cancelled by an administrator.",
        progress: Some(45),
    })
    .await?;
    let other = other_server_on_target(&mut setup).await?;

    report_transfer(
        &app,
        &setup.server,
        &cancelled,
        json!({ "transfer_status": "completed", "transfer_progress": 100 }),
    )
    .await;

    let transfer = ServerTransfer::find_or_fail(cancelled.id).await?;
    assert_eq!(transfer.status, "cancelled");
    assert_eq!(transfer.progress, Some(45));
    assert_eq!(
        transfer.error.as_deref(),
        Some("Transfer was cancelled by an administrator.")
    );
    let server = fresh_server(&setup.server).await?;
    assert_eq!(server.node_id, transfer.source_node_id);
    assert_eq!(server.allocation_id, Some(setup.source_allocation.id));
    assert_eq!(server.status, "running");
    assert_eq!(
        Allocation::find_or_fail(setup.target_allocation.id).await?.server_id,
        Some(other.id)
    );
    assert_eq!(
        Allocation::find_or_fail(setup.source_allocation.id).await?.server_id,
        Some(server.id)
    );
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn a_replayed_completion_for_a_cancelled_transfer_with_a_free_target_is_ignored(
    app: Application,
) -> laravel::Result<()> {
    let http = fake_daemon();
    let setup = transfer_setup("offline").await?;
    let cancelled = transfer(&setup, "cancelled").await?;

    report_transfer(
        &app,
        &setup.server,
        &cancelled,
        json!({ "transfer_status": "completed", "transfer_progress": 100 }),
    )
    .await;

    assert_eq!(ServerTransfer::find_or_fail(cancelled.id).await?.status, "cancelled");
    let server = fresh_server(&setup.server).await?;
    assert_eq!(server.node_id, cancelled.source_node_id);
    assert_eq!(server.allocation_id, Some(setup.source_allocation.id));
    assert_eq!(
        Allocation::find_or_fail(setup.target_allocation.id).await?.server_id,
        None
    );
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn replayed_callbacks_cannot_resurrect_or_mutate_terminal_transfers(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let setup = transfer_setup("running").await?;

    for (terminal, replayed) in [
        ("cancelled", "archiving"),
        ("cancelled", "transferring"),
        ("cancelled", "failed"),
        ("failed", "completed"),
        ("completed", "failed"),
    ] {
        let mut row = transfer(&setup, terminal).await?;
        update!(row { progress: Some(30) }).await?;

        report_transfer(
            &app,
            &setup.server,
            &row,
            json!({ "transfer_status": replayed, "transfer_progress": 80 }),
        )
        .await;

        let row = ServerTransfer::find_or_fail(row.id).await?;
        assert_eq!(row.status, terminal, "{terminal} <- {replayed}");
        assert_eq!(row.progress, Some(30), "{terminal} <- {replayed}");
        assert_eq!(fresh_server(&setup.server).await?.status, "running");
    }
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn an_active_transfer_fails_cleanly_when_the_target_allocation_was_reassigned(
    app: Application,
) -> laravel::Result<()> {
    let http = fake_daemon();
    let mut setup = transfer_setup("transferring").await?;
    let row = transfer(&setup, "completing").await?;
    let other = other_server_on_target(&mut setup).await?;

    report_transfer(
        &app,
        &setup.server,
        &row,
        json!({ "transfer_status": "completed", "transfer_progress": 100 }),
    )
    .await;

    let row = ServerTransfer::find_or_fail(row.id).await?;
    assert_eq!(row.status, "failed");
    assert_eq!(
        row.error.as_deref(),
        Some("Target allocation is already assigned to another server.")
    );
    let server = fresh_server(&setup.server).await?;
    assert_eq!(server.node_id, row.source_node_id);
    assert_eq!(server.allocation_id, Some(setup.source_allocation.id));
    assert_eq!(server.status, "offline");
    assert_eq!(
        Allocation::find_or_fail(setup.target_allocation.id).await?.server_id,
        Some(other.id)
    );
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn a_valid_transfer_completes_atomically_and_notifies_both_daemons(app: Application) -> laravel::Result<()> {
    let setup = transfer_setup("transferring").await?;
    let source_node = Node::find_or_fail(setup.server.node_id).await?;
    let mut credential = NodeCredential::first_where(NodeCredential::node_id.eq(source_node.id))
        .await?
        .unwrap();
    update!(credential {
        daemon_callback_token: Some("source-callback-token")
    })
    .await?;
    let http = fake_daemon()
        .with(&daemon_url(&setup.target_node, "/api/daemon/*"), json!({ "ok": true }))
        .with(
            &daemon_url(&source_node, "/api/daemon/*"),
            json!({ "ok": true, "volume_purged": true }),
        );
    let row = transfer(&setup, "completing").await?;

    app.post(runtime_url(&setup.server))
        .json(identity(json!({
            "transfer_id": row.id,
            "transfer_status": "completed",
            "transfer_progress": 50,
            "transfer_error": "stale warning",
        })))
        .token(SECRET)
        .await
        .assert_successful()
        .assert_json_path("server.status", "offline");

    let row = ServerTransfer::find_or_fail(row.id).await?;
    assert_eq!(row.status, "completed");
    assert_eq!(row.progress, Some(100));
    assert_eq!(row.error, None);
    let server = fresh_server(&setup.server).await?;
    assert_eq!(server.node_id, setup.target_node.id);
    assert_eq!(server.allocation_id, Some(setup.target_allocation.id));
    assert_eq!(server.status, "offline");
    assert_eq!(
        Allocation::find_or_fail(setup.target_allocation.id).await?.server_id,
        Some(server.id)
    );
    assert_eq!(
        Allocation::find_or_fail(setup.source_allocation.id).await?.server_id,
        None
    );

    let target_fqdn = format!("{}:", setup.target_node.fqdn);
    http.assert_sent(|request| {
        request.url().contains(&target_fqdn) && request.url().ends_with("/api/daemon/servers/sync")
    });
    let source_fqdn = format!("{}:", source_node.fqdn);
    let delete_path = format!("/api/daemon/servers/{}", server.id);
    http.assert_sent(|request| {
        request.method() == Method::DELETE
            && request.url().contains(&source_fqdn)
            && request.url().ends_with(&delete_path)
    });
    assert!(row.source_cleaned_at.is_some() || ServerTransfer::find_or_fail(row.id).await?.source_cleaned_at.is_some());

    Ok(())
}

#[laravel::test]
async fn cancelling_an_already_completed_transfer_is_a_no_op(_app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let setup = transfer_setup("running").await?;
    let row = transfer(&setup, "completed").await?;

    assert!(!server_transfer::cancel(&row).await?);
    assert_eq!(ServerTransfer::find_or_fail(row.id).await?.status, "completed");
    assert_eq!(fresh_server(&setup.server).await?.status, "running");
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn an_active_transfer_fails_when_the_target_allocation_is_on_another_node(
    _app: Application,
) -> laravel::Result<()> {
    let http = fake_daemon();
    let mut setup = transfer_setup("transferring").await?;
    setup.target_allocation = Allocation::factory().create().await?;
    let row = transfer(&setup, "completing").await?;

    server_transfer::handle_progress(
        &row,
        &Progress {
            status: Some("completed".to_owned()),
            ..Progress::default()
        },
    )
    .await?;

    let row = ServerTransfer::find_or_fail(row.id).await?;
    assert_eq!(row.status, "failed");
    assert_eq!(
        row.error.as_deref(),
        Some("Target allocation does not belong to the target node.")
    );
    let server = fresh_server(&setup.server).await?;
    assert_eq!(server.status, "offline");
    assert_eq!(server.node_id, row.source_node_id);
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn an_active_transfer_fails_when_the_server_left_the_source_node(_app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let setup = transfer_setup("transferring").await?;
    let old_source = Node::factory().create().await?;
    let row = create!(ServerTransfer::factory() {
        server: &setup.server,
        source_node: &old_source,
        target_node: &setup.target_node,
        target_allocation: &setup.target_allocation,
        status: "completing",
    })
    .await?;

    server_transfer::handle_progress(
        &row,
        &Progress {
            status: Some("completed".to_owned()),
            ..Progress::default()
        },
    )
    .await?;

    let row = ServerTransfer::find_or_fail(row.id).await?;
    assert_eq!(row.status, "failed");
    assert_eq!(row.error.as_deref(), Some("Server is no longer on the source node."));
    assert_eq!(fresh_server(&setup.server).await?.status, "offline");
    assert_eq!(
        Allocation::find_or_fail(setup.target_allocation.id).await?.server_id,
        None
    );
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn transfer_progress_is_recorded_and_a_failure_restores_the_server(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let setup = transfer_setup("transferring").await?;
    let row = transfer(&setup, "archiving").await?;

    report_transfer(
        &app,
        &setup.server,
        &row,
        json!({
            "transfer_status": "archiving",
            "transfer_progress": 40,
            "transfer_bytes_done": 400,
            "transfer_bytes_total": 1000,
            "transfer_bytes_per_second": 50,
        }),
    )
    .await;
    let recorded = ServerTransfer::find_or_fail(row.id).await?;
    assert_eq!(recorded.progress, Some(40));
    assert_eq!(recorded.bytes_done, Some(400));
    assert_eq!(recorded.bytes_total, Some(1000));

    report_transfer(
        &app,
        &setup.server,
        &row,
        json!({ "transfer_status": "failed", "transfer_error": "archive failed" }),
    )
    .await;
    let failed = ServerTransfer::find_or_fail(row.id).await?;
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.error.as_deref(), Some("archive failed"));
    assert_eq!(fresh_server(&setup.server).await?.status, "offline");
    http.assert_nothing_sent();

    Ok(())
}

/// The transfer setup with both daemons reachable: the source daemon has the callback token
/// `source-callback-token` and the target node checked in just now.
async fn orchestration_setup() -> laravel::Result<(TransferSetup, Node)> {
    let mut setup = transfer_setup("transferring").await?;
    let source_node = Node::find_or_fail(setup.server.node_id).await?;
    let mut credential = NodeCredential::first_where(NodeCredential::node_id.eq(source_node.id))
        .await?
        .unwrap();
    update!(credential {
        daemon_callback_token: Some("source-callback-token")
    })
    .await?;
    update!(setup.target_node {
        status: "online",
        last_seen_at: Some(laravel::now().timestamp()),
    })
    .await?;
    Ok((setup, source_node))
}

const ARCHIVE_SHA256: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

fn transfer_calls(http: &laravel::http::client::HttpFake, node: &Node) -> Vec<Value> {
    let prefix = format!("{}:", node.fqdn);
    http.sent()
        .iter()
        .filter(|request| request.url().contains(&prefix) && request.url().ends_with("/transfer"))
        .map(|request| request.data().clone())
        .collect()
}

#[laravel::test]
async fn an_archived_transfer_prepares_the_target_and_tells_the_source_to_push(
    app: Application,
) -> laravel::Result<()> {
    let (setup, source_node) = orchestration_setup().await?;
    let http = fake_daemon()
        .with(&daemon_url(&setup.target_node, "/api/daemon/*"), json!({ "ok": true }))
        .with(&daemon_url(&source_node, "/api/daemon/*"), json!({ "ok": true }));
    let row = transfer(&setup, "archiving").await?;

    report_transfer(
        &app,
        &setup.server,
        &row,
        json!({
            "transfer_status": "transferring",
            "transfer_progress": 0,
            "transfer_archive_size": 2048,
            "transfer_archive_sha256": ARCHIVE_SHA256.to_uppercase(),
        }),
    )
    .await;

    let row = ServerTransfer::find_or_fail(row.id).await?;
    assert_eq!(row.status, "transferring");
    assert_eq!(row.archive_size_bytes, Some(2048));
    assert_eq!(row.archive_sha256.as_deref(), Some(ARCHIVE_SHA256));
    assert!(row.target_prepared_at.is_some());

    let prepared = transfer_calls(&http, &setup.target_node);
    assert_eq!(prepared.len(), 1, "{prepared:?}");
    let prepare = &prepared[0];
    assert_eq!(prepare["action"], "prepare");
    assert_eq!(prepare["transfer_id"], row.id);
    assert_eq!(prepare["expected_size"], 2048);
    assert_eq!(prepare["archive_sha256"], ARCHIVE_SHA256);
    assert_eq!(prepare["token_ttl_seconds"], 3600);
    assert_eq!(prepare["server"]["id"], setup.server.id);
    let token = prepare["transfer_token"].as_str().unwrap().to_owned();
    assert_eq!(token.len(), 64);

    let pushed = transfer_calls(&http, &source_node);
    assert_eq!(pushed.len(), 1, "{pushed:?}");
    let push = &pushed[0];
    assert_eq!(push["action"], "push");
    assert_eq!(push["transfer_id"], row.id);
    assert_eq!(push["transfer_token"], token.as_str());
    assert_eq!(push["target_protocol_version"], panel_version::protocol());
    let target_url = push["target_url"].as_str().unwrap();
    assert!(
        target_url.contains(&format!("{}:", setup.target_node.fqdn))
            && target_url.ends_with(&format!("/api/daemon/servers/{}/transfer/receive", setup.server.id)),
        "{target_url}"
    );

    // A later progress callback of the same phase doesn't prepare the target again.
    report_transfer(
        &app,
        &setup.server,
        &row,
        json!({ "transfer_status": "transferring", "transfer_progress": 60 }),
    )
    .await;
    assert_eq!(transfer_calls(&http, &setup.target_node).len(), 1);
    assert_eq!(ServerTransfer::find_or_fail(row.id).await?.progress, Some(60));

    // A late callback from an earlier phase or with less progress is ignored.
    for stale in [
        json!({ "transfer_status": "archiving", "transfer_progress": 90 }),
        json!({ "transfer_status": "transferring", "transfer_progress": 10 }),
    ] {
        report_transfer(&app, &setup.server, &row, stale).await;
        let row = ServerTransfer::find_or_fail(row.id).await?;
        assert_eq!((row.status.as_str(), row.progress), ("transferring", Some(60)));
    }

    Ok(())
}

fn actions(calls: &[Value]) -> Vec<Value> {
    calls.iter().map(|call| call["action"].clone()).collect()
}

/// Reports the archive as ready (`transferring`) with `checksum`, and returns the failed
/// transfer's error and the calls each daemon got.
async fn orchestrate(
    app: &Application,
    setup: &TransferSetup,
    source_node: &Node,
    target_answer: impl Into<laravel::http::client::FakeHandler>,
    source_answer: impl Into<laravel::http::client::FakeHandler>,
    checksum: Option<&str>,
) -> laravel::Result<(ServerTransfer, Vec<Value>, Vec<Value>)> {
    let http = fake_daemon()
        .with(&daemon_url(&setup.target_node, "/api/daemon/*"), target_answer)
        .with(&daemon_url(source_node, "/api/daemon/*"), source_answer);
    let row = transfer(setup, "archiving").await?;
    let mut report = json!({ "transfer_status": "transferring", "transfer_archive_size": 10 });
    if let Some(checksum) = checksum {
        report["transfer_archive_sha256"] = json!(checksum);
    }
    report_transfer(app, &setup.server, &row, report).await;

    Ok((
        ServerTransfer::find_or_fail(row.id).await?,
        transfer_calls(&http, &setup.target_node),
        transfer_calls(&http, source_node),
    ))
}

#[laravel::test]
async fn orchestration_needs_a_valid_archive_checksum(app: Application) -> laravel::Result<()> {
    let (setup, source_node) = orchestration_setup().await?;

    // A malformed checksum is refused by validation; a missing one fails the transfer.
    let mut server = fresh_server(&setup.server).await?;
    update!(server { status: "transferring" }).await?;
    let (failed, target, source) = orchestrate(
        &app,
        &setup,
        &source_node,
        json!({ "ok": true }),
        json!({ "ok": true }),
        None,
    )
    .await?;

    assert_eq!(failed.status, "failed");
    assert_eq!(
        failed.error.as_deref(),
        Some("Transfer archive checksum is missing or invalid.")
    );
    assert!(failed.target_prepared_at.is_none());
    assert_eq!(fresh_server(&setup.server).await?.status, "offline");
    assert!(target.is_empty(), "{target:?}");
    assert_eq!(actions(&source), [json!("cancel")]);

    Ok(())
}

#[laravel::test]
async fn orchestration_needs_an_online_target_node(app: Application) -> laravel::Result<()> {
    let (mut setup, source_node) = orchestration_setup().await?;
    update!(setup.target_node {
        last_seen_at: Some((laravel::now() - 10.minutes()).timestamp()),
    })
    .await?;

    let (failed, target, source) = orchestrate(
        &app,
        &setup,
        &source_node,
        json!({ "ok": true }),
        json!({ "ok": true }),
        Some(ARCHIVE_SHA256),
    )
    .await?;

    assert_eq!(failed.status, "failed");
    assert_eq!(failed.error.as_deref(), Some("The target node is not online."));
    assert!(target.is_empty());
    assert_eq!(actions(&source), [json!("cancel")]);

    Ok(())
}

#[laravel::test]
async fn orchestration_fails_when_the_target_allocation_was_taken(app: Application) -> laravel::Result<()> {
    let (mut setup, source_node) = orchestration_setup().await?;
    other_server_on_target(&mut setup).await?;

    let (failed, target, _) = orchestrate(
        &app,
        &setup,
        &source_node,
        json!({ "ok": true }),
        json!({ "ok": true }),
        Some(ARCHIVE_SHA256),
    )
    .await?;

    assert_eq!(failed.status, "failed");
    assert_eq!(
        failed.error.as_deref(),
        Some("The selected allocation is already assigned to another server.")
    );
    assert!(target.is_empty());
    assert_eq!(fresh_server(&setup.server).await?.node_id, source_node.id);

    Ok(())
}

#[laravel::test]
async fn a_target_refusing_to_prepare_fails_the_transfer(app: Application) -> laravel::Result<()> {
    let (setup, source_node) = orchestration_setup().await?;

    let (failed, target, source) = orchestrate(
        &app,
        &setup,
        &source_node,
        laravel::http::client::response()
            .status(409)
            .json(json!({ "message": "Not enough disk space." })),
        json!({ "ok": true }),
        Some(ARCHIVE_SHA256),
    )
    .await?;

    assert_eq!(failed.status, "failed");
    assert_eq!(failed.error.as_deref(), Some("Not enough disk space."));
    assert_eq!(fresh_server(&setup.server).await?.status, "offline");
    assert_eq!(actions(&target), [json!("prepare"), json!("cancel")]);
    assert_eq!(actions(&source), [json!("cancel")]);

    Ok(())
}

#[laravel::test]
async fn an_unreachable_target_fails_the_transfer(app: Application) -> laravel::Result<()> {
    let (setup, source_node) = orchestration_setup().await?;

    let (failed, target, source) = orchestrate(
        &app,
        &setup,
        &source_node,
        laravel::http::client::failed_connection(),
        json!({ "ok": true }),
        Some(ARCHIVE_SHA256),
    )
    .await?;
    assert_eq!(
        failed.error.as_deref(),
        Some("Could not reach the target daemon to prepare the transfer.")
    );
    assert_eq!(actions(&target), [json!("prepare"), json!("cancel")]);
    assert_eq!(actions(&source), [json!("cancel")]);

    Ok(())
}

#[laravel::test]
async fn an_unreachable_source_fails_the_transfer(app: Application) -> laravel::Result<()> {
    let (setup, source_node) = orchestration_setup().await?;
    let (failed, target, source) = orchestrate(
        &app,
        &setup,
        &source_node,
        json!({ "ok": true }),
        laravel::http::client::failed_connection(),
        Some(ARCHIVE_SHA256),
    )
    .await?;
    assert_eq!(
        failed.error.as_deref(),
        Some("Could not instruct the source daemon to push the transfer archive.")
    );
    assert_eq!(actions(&target), [json!("prepare"), json!("cancel")]);
    assert_eq!(actions(&source), [json!("push"), json!("cancel")]);

    Ok(())
}

#[laravel::test]
async fn a_source_refusing_to_push_fails_the_transfer(app: Application) -> laravel::Result<()> {
    let (setup, source_node) = orchestration_setup().await?;
    let (failed, _, _) = orchestrate(
        &app,
        &setup,
        &source_node,
        json!({ "ok": true }),
        laravel::http::client::response().status(500),
        Some(ARCHIVE_SHA256),
    )
    .await?;
    assert_eq!(
        failed.error.as_deref(),
        Some("Source daemon rejected the transfer push.")
    );

    Ok(())
}

/// The orchestration's failure paths fit in a 2 MiB stack, Rust's default for spawned threads and
/// tokio's for its workers, whatever `RUST_MIN_STACK` the test threads get. Unoptimized builds,
/// which these tests are, need the most stack.
#[test]
fn orchestration_failures_fit_a_default_thread_stack() -> laravel::Result<()> {
    type Test = fn() -> laravel::Result<()>;
    let paths: [(&str, Test); 9] = [
        ("missing checksum", orchestration_needs_a_valid_archive_checksum),
        ("offline target", orchestration_needs_an_online_target_node),
        (
            "taken allocation",
            orchestration_fails_when_the_target_allocation_was_taken,
        ),
        ("target refuses", a_target_refusing_to_prepare_fails_the_transfer),
        ("target unreachable", an_unreachable_target_fails_the_transfer),
        ("source unreachable", an_unreachable_source_fails_the_transfer),
        ("source refuses", a_source_refusing_to_push_fails_the_transfer),
        (
            "reassigned allocation",
            an_active_transfer_fails_cleanly_when_the_target_allocation_was_reassigned,
        ),
        (
            "failure progress",
            transfer_progress_is_recorded_and_a_failure_restores_the_server,
        ),
    ];
    for (path, test) in paths {
        std::thread::Builder::new()
            .name(path.to_owned())
            .stack_size(2 * 1024 * 1024)
            .spawn(test)?
            .join()
            .unwrap_or_else(|_| panic!("the {path} path panicked"))?;
    }
    Ok(())
}

// ---------------------------------------------------------------- SFTP auth

struct SftpSetup {
    node: Node,
    server: Server,
    user: User,
}

/// `sftpAuthDependencies()`: a node whose daemon holds [`SFTP_SECRET`], and a server there owned
/// by `player@example.com` with the password `secret123`.
async fn sftp_setup() -> laravel::Result<SftpSetup> {
    let node = node_with_secret(None, SFTP_SECRET).await?;
    let user = create!(User::factory() {
        email: "player@example.com",
        password: "secret123",
    })
    .await?;
    let allocation = create!(Allocation::factory() { node: &node }).await?;
    let server = create!(Server::factory() {
        node: &node,
        user: &user,
        allocation_id: Some(allocation.id),
    })
    .await?;
    Ok(SftpSetup { node, server, user })
}

async fn sftp_user(email: &str, password: &str) -> laravel::Result<User> {
    create!(User::factory() { email: email, password: password }).await
}

async fn subuser(server: &Server, user: &User, permissions: Value) -> laravel::Result<ServerUser> {
    create!(ServerUser::factory() {
        server: server,
        user: user,
        email: user.email.clone(),
        permissions: permissions,
    })
    .await
}

fn login(app: &Application, username: &str, password: &str) -> laravel::testing::TestRequest {
    app.post("/api/daemon/sftp/auth")
        .json(json!({ "username": username, "password": password }))
        .token(SFTP_SECRET)
}

fn owner(setup: &SftpSetup) -> String {
    format!("player@example.com.{}", setup.server.id)
}

fn sorted(value: &Value) -> Vec<String> {
    let mut list: Vec<String> = serde_json::from_value(value.clone()).unwrap();
    list.sort();
    list
}

fn file_permissions() -> Vec<String> {
    let mut list: Vec<String> = ["file.read", "file.create", "file.update", "file.delete", "file.sftp"]
        .map(str::to_owned)
        .to_vec();
    list.sort();
    list
}

#[laravel::test]
async fn valid_owner_credentials_return_server_info(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;

    login(&app, &owner(&setup), "secret123")
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "server_id": setup.server.id,
            "user_id": setup.user.id,
            "permissions": ["*"],
        }));

    Ok(())
}

#[laravel::test]
async fn subusers_get_their_granular_file_permissions(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    let sub = sftp_user("sub@example.com", "subpass").await?;
    subuser(&setup.server, &sub, json!(["console", "files"])).await?;
    let granular = sftp_user("granular@example.com", "subpass").await?;
    subuser(&setup.server, &granular, json!(["files", "power", "control.console"])).await?;

    for (user, email) in [(&sub, "sub@example.com"), (&granular, "granular@example.com")] {
        let response = login(&app, &format!("{email}.{}", setup.server.id), "subpass").await;
        response
            .assert_ok()
            .assert_json_path("server_id", setup.server.id)
            .assert_json_path("user_id", user.id);
        assert_eq!(sorted(&response.json()["permissions"]), file_permissions(), "{email}");
    }

    Ok(())
}

#[laravel::test]
async fn subusers_need_the_sftp_permission(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    let no_files = sftp_user("nofiles@example.com", "subpass").await?;
    subuser(&setup.server, &no_files, json!(["console", "power"])).await?;
    let sftp_only = sftp_user("sftp-only@example.com", "subpass").await?;
    subuser(&setup.server, &sftp_only, json!(["file.sftp"])).await?;
    let web_only = sftp_user("web-only@example.com", "subpass").await?;
    subuser(&setup.server, &web_only, json!(["file.read"])).await?;

    login(&app, &format!("nofiles@example.com.{}", setup.server.id), "subpass")
        .await
        .assert_forbidden();
    login(&app, &format!("sftp-only@example.com.{}", setup.server.id), "subpass")
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "server_id": setup.server.id,
            "user_id": sftp_only.id,
            "permissions": ["file.sftp"],
        }));
    login(&app, &format!("web-only@example.com.{}", setup.server.id), "subpass")
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn wrong_passwords_strangers_and_bad_usernames_are_rejected(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    sftp_user("stranger@example.com", "strangerpw").await?;

    login(&app, &owner(&setup), "wrongpassword").await.assert_forbidden();
    login(&app, &format!("stranger@example.com.{}", setup.server.id), "strangerpw")
        .await
        .assert_forbidden();
    login(&app, "nodotshere", "secret123").await.assert_forbidden();
    login(
        &app,
        &format!("p\u{200B}layer@example.com.{}", setup.server.id),
        "secret123",
    )
    .await
    .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn sftp_auth_requires_the_daemon_secret(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    let body = json!({ "username": owner(&setup), "password": "secret123" });

    app.post("/api/daemon/sftp/auth")
        .json(&body)
        .await
        .assert_unauthorized()
        .assert_json(json!({ "message": "Missing daemon secret." }));
    app.post("/api/daemon/sftp/auth")
        .json(&body)
        .token("wrong")
        .await
        .assert_unauthorized()
        .assert_json(json!({ "message": "Invalid daemon secret." }));

    // The legacy callback token doesn't authenticate.
    let mut credential = NodeCredential::first_where(NodeCredential::node_id.eq(setup.node.id))
        .await?
        .unwrap();
    update!(credential {
        daemon_callback_token: Some("legacy-callback-token")
    })
    .await?;
    app.post("/api/daemon/sftp/auth")
        .json(&body)
        .token("legacy-callback-token")
        .await
        .assert_unauthorized();

    Ok(())
}

#[laravel::test]
async fn sftp_auth_validates_its_input(app: Application) -> laravel::Result<()> {
    sftp_setup().await?;

    app.post("/api/daemon/sftp/auth")
        .json(json!({}))
        .token(SFTP_SECRET)
        .await
        .assert_unprocessable()
        .assert_invalid(&["username", "password"]);
    app.post("/api/daemon/sftp/auth")
        .json(json!({ "username": "x".repeat(513), "password": "x".repeat(1025), "remote_ip": "not-an-ip" }))
        .token(SFTP_SECRET)
        .await
        .assert_unprocessable()
        .assert_invalid(&["username", "password", "remote_ip"]);

    Ok(())
}

#[laravel::test]
async fn suspended_users_are_rejected_with_the_same_message(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    let suspended_sub = create!(User::factory().suspended() {
        email: "suspended-sub@example.com",
        password: "subpass",
    })
    .await?;
    subuser(&setup.server, &suspended_sub, json!(["console", "files"])).await?;
    create!(User::factory().admin().suspended() {
        email: "suspended-admin@example.com",
        password: "adminpass",
    })
    .await?;
    let mut owner_user = setup.user.clone();
    update!(owner_user {
        suspended_at: Some(laravel::now().timestamp())
    })
    .await?;

    for (username, password) in [
        (owner(&setup), "secret123"),
        (owner(&setup), "wrongpassword"),
        (format!("suspended-sub@example.com.{}", setup.server.id), "subpass"),
        (format!("suspended-admin@example.com.{}", setup.server.id), "adminpass"),
    ] {
        login(&app, &username, password)
            .await
            .assert_forbidden()
            .assert_exact_json(json!({ "message": "Invalid credentials." }));
    }

    Ok(())
}

#[laravel::test]
async fn active_admins_get_wildcard_permissions(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    let admin = create!(User::factory().admin() {
        email: "admin@example.com",
        password: "adminpass",
    })
    .await?;

    login(&app, &format!("admin@example.com.{}", setup.server.id), "adminpass")
        .await
        .assert_ok()
        .assert_exact_json(json!({
            "server_id": setup.server.id,
            "user_id": admin.id,
            "permissions": ["*"],
        }));

    Ok(())
}

#[laravel::test]
async fn the_account_limit_blocks_after_five_failures_even_with_the_right_password(
    app: Application,
) -> laravel::Result<()> {
    let setup = sftp_setup().await?;

    for _ in 0..5 {
        login(&app, &owner(&setup), "wrongpassword").await.assert_forbidden();
    }

    let response = login(&app, &owner(&setup), "secret123").await;
    response
        .assert_too_many_requests()
        .assert_header_present("retry-after")
        .assert_json(json!({ "message": "Too many authentication attempts. Please try again later." }));

    // The window passes.
    app.travel(61.seconds());
    login(&app, &owner(&setup), "secret123").await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn the_account_limit_survives_server_id_rotation_and_case_changes(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;

    for username in [
        owner(&setup),
        "PLAYER@EXAMPLE.COM.999".to_owned(),
        "Player@Example.Com.1234".to_owned(),
        " player@example.com .42".to_owned(),
        "pLaYeR@eXaMpLe.CoM.777".to_owned(),
    ] {
        login(&app, &username, "wrongpassword").await.assert_forbidden();
    }

    login(&app, &owner(&setup), "secret123")
        .await
        .assert_too_many_requests();

    Ok(())
}

#[laravel::test]
async fn limiting_one_account_leaves_others_alone(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    let other = sftp_user("other@example.com", "otherpass").await?;
    subuser(&setup.server, &other, json!(["files"])).await?;

    for _ in 0..5 {
        login(&app, &owner(&setup), "wrongpassword").await.assert_forbidden();
    }

    login(&app, &format!("other@example.com.{}", setup.server.id), "otherpass")
        .await
        .assert_ok();

    Ok(())
}

#[laravel::test]
async fn a_successful_login_clears_failures_and_allows_concurrent_sessions(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;

    for _ in 0..4 {
        login(&app, &owner(&setup), "wrongpassword").await.assert_forbidden();
    }
    for _ in 0..6 {
        login(&app, &owner(&setup), "secret123").await.assert_ok();
    }
    login(&app, &owner(&setup), "wrongpassword").await.assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn an_invalid_daemon_secret_does_not_count_against_the_account(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;

    for _ in 0..6 {
        app.post("/api/daemon/sftp/auth")
            .json(json!({ "username": owner(&setup), "password": "wrongpassword" }))
            .token("wrong-daemon-secret")
            .await
            .assert_unauthorized();
    }

    login(&app, &owner(&setup), "secret123").await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn the_user_and_node_username_buckets_are_enforced(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;

    let user_key = sftp_auth::user_key(setup.user.id);
    for _ in 0..5 {
        rate_limit::hit(&user_key, sftp_auth::account_limit()).await?;
    }
    login(&app, &owner(&setup), "secret123")
        .await
        .assert_too_many_requests()
        .assert_header_present("retry-after");
    rate_limit::clear(&user_key).await?;

    let node_key = sftp_auth::node_username_key(setup.node.id, "player@example.com", setup.server.id);
    for _ in 0..5 {
        rate_limit::hit(&node_key, sftp_auth::account_limit()).await?;
    }
    login(&app, &owner(&setup), "secret123")
        .await
        .assert_too_many_requests();

    Ok(())
}

#[laravel::test]
async fn the_daemon_limiter_keys_unauthenticated_requests_by_ip(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    let body = json!({ "username": "x@example.com.1", "password": "x" });

    for attempt in 0..60 {
        app.post("/api/daemon/sftp/auth")
            .json(&body)
            .token(format!("random-{attempt}"))
            .await
            .assert_unauthorized();
    }
    app.post("/api/daemon/sftp/auth")
        .json(&body)
        .token("random-final")
        .await
        .assert_too_many_requests();

    // A request with the node's secret has the node's own bucket.
    login(&app, &owner(&setup), "secret123").await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn a_node_cannot_use_sftp_auth_as_an_oracle_for_other_nodes(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    let other_node = Node::factory().create().await?;
    let foreign = create!(Server::factory() { node: &other_node, user: &setup.user }).await?;
    let username = format!("player@example.com.{}", foreign.id);

    let correct = login(&app, &username, "secret123").await;
    correct.assert_forbidden();
    let wrong = login(&app, &username, "wrongpassword").await;
    wrong.assert_forbidden();
    assert_eq!(correct.json(), wrong.json());

    Ok(())
}

#[laravel::test]
async fn every_sftp_auth_failure_returns_an_identical_body(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    sftp_user("stranger@example.com", "strangerpw").await?;
    create!(User::factory().admin().suspended() {
        email: "frozen@example.com",
        password: "frozenpw",
    })
    .await?;

    for (username, password) in [
        ("nodotshere".to_owned(), "secret123"),
        (owner(&setup), "wrongpassword"),
        (format!("missing@example.com.{}", setup.server.id), "secret123"),
        ("player@example.com.999999".to_owned(), "secret123"),
        (format!("stranger@example.com.{}", setup.server.id), "strangerpw"),
        (format!("frozen@example.com.{}", setup.server.id), "frozenpw"),
    ] {
        login(&app, &username, password)
            .await
            .assert_forbidden()
            .assert_exact_json(json!({ "message": "Invalid credentials." }));
    }

    Ok(())
}

#[laravel::test]
async fn the_source_ip_limit_blocks_credential_spraying(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    let attempt = |username: String, password: &str, remote_ip: &str| {
        app.post("/api/daemon/sftp/auth")
            .json(json!({ "username": username, "password": password, "remote_ip": remote_ip }))
            .token(SFTP_SECRET)
    };

    for index in 0..20 {
        attempt(
            format!("spray{index}@example.com.{}", setup.server.id),
            "guess",
            "203.0.113.9",
        )
        .await
        .assert_forbidden();
    }

    attempt(owner(&setup), "secret123", "203.0.113.9")
        .await
        .assert_too_many_requests()
        .assert_header_present("retry-after");
    // Spoofing remote_ip in the body must not bypass the peer IP rate limit.
    attempt(owner(&setup), "secret123", "198.51.100.7")
        .await
        .assert_too_many_requests();

    Ok(())
}

#[laravel::test]
async fn successful_logins_do_not_count_against_the_source(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;

    for _ in 0..25 {
        login(&app, &owner(&setup), "secret123").await.assert_ok();
    }

    Ok(())
}

#[laravel::test]
async fn suspended_servers_refuse_sftp_except_to_admins(app: Application) -> laravel::Result<()> {
    let setup = sftp_setup().await?;
    let sub = sftp_user("sub@example.com", "subpass").await?;
    subuser(&setup.server, &sub, json!(["file.sftp"])).await?;
    create!(User::factory().admin() {
        email: "admin@example.com",
        password: "adminpass",
    })
    .await?;
    let mut server = setup.server.clone();
    update!(server {
        suspended_at: Some(laravel::now().timestamp())
    })
    .await?;

    for (username, password) in [
        (owner(&setup), "secret123"),
        (format!("sub@example.com.{}", setup.server.id), "subpass"),
    ] {
        login(&app, &username, password)
            .await
            .assert_forbidden()
            .assert_exact_json(json!({ "message": "Invalid credentials." }));
    }
    login(&app, &format!("admin@example.com.{}", setup.server.id), "adminpass")
        .await
        .assert_ok();

    Ok(())
}
