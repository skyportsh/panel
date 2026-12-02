//! The daemon HTTP client core (`src/daemon/mod.rs`).

use app::daemon::{DaemonClient, DaemonError};
use app::models::{Node, Server};
use app::testing::{DAEMON_TOKEN, daemon_url, enrolled_node, fake_daemon};
use laravel::http::Method;
use laravel::http::client;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::json;

#[laravel::test]
async fn nodes_without_a_credential_are_not_configured(_app: Application) -> laravel::Result<()> {
    let node = Node::factory().create().await?;

    assert!(matches!(
        DaemonClient::for_node(&node).await,
        Err(DaemonError::NotConfigured)
    ));

    let mut node = enrolled_node().await?;
    update!(node {
        daemon_uuid: None::<String>
    })
    .await?;
    assert!(matches!(
        DaemonClient::for_node(&node).await,
        Err(DaemonError::NotConfigured)
    ));

    Ok(())
}

#[laravel::test]
async fn urls_follow_the_node_scheme_and_reject_unsafe_paths(_app: Application) -> laravel::Result<()> {
    let mut node = enrolled_node().await?;
    update!(node {
        use_ssl: true,
        fqdn: "node.example.com",
        daemon_port: 8443
    })
    .await?;
    let daemon = DaemonClient::for_node(&node).await.unwrap();

    assert_eq!(
        daemon.url("/api/daemon/x").unwrap(),
        "https://node.example.com:8443/api/daemon/x"
    );
    assert_eq!(daemon.websocket_url("/ws").unwrap(), "wss://node.example.com:8443/ws");
    assert_eq!(daemon.token(), DAEMON_TOKEN);
    assert_eq!(daemon.node_id(), node.id);
    for path in ["relative", "//evil.example.com/x", "/a\r\nb", "/a\0"] {
        assert!(matches!(daemon.url(path), Err(DaemonError::InvalidUrl(_))), "{path}");
        assert!(
            matches!(daemon.websocket_url(path), Err(DaemonError::InvalidUrl(_))),
            "{path}"
        );
    }
    assert!(!format!("{daemon:?}").contains(DAEMON_TOKEN));

    update!(node { use_ssl: false }).await?;
    let daemon = DaemonClient::for_node(&node).await.unwrap();
    assert_eq!(daemon.url("/a").unwrap(), "http://node.example.com:8443/a");
    assert_eq!(daemon.websocket_url("/a").unwrap(), "ws://node.example.com:8443/a");

    update!(node {
        fqdn: "169.254.169.254"
    })
    .await?;
    assert!(matches!(
        DaemonClient::for_node(&node).await,
        Err(DaemonError::InvalidUrl(_))
    ));
    update!(node {
        fqdn: "node.example.com",
        daemon_port: 0
    })
    .await?;
    assert!(matches!(
        DaemonClient::for_node(&node).await,
        Err(DaemonError::InvalidUrl(_))
    ));
    update!(node { daemon_port: 65536 }).await?;
    assert!(matches!(
        DaemonClient::for_node(&node).await,
        Err(DaemonError::InvalidUrl(_))
    ));

    Ok(())
}

#[laravel::test]
async fn calls_send_the_token_and_identity(_app: Application) -> laravel::Result<()> {
    let node = enrolled_node().await?;
    let node_id = node.id;
    let server = Server::factory()
        .state(move |server, _| server.node_id(node_id))
        .create()
        .await?;
    let http = fake_daemon().with(&daemon_url(&node, "/api/daemon/*"), json!({ "ok": true }));
    let daemon = DaemonClient::for_server(&server).await.unwrap();

    let response = daemon
        .post("/api/daemon/post", json!({ "signal": "start" }))
        .await
        .unwrap();
    assert_eq!(DaemonClient::json_object(&response).unwrap()["ok"], json!(true));
    daemon.get("/api/daemon/get", json!({ "path": "/" })).await.unwrap();
    daemon.delete("/api/daemon/delete", json!(null)).await.unwrap();

    http.assert_sent(|request| {
        request.method() == Method::POST
            && request.url().ends_with("/api/daemon/post")
            && request.has_header("authorization", &format!("Bearer {DAEMON_TOKEN}"))
            && request.has_header("accept", "application/json")
            && request.data()["signal"] == "start"
            && request.data()["protocol_version"] == 3
            && request.data()["uuid"] == "11111111-2222-3333-4444-555555555555"
            && request.data()["panel_version"].is_string()
    });
    http.assert_sent(|request| {
        request.method() == Method::GET
            && request.url().contains("/api/daemon/get?")
            && request.url().contains("protocol_version=3")
            && request.url().contains("uuid=11111111")
            && request.url().contains("path=%2F")
    });
    http.assert_sent(|request| request.method() == Method::DELETE && request.data()["uuid"].is_string());

    Ok(())
}

#[laravel::test]
async fn errors_carry_the_daemon_message(_app: Application) -> laravel::Result<()> {
    let node = enrolled_node().await?;
    let _http = fake_daemon()
        .with(
            &daemon_url(&node, "/rejected"),
            client::response()
                .status(409)
                .json(json!({ "message": "Server is busy." })),
        )
        .with(&daemon_url(&node, "/silent"), 500)
        .with(
            &daemon_url(&node, "/empty"),
            client::response().status(422).json(json!({ "message": "" })),
        )
        .with(&daemon_url(&node, "/offline*"), client::failed_connection())
        .with(&daemon_url(&node, "/list*"), json!([1, 2]));
    let daemon = DaemonClient::for_node(&node).await.unwrap();

    let error = daemon.post("/rejected", json!({})).await.unwrap_err();
    assert_eq!(error.response().unwrap().status(), 409);
    assert_eq!(error.message_or("fallback"), "Server is busy.");

    let error = daemon.post("/silent", json!({})).await.unwrap_err();
    assert!(matches!(error, DaemonError::Rejected(_)));
    assert_eq!(error.message_or("fallback"), "fallback");
    assert_eq!(
        daemon
            .post("/empty", json!({}))
            .await
            .unwrap_err()
            .message_or("fallback"),
        "fallback"
    );

    let error = daemon.get("/offline", json!({})).await.unwrap_err();
    assert!(matches!(error, DaemonError::Connection(_)));
    assert!(error.response().is_none());
    assert_eq!(error.message_or("fallback"), "fallback");

    let response = daemon.get("/list", json!({})).await.unwrap();
    assert!(matches!(
        DaemonClient::json_object(&response),
        Err(DaemonError::InvalidResponse)
    ));

    let request = daemon.request(Method::PUT, "/rejected").unwrap().ensure_successful();
    assert!(matches!(
        DaemonClient::send(request).await,
        Err(DaemonError::Rejected(_))
    ));

    Ok(())
}
