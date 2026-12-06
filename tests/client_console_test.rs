//! Ports of `ServerConsoleTest`, `ServerWebsocketTest`, `ServerTransferLockTest`,
//! `DeletedServerHandlingTest` and `ClientRateLimitTest` (area B).

mod client_support;

use app::models::{Allocation, Server, ServerTransfer};
use app::testing::{DAEMON_TOKEN, fake_daemon};
use client_support::*;
use laravel::http::Method;
use laravel::http::client;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::json;

#[laravel::test]
async fn server_owner_can_view_the_console_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;

    app.get(format!("/server/{}/console", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .component("server/console")
        .equals("server.id", f.server.id)
        .equals("server.name", "Alpha")
        .equals("server.cpu_limit", f.server.cpu_limit)
        .equals("server.memory_mib", f.server.memory_mib)
        .equals("server.disk_mib", f.server.disk_mib)
        .equals("server.cargo.name", "Paper")
        .equals("server.node.name", f.node.name.as_str())
        .equals("server.node.online", false)
        .equals("server.allocation.port", 25565)
        .equals("server.allocation.ip_alias", "play.example.test")
        .equals("server.allowed_actions.start", true)
        .equals("server.allowed_actions.reinstall", true)
        .equals("server.allowed_actions.kill", false)
        .has_count("serverSwitcher", 1)
        .equals("serverSwitcher.0.id", f.server.id)
        .equals("serverAccess.isOwner", true)
        .equals("serverTransfer", json!(null));

    Ok(())
}

#[laravel::test]
async fn removed_server_filesystem_page_is_not_found(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;

    app.get(format!("/server/{}/filesystem", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_status(404);

    Ok(())
}

#[laravel::test]
async fn admin_can_view_the_console_page_for_any_server(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let admin = app::testing::admin().await?;
    let mut node = f.node.clone();
    update!(node {
        status: "online",
        last_seen_at: Some(laravel::now().timestamp())
    })
    .await?;

    app.get(format!("/server/{}/console", f.server.id))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("server.node.online", true)
        .has_count("serverSwitcher", 1)
        .equals("serverSwitcher.0.name", "Alpha");

    Ok(())
}

#[laravel::test]
async fn console_page_still_renders_when_the_primary_allocation_has_been_removed(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    Allocation::find_or_fail(f.allocation.id).await?.delete().await?;

    app.get(format!("/server/{}/console", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("server.allocation", json!(null));

    Ok(())
}

#[laravel::test]
async fn other_users_and_subusers_without_console_cannot_view_the_console_page(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let stranger = app::testing::user().await?;
    let subuser = subuser(&f, &["file.read"]).await?;
    let console_user = subuser_with(&f, &["control.console"]).await?;

    app.get(format!("/server/{}/console", f.server.id))
        .acting_as(&stranger)
        .await
        .assert_status(403);
    app.get(format!("/server/{}/console", f.server.id))
        .acting_as(&subuser)
        .await
        .assert_status(403);
    app.get(format!("/server/{}/console", f.server.id))
        .acting_as(&console_user)
        .await
        .assert_ok();

    Ok(())
}

async fn subuser_with(f: &Fixture, permissions: &[&str]) -> laravel::Result<app::models::User> {
    subuser(f, permissions).await
}

#[laravel::test]
async fn server_owner_can_send_an_allowed_power_action(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(&server_url(&f, "/power"), ok());

    app.post(format!("/api/client/servers/{}/power", f.server.id))
        .acting_as(&f.owner)
        .json(json!({ "signal": "start" }))
        .await
        .assert_ok()
        .assert_json(json!({ "ok": true, "server": { "id": f.server.id, "status": "offline" } }));

    let server_id = f.server.id;
    http.assert_sent(move |request| {
        request.method() == Method::POST
            && request.url() == format!("https://node.example.com:2800/api/daemon/servers/{server_id}/power")
            && request.has_header("authorization", &format!("Bearer {DAEMON_TOKEN}"))
            && request.data()["protocol_version"] == 3
            && request.data()["signal"] == "start"
            && request.data()["uuid"] == NODE_UUID
    });

    Ok(())
}

#[laravel::test]
async fn server_owner_can_request_a_reinstall_and_stop_and_restart(app: Application) -> laravel::Result<()> {
    let f = fixture_with_status("running").await?;
    let http = fake_daemon().with(&server_url(&f, "/power"), ok());

    for signal in ["reinstall", "stop", "restart"] {
        app.post(format!("/api/client/servers/{}/power", f.server.id))
            .acting_as(&f.owner)
            .json(json!({ "signal": signal }))
            .await
            .assert_ok()
            .assert_json(json!({ "server": { "allowed_actions": { "reinstall": true, "stop": true } } }));
    }
    http.assert_sent_count(3);

    Ok(())
}

#[laravel::test]
async fn unsupported_power_actions_are_rejected_by_validation(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon();

    app.post(format!("/api/client/servers/{}/power", f.server.id))
        .acting_as(&f.owner)
        .json(json!({ "signal": "explode" }))
        .await
        .assert_status(422)
        .assert_invalid(&["signal"]);
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn power_actions_require_daemon_callback_configuration(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let mut node = f.node.clone();
    update!(node {
        daemon_uuid: None::<String>
    })
    .await?;
    let http = fake_daemon();

    app.post(format!("/api/client/servers/{}/power", f.server.id))
        .acting_as(&f.owner)
        .json(json!({ "signal": "start" }))
        .await
        .assert_status(422)
        .assert_json(json!({ "message": "Power controls are not available for this server yet." }));
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn power_failures_report_the_daemon_message(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let url = format!("/api/client/servers/{}/power", f.server.id);

    let _http = fake_daemon().with(
        &server_url(&f, "/power"),
        client::response()
            .status(409)
            .json(json!({ "message": "Already starting." })),
    );
    app.post(&url)
        .acting_as(&f.owner)
        .json(json!({ "signal": "start" }))
        .await
        .assert_status(422)
        .assert_json(json!({ "message": "Already starting." }));
    drop(_http);

    let _http = fake_daemon().with(&server_url(&f, "/power"), 500);
    app.post(&url)
        .acting_as(&f.owner)
        .json(json!({ "signal": "start" }))
        .await
        .assert_status(422)
        .assert_json(json!({ "message": "The daemon rejected the power action." }));
    drop(_http);

    let _http = fake_daemon().with(&server_url(&f, "/power"), client::failed_connection());
    app.post(&url)
        .acting_as(&f.owner)
        .json(json!({ "signal": "start" }))
        .await
        .assert_status(422)
        .assert_json(json!({ "message": "Failed to contact the daemon for this server." }));

    let mut node = f.node.clone();
    update!(node {
        fqdn: "169.254.169.254"
    })
    .await?;
    app.post(&url)
        .acting_as(&f.owner)
        .json(json!({ "signal": "start" }))
        .await
        .assert_status(422)
        .assert_json(json!({ "message": "The node has an invalid FQDN." }));

    Ok(())
}

#[laravel::test]
async fn subusers_need_the_permission_of_each_power_signal(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(&server_url(&f, "/power"), ok());
    let starter = subuser(&f, &["control.start"]).await?;
    let legacy = subuser(&f, &["power"]).await?;
    let stranger = app::testing::user().await?;
    let url = format!("/api/client/servers/{}/power", f.server.id);

    let post = |user: &app::models::User, signal: &'static str| {
        app.post(&url).acting_as(user).json(json!({ "signal": signal }))
    };
    post(&starter, "start").await.assert_ok();
    post(&starter, "stop").await.assert_status(403);
    post(&starter, "reinstall").await.assert_status(403);
    // Authorization runs before validation: an unknown signal is a validation error for anyone
    // holding a power permission, and a 403 for everyone else.
    post(&starter, "explode").await.assert_status(422);
    post(&legacy, "kill").await.assert_ok();
    post(&legacy, "reinstall").await.assert_status(403);
    post(&stranger, "start").await.assert_status(403);
    post(&stranger, "explode").await.assert_status(403);

    let admin = app::testing::admin().await?;
    post(&admin, "reinstall").await.assert_ok();

    // Reinstalling is its own permission, which the legacy `power` umbrella never granted.
    let reinstaller = subuser(&f, &["control.reinstall"]).await?;
    post(&reinstaller, "reinstall").await.assert_ok();
    post(&reinstaller, "start").await.assert_status(403);
    post(&reinstaller, "explode").await.assert_status(422);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_fetch_websocket_credentials(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;

    let response = app
        .get(format!("/api/client/servers/{}/websocket", f.server.id))
        .acting_as(&f.owner)
        .await;
    response.assert_ok();
    let data = &response.json()["data"];
    let socket = data["socket"].as_str().unwrap();
    assert_eq!(
        socket,
        format!(
            "wss://node.example.com:2800/api/daemon/servers/{}/ws?uuid={NODE_UUID}&panel_version={}&protocol_version=3",
            f.server.id,
            app::config::Skyport::current().version()
        )
    );
    assert!(data["expires_at"].as_str().unwrap().ends_with("+00:00"));

    let token = data["token"].as_str().unwrap();
    let (payload_hex, signature) = token.split_once('.').unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&hex::decode(payload_hex).unwrap()).unwrap();
    assert_eq!(payload["permissions"], json!(["*"]));
    assert_eq!(payload["server_id"], f.server.id);
    assert_eq!(payload["daemon_uuid"], NODE_UUID);
    assert_eq!(payload["protocol_version"], 3);
    assert!(payload["exp"].as_i64().unwrap() > laravel::now().timestamp().as_second());

    use hmac::Mac;
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(DAEMON_TOKEN.as_bytes()).unwrap();
    mac.update(payload_hex.as_bytes());
    assert_eq!(signature, hex::encode(mac.finalize().into_bytes()));

    Ok(())
}

#[laravel::test]
async fn subusers_get_granular_websocket_permissions(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let legacy = subuser(&f, &["console", "power", "file.read"]).await?;
    let without_console = subuser(&f, &["control.start"]).await?;
    let admin = app::testing::admin().await?;

    let response = app
        .get(format!("/api/client/servers/{}/websocket", f.server.id))
        .acting_as(&legacy)
        .await;
    response.assert_ok();
    let token = response.json()["data"]["token"].as_str().unwrap().to_owned();
    let payload: serde_json::Value =
        serde_json::from_slice(&hex::decode(token.split_once('.').unwrap().0).unwrap()).unwrap();
    assert_eq!(
        payload["permissions"],
        json!([
            "control.console",
            "control.start",
            "control.stop",
            "control.restart",
            "control.kill",
            "file.read"
        ])
    );

    app.get(format!("/api/client/servers/{}/websocket", f.server.id))
        .acting_as(&without_console)
        .await
        .assert_status(403);
    let response = app
        .get(format!("/api/client/servers/{}/websocket", f.server.id))
        .acting_as(&admin)
        .await;
    response.assert_ok();

    Ok(())
}

#[laravel::test]
async fn websocket_credentials_need_an_enrolled_node(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let mut node = f.node.clone();
    update!(node {
        daemon_uuid: None::<String>
    })
    .await?;

    app.get(format!("/api/client/servers/{}/websocket", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_status(422)
        .assert_json(json!({ "message": "The websocket is not available for this server yet." }));

    update!(node {
        daemon_uuid: Some(NODE_UUID.to_owned()),
        fqdn: "metadata"
    })
    .await?;
    app.get(format!("/api/client/servers/{}/websocket", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_status(422)
        .assert_json(json!({ "message": "The node has an invalid FQDN." }));

    Ok(())
}

async fn start_transfer(f: &Fixture, status: &str, progress: i64) -> laravel::Result<ServerTransfer> {
    let mut server = f.server.clone();
    update!(server { status: "transferring" }).await?;
    let (server_id, node_id, allocation_id, status) = (f.server.id, f.node.id, f.allocation.id, status.to_owned());
    ServerTransfer::factory()
        .state(move |transfer, _| {
            transfer
                .server_id(server_id)
                .source_node_id(node_id)
                .target_node_id(node_id)
                .target_allocation_id(allocation_id)
                .status(status.clone())
                .progress(Some(progress))
        })
        .create()
        .await
}

#[laravel::test]
async fn power_and_websockets_are_refused_while_the_server_is_being_transferred(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    start_transfer(&f, "transferring", 40).await?;
    let http = fake_daemon();
    let starter = subuser(&f, &["control.console", "control.start"]).await?;

    for signal in ["start", "reinstall"] {
        app.post(format!("/api/client/servers/{}/power", f.server.id))
            .acting_as(&f.owner)
            .json(json!({ "signal": signal }))
            .await
            .assert_status(422)
            .assert_json(json!({
                "message": "This server is being transferred to another node. Power actions are unavailable until the transfer completes."
            }));
    }
    app.post(format!("/api/client/servers/{}/power", f.server.id))
        .acting_as(&starter)
        .json(json!({ "signal": "start" }))
        .await
        .assert_status(422);
    for user in [&f.owner, &starter] {
        app.get(format!("/api/client/servers/{}/websocket", f.server.id))
            .acting_as(user)
            .await
            .assert_status(422)
            .assert_json(json!({
                "message": "The console is unavailable while this server is being transferred to another node."
            }));
    }
    http.assert_nothing_sent();

    app.get(format!("/server/{}/console", f.server.id))
        .acting_as(&starter)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("serverTransfer.status", "transferring")
        .equals("serverTransfer.progress", 40);

    Ok(())
}

#[laravel::test]
async fn transfer_status_endpoint_reports_progress_and_releases_the_lock_when_done(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let mut transfer = start_transfer(&f, "extracting", 75).await?;
    let url = format!("/api/client/servers/{}/transfer", f.server.id);

    app.get(&url)
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_json(json!({ "transferring": true, "transfer": { "status": "extracting", "progress": 75 } }));

    update!(transfer { status: "completed" }).await?;
    let mut server = Server::find_or_fail(f.server.id).await?;
    update!(server { status: "offline" }).await?;
    app.get(&url)
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_json(json!({ "transferring": false, "transfer": null }));

    let subuser = subuser(&f, &[]).await?;
    app.get(&url).acting_as(&subuser).await.assert_ok();
    let stranger = app::testing::user().await?;
    app.get(&url).acting_as(&stranger).await.assert_status(403);

    Ok(())
}

#[laravel::test]
async fn refreshing_a_deleted_server_page_redirects_home_and_prunes_recent_servers(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let missing = f.server.id + 1000;

    for subpath in [
        "console",
        "files",
        "backups",
        "databases",
        "networking/allocations",
        "networking/firewall",
        "networking/interconnect",
        "settings",
        "users",
        "workflows",
    ] {
        app.get(format!("/server/{missing}/{subpath}"))
            .acting_as(&f.owner)
            .with_session(json!({ "recent_server_ids": [missing, f.server.id] }))
            .await
            .assert_redirect_to("/home")
            .assert_session_has("warning", "Server not found or has been deleted.")
            .assert_session_has("recent_server_ids", json!([f.server.id]));
    }

    app.delete(format!("/server/{missing}/workflows/1"))
        .acting_as(&f.owner)
        .await
        .assert_status(303)
        .assert_redirect_to("/home");

    Ok(())
}

#[laravel::test]
async fn deleted_servers_still_404_for_guests_and_json(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let missing = f.server.id + 1000;

    app.get(format!("/server/{missing}/console"))
        .await
        .assert_redirect_to("/login");
    app.get(format!("/api/client/servers/{missing}/transfer"))
        .acting_as(&f.owner)
        .await
        .assert_status(404);
    app.get(format!("/server/{missing}/console"))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .await
        .assert_status(404);
    app.get("/server/not-a-number/console")
        .acting_as(&f.owner)
        .await
        .assert_redirect_to("/home");

    Ok(())
}

#[laravel::test]
async fn web_power_route_is_throttled_per_user(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(&server_url(&f, "/power"), ok());

    for _ in 0..30 {
        app.post(format!("/api/client/servers/{}/power", f.server.id))
            .acting_as(&f.owner)
            .json(json!({ "signal": "start" }))
            .await
            .assert_ok();
    }
    app.post(format!("/api/client/servers/{}/power", f.server.id))
        .acting_as(&f.owner)
        .json(json!({ "signal": "start" }))
        .await
        .assert_too_many_requests();

    Ok(())
}
