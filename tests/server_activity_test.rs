//! The per-server activity log: events skyportd reports through `POST /api/daemon/activity`, and
//! the server's activity page.

use app::config::skyport::PROTOCOL_VERSION;
use app::models::{Allocation, ApiKey, Node, NodeCredential, Server, ServerActivity, ServerUser, User};
use app::services::api_keys::{self, NewApiKey};
use app::services::panel_version;
use app::services::server_activity::{self, MAX_EXPORT_ROWS};
use app::support::hashing::sha256_hex;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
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

    let export = format!("/server/{}/activity/export?format=csv", server.id);
    app.get(&export).acting_as(&viewer).await.assert_ok();
    app.get(&export).acting_as(&console_only).await.assert_forbidden();
    app.get(&export).acting_as(&stranger).await.assert_forbidden();

    Ok(())
}

async fn client_key(user: &User, permissions: &[&str]) -> laravel::Result<(ApiKey, String)> {
    Ok(api_keys::create(
        user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Activity Key".to_owned(),
            permissions: permissions.iter().map(|perm| (*perm).to_owned()).collect(),
            ..NewApiKey::default()
        },
    )
    .await?
    .expect("valid key"))
}

#[laravel::test]
async fn new_daemon_events_are_recorded_and_classified(app: Application) -> laravel::Result<()> {
    let owner = User::factory().create().await?;
    let node = node_with_secret(UUID, SECRET).await?;
    let server = server_on(&node, &owner).await?;
    let now = laravel::now().timestamp().as_second();

    let new_events = [
        ("server:lifecycle.crash", "system"),
        ("server:lifecycle.oom", "system"),
        ("server:lifecycle.install.completed", "system"),
        ("server:lifecycle.install.failed", "system"),
        ("server:workflow.completed", "system"),
        ("server:workflow.failed", "system"),
        ("server:backup.completed", "system"),
        ("server:backup.failed", "system"),
        ("server:backup.restored", "system"),
        ("server:backup.restore-failed", "system"),
        ("server:sftp.auth.success", "sftp"),
        ("server:sftp.auth.failed", "sftp"),
    ];

    let payload: Vec<Value> = new_events
        .iter()
        .map(|(event, _)| {
            json!({
                "server_id": server.id,
                "user_id": Value::Null,
                "event": event,
                "metadata": { "reason": "test" },
                "timestamp": now,
            })
        })
        .collect();

    app.post("/api/daemon/activity")
        .token(SECRET)
        .json(report(Value::Array(payload)))
        .await
        .assert_ok()
        .assert_exact_json(json!({ "ok": true, "recorded": new_events.len() }));

    let entries = activity_of(&server).await?;
    assert_eq!(entries.len(), new_events.len());
    for (entry, (expected_event, expected_source)) in entries.iter().zip(new_events.iter()) {
        assert_eq!(entry.event, *expected_event);
        assert_eq!(server_activity::source_of(&entry.event), *expected_source);
    }

    let page = format!("/server/{}/activity?source=system", server.id);
    app.get(&page)
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("filters.source", "system")
        .has_count("activity.data", 10);

    Ok(())
}

#[laravel::test]
async fn filters_search_and_ip_isolation_work_on_inertia_page(app: Application) -> laravel::Result<()> {
    let owner = create!(User::factory() {
        name: "Alice Owner".to_owned(),
        email: "alice@example.com".to_owned(),
    })
    .await?;
    let admin = User::factory().admin().create().await?;
    let node = node_with_secret(UUID, SECRET).await?;
    let server = server_on(&node, &owner).await?;
    let now = laravel::now().timestamp();

    create!(ServerActivity {
        server_id: server.id,
        user_id: Some(owner.id),
        event: "server:console.command",
        ip: Some("198.51.100.42".to_owned()),
        properties: Some(json!({ "command": "say hello-world" })),
        created_at: now,
        updated_at: now,
    })
    .await?;
    create!(ServerActivity {
        server_id: server.id,
        user_id: None,
        event: "server:lifecycle.oom",
        ip: None,
        properties: Some(json!({ "exit_code": 137 })),
        created_at: now.minus(10.days()),
        updated_at: now.minus(10.days()),
    })
    .await?;

    let page = format!("/server/{}/activity", server.id);

    // Non-admin gets canSeeIp=false, filterOptions, and full filter contract.
    app.get(&page)
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("canSeeIp", false)
        .equals("filters.source", "all")
        .equals("filters.search", "")
        .equals("filters.actor", "")
        .equals("filters.event", "")
        .equals("filters.range", "")
        .equals("filters.from", "")
        .equals("filters.to", "")
        .has_count("filterOptions.actors", 2)
        .has_count("filterOptions.events", 2);

    // Non-admin CANNOT probe IPs via search.
    app.get(format!("{page}?search=198.51.100.42"))
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("activity.data", 0);

    // Admin CAN search by IP and sees canSeeIp=true.
    app.get(format!("{page}?search=198.51.100.42"))
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("canSeeIp", true)
        .has_count("activity.data", 1)
        .equals("activity.data.0.ip", "198.51.100.42");

    // Case-insensitive search on properties & actor name.
    app.get(format!("{page}?search=HELLO-WORLD"))
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("activity.data", 1)
        .equals("activity.data.0.event", "server:console.command");

    app.get(format!("{page}?search=alice@example.com"))
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("activity.data", 1);

    // Actor filter: system vs user id.
    app.get(format!("{page}?actor=system"))
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("activity.data", 1)
        .equals("activity.data.0.event", "server:lifecycle.oom");

    app.get(format!("{page}?actor={}", owner.id))
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("activity.data", 1)
        .equals("activity.data.0.event", "server:console.command");

    // Event exact filter.
    app.get(format!("{page}?event=server:lifecycle.oom"))
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("activity.data", 1);

    // Relative range filter (7d excludes the 10-day-old OOM event).
    app.get(format!("{page}?range=7d"))
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("activity.data", 1)
        .equals("activity.data.0.event", "server:console.command");

    // Custom date range filter.
    let old_date = now.minus(10.days()).strftime("%Y-%m-%d").to_string();
    app.get(format!("{page}?range=custom&from={old_date}&to={old_date}"))
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("activity.data", 1)
        .equals("activity.data.0.event", "server:lifecycle.oom");

    Ok(())
}

#[laravel::test]
async fn panel_export_sanitizes_csv_and_restricts_ip_to_admins(app: Application) -> laravel::Result<()> {
    let owner = create!(User::factory() {
        name: "=HYPERLINK(\"http://evil\",\"click\")".to_owned(),
        email: "owner@example.com".to_owned(),
    })
    .await?;
    let admin = User::factory().admin().create().await?;
    let node = node_with_secret(UUID, SECRET).await?;
    let server = server_on(&node, &owner).await?;

    create!(ServerActivity {
        server_id: server.id,
        user_id: Some(owner.id),
        event: "server:console.command",
        ip: Some("203.0.113.77".to_owned()),
        properties: Some(json!({ "command": "+cmd" })),
    })
    .await?;

    let export = format!("/server/{}/activity/export", server.id);

    // Invalid format -> 422.
    app.get(format!("{export}?format=xml"))
        .acting_as(&owner)
        .await
        .assert_unprocessable();

    // Non-admin CSV: no IP column, formula injection escaped, attachment header set.
    let csv_owner = app.get(format!("{export}?format=csv")).acting_as(&owner).await;
    csv_owner.assert_ok().assert_header(
        "content-disposition",
        &format!("attachment; filename=\"server-{}-activity.csv\"", server.id),
    );
    let body = csv_owner.text();
    let first_line = body.lines().next().unwrap_or_default();
    assert!(!first_line.contains(",ip,"), "non-admin CSV must omit ip column");
    assert!(!body.contains("203.0.113.77"), "non-admin CSV must not leak ip");
    assert!(
        body.contains("\"'=HYPERLINK(\"\"http://evil\"\",\"\"click\"\")\""),
        "formula cell must be prefixed with apostrophe and quoted: {body}"
    );

    // Admin CSV: includes IP column and IP value.
    let csv_admin = app.get(format!("{export}?format=csv")).acting_as(&admin).await;
    csv_admin.assert_ok();
    let admin_body = csv_admin.text();
    assert!(admin_body.lines().next().unwrap_or_default().contains(",ip,"));
    assert!(admin_body.contains("203.0.113.77"));

    // Non-admin JSON export (default format): omits `ip` key completely.
    let json_owner = app.get(&export).acting_as(&owner).await;
    json_owner.assert_ok().assert_header(
        "content-disposition",
        &format!("attachment; filename=\"server-{}-activity.json\"", server.id),
    );
    let rows: Vec<Value> = serde_json::from_str(&json_owner.text()).expect("valid json");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].get("ip").is_none(), "non-admin JSON export must omit ip");

    // Admin JSON export: includes `ip`.
    let json_admin = app.get(format!("{export}?format=json")).acting_as(&admin).await;
    json_admin.assert_ok();
    let admin_rows: Vec<Value> = serde_json::from_str(&json_admin.text()).expect("valid json");
    assert_eq!(admin_rows[0]["ip"], "203.0.113.77");

    Ok(())
}

#[laravel::test]
async fn export_is_capped_at_ten_thousand_rows(app: Application) -> laravel::Result<()> {
    let owner = User::factory().create().await?;
    let node = node_with_secret(UUID, SECRET).await?;
    let server = server_on(&node, &owner).await?;

    // Bulk insert MAX_EXPORT_ROWS + 5 rows directly for speed.
    let total = (MAX_EXPORT_ROWS + 5) as i64;
    let server_id = server.id;
    db::query!(
        "WITH RECURSIVE cnt(x) AS (
            SELECT 1
            UNION ALL
            SELECT x + 1 FROM cnt WHERE x < {total}
         )
         INSERT INTO server_activities (server_id, event, properties, created_at, updated_at)
         SELECT {server_id}, 'server:lifecycle.crash', '{{}}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP FROM cnt"
    )
    .update()
    .await?;

    let response = app
        .get(format!("/server/{}/activity/export?format=json", server.id))
        .acting_as(&owner)
        .await;
    response.assert_ok();
    let rows: Vec<Value> = serde_json::from_str(&response.text()).expect("valid json");
    assert_eq!(rows.len(), MAX_EXPORT_ROWS);

    Ok(())
}

#[laravel::test]
async fn client_api_activity_and_export_enforce_permissions_and_ip_privacy(app: Application) -> laravel::Result<()> {
    let owner = User::factory().create().await?;
    let admin = User::factory().admin().create().await?;
    let subuser_allowed = User::factory().create().await?;
    let subuser_denied = User::factory().create().await?;
    let node = node_with_secret(UUID, SECRET).await?;
    let server = server_on(&node, &owner).await?;

    create!(ServerUser::factory() {
        server: &server,
        user: &subuser_allowed,
        email: subuser_allowed.email.clone(),
        permissions: json!(["activity.read"]),
    })
    .await?;
    create!(ServerUser::factory() {
        server: &server,
        user: &subuser_denied,
        email: subuser_denied.email.clone(),
        permissions: json!(["control.console"]),
    })
    .await?;

    create!(ServerActivity {
        server_id: server.id,
        user_id: Some(owner.id),
        event: "server:backup.completed",
        ip: Some("192.0.2.55".to_owned()),
        properties: Some(json!({ "name": "nightly" })),
    })
    .await?;

    let (_, owner_read_token) = client_key(&owner, &["activity.read"]).await?;
    let (_, owner_other_token) = client_key(&owner, &["server.read"]).await?;
    let (_, admin_token) = client_key(&admin, &["activity.read"]).await?;
    let (_, sub_allowed_token) = client_key(&subuser_allowed, &["activity.read"]).await?;
    let (_, sub_denied_token) = client_key(&subuser_denied, &["activity.read"]).await?;

    let list_url = format!("/api/v1/client/servers/{}/activity", server.id);
    let export_url = format!("/api/v1/client/servers/{}/activity/export", server.id);

    // Key without activity.read -> 403.
    app.get(&list_url).token(&owner_other_token).await.assert_forbidden();
    app.get(&export_url).token(&owner_other_token).await.assert_forbidden();

    // Subuser without activity.read (even with key holding activity.read) -> 403.
    app.get(&list_url).token(&sub_denied_token).await.assert_forbidden();
    app.get(&export_url).token(&sub_denied_token).await.assert_forbidden();

    // Subuser WITH activity.read + key WITH activity.read -> 200, no IP exposed.
    let sub_list = app.get(&list_url).token(&sub_allowed_token).await;
    sub_list
        .assert_ok()
        .assert_json_path("object", "list")
        .assert_json_path("data.0.object", "server_activity")
        .assert_json_path("data.0.attributes.source", "system")
        .assert_json_path("data.0.attributes.event", "server:backup.completed");
    let sub_json: Value = serde_json::from_str(&sub_list.text()).expect("json");
    assert!(sub_json["data"][0]["attributes"].get("ip").is_none());

    // Non-admin owner cannot search by IP via Client API.
    app.get(format!("{list_url}?search=192.0.2.55"))
        .token(&owner_read_token)
        .await
        .assert_ok()
        .assert_json_path("meta.pagination.total", 0);

    // Admin CAN search by IP and receives `ip` in Client API list and export.
    app.get(format!("{list_url}?search=192.0.2.55"))
        .token(&admin_token)
        .await
        .assert_ok()
        .assert_json_path("meta.pagination.total", 1)
        .assert_json_path("data.0.attributes.ip", "192.0.2.55");

    // Client API export: CSV, JSON, and 422 on invalid format.
    app.get(format!("{export_url}?format=yaml"))
        .token(&owner_read_token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "format");

    let api_csv = app
        .get(format!("{export_url}?format=csv"))
        .token(&owner_read_token)
        .await;
    api_csv.assert_ok().assert_header(
        "content-disposition",
        &format!("attachment; filename=\"server-{}-activity.csv\"", server.id),
    );
    assert!(!api_csv.text().contains("192.0.2.55"));

    let api_admin_json = app.get(format!("{export_url}?format=json")).token(&admin_token).await;
    api_admin_json.assert_ok();
    let exported: Vec<Value> = serde_json::from_str(&api_admin_json.text()).expect("json");
    assert_eq!(exported.len(), 1);
    assert_eq!(exported[0]["ip"], "192.0.2.55");

    Ok(())
}
