//! The Client API's servers, websocket, power and file endpoints. Ports the server and file parts
//! of `tests/Feature/Api/V1/ClientServersApiTest.php` and `ClientApiPermissionsTest.php`, plus
//! denials, validation errors, daemon failures and 404s PHP leaves untested.

use app::config::skyport::Skyport;
use app::models::{Allocation, ApiKey, Cargo, Node, NodeCredential, Server, ServerUser, User, UserActivity};
use app::services::api_keys::{self, NewApiKey};
use app::testing::{DAEMON_TOKEN, daemon_url, fake_daemon};
use hmac::{Hmac, Mac};
use laravel::http::Method;
use laravel::http::client::{self, Attachment};
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use sha2::Sha256;

const UUID: &str = "11111111-2222-3333-4444-555555555555";

struct Fixture {
    owner: User,
    node: Node,
    cargo: Cargo,
    allocation: Allocation,
    server: Server,
    token: String,
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

async fn issue(user: &User, permissions: &[&str], allowed_servers: Option<Vec<i64>>) -> laravel::Result<String> {
    let (_, token) = api_keys::create(
        user,
        ApiKey::TYPE_CLIENT,
        NewApiKey {
            name: "Key".to_owned(),
            permissions: strings(permissions),
            allowed_servers,
            ..NewApiKey::default()
        },
    )
    .await?
    .expect("the key is valid");
    Ok(token)
}

/// `clientApiFixture`: an enrolled online node at `fqdn`, a cargo, a primary allocation and a
/// running server owned by `owner`, with a full Client key for the owner.
async fn fixture_for(owner: User, fqdn: &str, name: &str) -> laravel::Result<Fixture> {
    let uuid = if fqdn == "node.example.com" {
        UUID.to_owned()
    } else {
        format!("uuid-{fqdn}")
    };
    let mut node = Node::factory()
        .state(move |node, _| node.daemon_uuid(Some(uuid.clone())))
        .create()
        .await?;
    let node_id = node.id;
    NodeCredential::factory()
        .state(move |credential, _| credential.node_id(node_id).daemon_callback_token(Some(DAEMON_TOKEN)))
        .create()
        .await?;
    update!(node {
        fqdn: fqdn,
        daemon_port: 2800,
        use_ssl: true,
        status: "online",
        last_seen_at: Some(laravel::now().timestamp())
    })
    .await?;
    let cargo = Cargo::factory()
        .state(|cargo, _| cargo.docker_images(Some(json!({ "Java 21": "ghcr.io/skyport/java:21" }))))
        .create()
        .await?;
    let mut allocation = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).bind_ip("0.0.0.0").port(25565))
        .create()
        .await?;
    let (owner_id, cargo_id, allocation_id, name) = (owner.id, cargo.id, allocation.id, name.to_owned());
    let server = Server::factory()
        .state(move |server, _| {
            server
                .user_id(owner_id)
                .node_id(node_id)
                .cargo_id(cargo_id)
                .allocation_id(Some(allocation_id))
                .name(name.clone())
                .docker_image(Some("ghcr.io/skyport/java:21".to_owned()))
                .backup_limit(3)
                .database_limit(3)
                .allocation_limit(Some(5))
                .memory_mib(2048)
                .cpu_limit(200)
                .disk_mib(10240)
                .status("running")
        })
        .create()
        .await?;
    update!(allocation {
        server_id: Some(server.id)
    })
    .await?;
    let token = issue(&owner, &["*"], None).await?;

    Ok(Fixture {
        owner,
        node,
        cargo,
        allocation,
        server,
        token,
    })
}

async fn fixture() -> laravel::Result<Fixture> {
    fixture_for(app::testing::user().await?, "node.example.com", "Main Survival").await
}

async fn share(server: &Server, user: &User, permissions: &[&str]) -> laravel::Result<ServerUser> {
    let (server_id, user_id, email, permissions) = (server.id, user.id, user.email.clone(), json!(permissions));
    ServerUser::factory()
        .state(move |subuser, _| {
            subuser
                .server_id(server_id)
                .user_id(user_id)
                .email(email.clone())
                .permissions(permissions.clone())
        })
        .create()
        .await
}

fn server_url(f: &Fixture, path: &str) -> String {
    daemon_url(&f.node, &format!("/api/daemon/servers/{}{path}", f.server.id))
}

/// The claims of a websocket token, after checking its signature with the node's token.
fn token_claims(token: &str) -> Value {
    let (payload_hex, signature) = token.split_once('.').expect("a signed token");
    let mut mac = Hmac::<Sha256>::new_from_slice(DAEMON_TOKEN.as_bytes()).unwrap();
    mac.update(payload_hex.as_bytes());
    assert_eq!(signature, hex::encode(mac.finalize().into_bytes()));
    serde_json::from_slice(&hex::decode(payload_hex).unwrap()).unwrap()
}

fn permissions_of(claims: &Value) -> Vec<String> {
    serde_json::from_value(claims["permissions"].clone()).unwrap()
}

// ---------------------------------------------------------------- servers

#[laravel::test]
async fn client_server_list_supports_cursor_pagination_eager_includes_and_power_dispatch(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(&server_url(&f, "/power"), json!({ "ok": true }));
    let node_id = f.node.id;
    let second_allocation = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id))
        .create()
        .await?;
    let (owner_id, cargo_id, allocation_id) = (f.owner.id, f.cargo.id, second_allocation.id);
    Server::factory()
        .state(move |server, _| {
            server
                .user_id(owner_id)
                .node_id(node_id)
                .cargo_id(cargo_id)
                .allocation_id(Some(allocation_id))
                .name("Creative Hub")
                .status("offline")
        })
        .create()
        .await?;

    let list = app
        .get("/api/v1/client/servers?pagination=cursor&per_page=1&include=node,cargo,allocation")
        .token(&f.token)
        .await;
    list.assert_ok()
        .assert_json_path("meta.pagination.mode", "cursor")
        .assert_json_path("meta.pagination.has_more_pages", true)
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.node.fqdn", "node.example.com")
        .assert_json_path("data.0.attributes.cargo.name", f.cargo.name.clone());
    let cursor = list.json()["meta"]["pagination"]["next_cursor"]
        .as_str()
        .unwrap()
        .to_owned();

    app.get(format!(
        "/api/v1/client/servers?pagination=cursor&per_page=1&cursor={}",
        url::form_urlencoded::byte_serialize(cursor.as_bytes()).collect::<String>()
    ))
    .token(&f.token)
    .await
    .assert_ok()
    .assert_json_count_at("data", 1)
    .assert_json_path("data.0.attributes.name", "Creative Hub");

    app.post(format!("/api/v1/client/servers/{}/power", f.server.id))
        .token(&f.token)
        .json(json!({ "signal": "restart" }))
        .await
        .assert_ok()
        .assert_json_path("object", "power_action")
        .assert_json_path("attributes.ok", true)
        .assert_json_path("attributes.server.id", f.server.id)
        .assert_json_path("attributes.server.status", "running")
        .assert_json_path(
            "attributes.server.allowed_actions",
            json!({ "start": false, "stop": true, "restart": true, "kill": false, "reinstall": true }),
        );

    http.assert_sent(|request| {
        let body: Value = request.json().unwrap();
        request.method() == Method::POST
            && request.url().starts_with("https://node.example.com:2800/")
            && request.header("authorization") == Some(&format!("Bearer {DAEMON_TOKEN}"))
            && body["signal"] == "restart"
            && body["uuid"] == UUID
            && body["protocol_version"] == 3
            && body["panel_version"] == Skyport::current().version()
    });
    let activity = UserActivity::query()
        .filter(UserActivity::route_name.eq("api.v1.client.servers.power"))
        .first()
        .await?
        .expect("the power action is recorded");
    let context = activity.context.unwrap();
    assert_eq!(context["signal"], "restart");
    assert_eq!(context["server_id"], f.server.id);
    assert_eq!(context["server_name"], "Main Survival");

    Ok(())
}

#[laravel::test]
async fn server_resource_has_limits_power_actions_permissions_and_included_relations(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let node_id = f.node.id;
    let server_id = f.server.id;
    let extra = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).server_id(Some(server_id)).port(25570))
        .create()
        .await?;

    let response = app
        .get(format!(
            "/api/v1/client/servers/{}?include=node,cargo,allocations,bogus",
            f.server.id
        ))
        .token(&f.token)
        .await;
    response
        .assert_ok()
        .assert_json_path("object", "server")
        .assert_json_path("attributes.id", f.server.id)
        .assert_json_path("attributes.name", "Main Survival")
        .assert_json_path("attributes.status", "running")
        .assert_json_path("attributes.is_owner", true)
        .assert_json_path(
            "attributes.limits",
            json!({ "memory_mib": 2048, "cpu_limit": 200, "disk_mib": 10240 }),
        )
        .assert_json_path(
            "attributes.feature_limits",
            json!({ "backup_limit": 3, "allocation_limit": 5, "database_limit": 3 }),
        )
        .assert_json_path("attributes.allowed_power_actions.stop", true)
        .assert_json_path("attributes.allowed_power_actions.start", false)
        .assert_json_path("attributes.docker_image", "ghcr.io/skyport/java:21")
        .assert_json_path("attributes.last_error", Value::Null)
        .assert_json_path("attributes.permissions", json!(["*"]))
        .assert_json_path("attributes.allocation.id", f.allocation.id)
        .assert_json_path("attributes.allocation.port", 25565)
        .assert_json_path("attributes.allocation.bind_ip", "0.0.0.0")
        .assert_json_path("attributes.allocation.server_id", f.server.id)
        .assert_json_path("attributes.allocation.is_assigned", true)
        .assert_json_path("attributes.allocation.is_primary", true)
        .assert_json_path("attributes.node.id", f.node.id)
        .assert_json_path("attributes.node.name", f.node.name.clone())
        .assert_json_path("attributes.node.sftp_port", f.node.sftp_port)
        .assert_json_path("attributes.node.online", true)
        .assert_json_path("attributes.cargo.slug", f.cargo.slug.clone())
        .assert_json_path("attributes.cargo.effective_docker_image", "ghcr.io/skyport/java:21")
        .assert_json_count_at("attributes.allocations", 2)
        .assert_json_path("attributes.allocations.0.is_primary", true)
        .assert_json_path("attributes.allocations.1.id", extra.id)
        .assert_json_path("attributes.allocations.1.is_primary", false);

    // Without includes only the primary allocation is present.
    app.get(format!("/api/v1/client/servers/{}", f.server.id))
        .token(&f.token)
        .await
        .assert_ok()
        .assert_json_path("attributes.allocation.id", f.allocation.id)
        .assert_json_missing_path("attributes.node")
        .assert_json_missing_path("attributes.cargo")
        .assert_json_missing_path("attributes.allocations");

    // A node not seen for over two minutes is offline; a configured node always is.
    let mut node = f.node.clone();
    update!(node {
        last_seen_at: Some((laravel::now() - laravel::time::ToSpan::minutes(3)).timestamp())
    })
    .await?;
    app.get(format!("/api/v1/client/servers/{}?include=node", f.server.id))
        .token(&f.token)
        .await
        .assert_json_path("attributes.node.online", false);
    update!(node {
        status: "configured",
        last_seen_at: Some(laravel::now().timestamp())
    })
    .await?;
    app.get(format!("/api/v1/client/servers/{}?include=node", f.server.id))
        .token(&f.token)
        .await
        .assert_json_path("attributes.node.online", false);

    Ok(())
}

#[laravel::test]
async fn server_list_filters_by_status_node_and_name_and_admins_may_list_every_server(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let other_owner = app::testing::user().await?;
    let other = fixture_for(other_owner.clone(), "other.example.com", "Beta Lobby").await?;
    let shared_owner = app::testing::user().await?;
    let shared = fixture_for(shared_owner, "shared.example.com", "Shared Skyblock").await?;
    share(&shared.server, &f.owner, &["file.read"]).await?;
    let mut offline = f.server.clone();
    update!(offline { status: "offline" }).await?;

    let ids = |response: &laravel::testing::TestResponse| -> Vec<i64> {
        response.json()["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["attributes"]["id"].as_i64().unwrap())
            .collect()
    };

    let all = app.get("/api/v1/client/servers").token(&f.token).await;
    all.assert_ok()
        .assert_json_path("meta.pagination.mode", "offset")
        .assert_json_path("meta.pagination.total", 2)
        .assert_json_path("data.0.object", "server")
        .assert_json_path("data.0.attributes.is_owner", true)
        .assert_json_path("data.0.attributes.permissions", json!(["*"]))
        .assert_json_path("data.1.attributes.is_owner", false)
        .assert_json_path("data.1.attributes.permissions", json!(["file.read"]));
    assert_eq!(ids(&all), [f.server.id, shared.server.id]);

    let by_status = app.get("/api/v1/client/servers?status=offline").token(&f.token).await;
    assert_eq!(ids(&by_status), [f.server.id]);
    let by_node = app
        .get(format!("/api/v1/client/servers?node_id={}", shared.node.id))
        .token(&f.token)
        .await;
    assert_eq!(ids(&by_node), [shared.server.id]);
    let by_name = app.get("/api/v1/client/servers?search=Skyblock").token(&f.token).await;
    assert_eq!(ids(&by_name), [shared.server.id]);
    let blank = app.get("/api/v1/client/servers?search=&status=").token(&f.token).await;
    assert_eq!(ids(&blank), [f.server.id, shared.server.id]);

    // `scope=all` is only for admins.
    let scoped = app.get("/api/v1/client/servers?scope=all").token(&f.token).await;
    assert_eq!(ids(&scoped), [f.server.id, shared.server.id]);
    let admin = app::testing::admin().await?;
    let admin_token = issue(&admin, &["server.read"], None).await?;
    let own = app.get("/api/v1/client/servers").token(&admin_token).await;
    assert!(ids(&own).is_empty());
    let every = app.get("/api/v1/client/servers?scope=all").token(&admin_token).await;
    every
        .assert_json_path("data.0.attributes.is_owner", false)
        .assert_json_path("data.0.attributes.permissions", json!([]));
    assert_eq!(ids(&every), [f.server.id, other.server.id, shared.server.id]);

    Ok(())
}

#[laravel::test]
async fn client_api_intersects_subuser_permissions_with_api_key_permissions_and_enforces_fail_closed_server_scope(
    app: Application,
) -> laravel::Result<()> {
    let owner = app::testing::user().await?;
    let subuser = app::testing::user().await?;
    let first = fixture_for(owner.clone(), "alpha.example.com", "Alpha Server").await?;
    let second = fixture_for(owner.clone(), "beta.example.com", "Beta Server").await?;
    share(&first.server, &subuser, &["backup.read", "database.read"]).await?;

    let subuser_wildcard = issue(&subuser, &["*"], None).await?;
    app.get(format!("/api/v1/client/servers/{}", first.server.id))
        .token(&subuser_wildcard)
        .await
        .assert_ok()
        .assert_json_path("attributes.is_owner", false)
        .assert_json_path("attributes.permissions", json!(["backup.read", "database.read"]));
    app.get(format!("/api/v1/client/servers/{}", second.server.id))
        .token(&subuser_wildcard)
        .await
        .assert_forbidden();

    let empty_scope = issue(&owner, &["server.read", "backup.read"], Some(Vec::new())).await?;
    app.get("/api/v1/client/servers")
        .token(&empty_scope)
        .await
        .assert_ok()
        .assert_json_count_at("data", 0);
    app.get(format!("/api/v1/client/servers/{}", first.server.id))
        .token(&empty_scope)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException")
        .assert_json_path(
            "errors.0.detail",
            "This API key is not authorized to access this server.",
        );

    let single = issue(&owner, &["server.read", "backup.read"], Some(vec![first.server.id])).await?;
    app.get("/api/v1/client/servers")
        .token(&single)
        .await
        .assert_ok()
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", first.server.id)
        // An owner with a narrow key gets the key's granular server permissions.
        .assert_json_path("data.0.attributes.permissions", json!(["backup.read"]));
    app.get(format!("/api/v1/client/servers/{}", second.server.id))
        .token(&single)
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn server_endpoints_need_the_key_permission_and_answer_404_for_missing_servers(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon();
    let files_only = issue(&f.owner, &["file.read"], None).await?;

    app.get("/api/v1/client/servers")
        .token(&files_only)
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "This API key does not have the required permission (server.read).",
        );
    app.get(format!("/api/v1/client/servers/{}/websocket", f.server.id))
        .token(&files_only)
        .await
        .assert_forbidden();
    app.post(format!("/api/v1/client/servers/{}/power", f.server.id))
        .token(&files_only)
        .json(json!({ "signal": "start" }))
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "This API key does not have the required permission (control.start or control.stop or control.restart or control.kill or control.reinstall).",
        );

    for (method, path) in [
        (Method::GET, ""),
        (Method::GET, "/websocket"),
        (Method::POST, "/power"),
        (Method::GET, "/files/list"),
        (Method::POST, "/files/create-file"),
    ] {
        app.request(method, format!("/api/v1/client/servers/999999{path}"))
            .token(&f.token)
            .json(json!({ "signal": "start", "name": "a.txt" }))
            .await
            .assert_not_found()
            .assert_json_path("errors.0.code", "NotFoundHttpException");
    }

    // Someone with no access to the server at all.
    let stranger = app::testing::user().await?;
    let stranger_token = issue(&stranger, &["*"], None).await?;
    app.get(format!("/api/v1/client/servers/{}", f.server.id))
        .token(&stranger_token)
        .await
        .assert_forbidden();

    Ok(())
}

// ---------------------------------------------------------------- websocket

#[laravel::test]
async fn websocket_jwt_contains_intersected_granular_key_permissions_and_never_the_power_alias(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon();

    let partial = issue(&f.owner, &["control.console", "control.start"], None).await?;
    let response = app
        .get(format!("/api/v1/client/servers/{}/websocket", f.server.id))
        .token(&partial)
        .await;
    response.assert_ok().assert_json_path("object", "websocket_credentials");
    let attributes = response.json()["attributes"].clone();
    let claims = token_claims(attributes["token"].as_str().unwrap());
    assert_eq!(permissions_of(&claims), ["control.console", "control.start"]);
    assert_eq!(claims["server_id"], f.server.id);
    assert_eq!(claims["daemon_uuid"], UUID);
    assert_eq!(claims["protocol_version"], 3);
    assert_eq!(claims["panel_version"], Skyport::current().version());
    let now = laravel::now().timestamp().as_second();
    let exp = claims["exp"].as_i64().unwrap();
    assert!((now + 899..=now + 901).contains(&exp), "{exp} vs {now}");
    assert_eq!(
        attributes["socket"],
        format!(
            "wss://node.example.com:2800/api/daemon/servers/{}/ws?uuid={UUID}&panel_version={}&protocol_version=3",
            f.server.id,
            app::services::server_power::rawurlencode(Skyport::current().version()),
        )
    );
    assert!(attributes["expires_at"].as_str().unwrap().ends_with("+00:00"));

    let full = issue(
        &f.owner,
        &[
            "control.console",
            "control.start",
            "control.stop",
            "control.restart",
            "control.kill",
        ],
        None,
    )
    .await?;
    let response = app
        .get(format!("/api/v1/client/servers/{}/websocket", f.server.id))
        .token(&full)
        .await;
    let claims = token_claims(response.json()["attributes"]["token"].as_str().unwrap());
    assert_eq!(
        permissions_of(&claims),
        [
            "control.console",
            "control.start",
            "control.stop",
            "control.restart",
            "control.kill"
        ]
    );

    let reinstall = issue(&f.owner, &["control.console", "control.reinstall"], None).await?;
    let response = app
        .get(format!("/api/v1/client/servers/{}/websocket", f.server.id))
        .token(&reinstall)
        .await;
    let claims = token_claims(response.json()["attributes"]["token"].as_str().unwrap());
    assert_eq!(permissions_of(&claims), ["control.console", "control.reinstall"]);

    // A full key on the owner's server signs `*`.
    let response = app
        .get(format!("/api/v1/client/servers/{}/websocket", f.server.id))
        .token(&f.token)
        .await;
    let claims = token_claims(response.json()["attributes"]["token"].as_str().unwrap());
    assert_eq!(permissions_of(&claims), ["*"]);

    Ok(())
}

#[laravel::test]
async fn websocket_jwt_grants_reinstall_to_a_subuser_only_when_shared(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let subuser = app::testing::user().await?;
    share(
        &f.server,
        &subuser,
        &[
            "control.console",
            "control.start",
            "control.stop",
            "control.restart",
            "control.kill",
        ],
    )
    .await?;
    let key = issue(
        &subuser,
        &[
            "control.console",
            "control.start",
            "control.stop",
            "control.restart",
            "control.kill",
            "control.reinstall",
        ],
        None,
    )
    .await?;

    let response = app
        .get(format!("/api/v1/client/servers/{}/websocket", f.server.id))
        .token(&key)
        .await;
    response.assert_ok();
    let claims = token_claims(response.json()["attributes"]["token"].as_str().unwrap());
    assert_eq!(
        permissions_of(&claims),
        [
            "control.console",
            "control.start",
            "control.stop",
            "control.restart",
            "control.kill"
        ]
    );

    Ok(())
}

#[laravel::test]
async fn websocket_needs_console_access_and_a_reachable_daemon(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let subuser = app::testing::user().await?;
    share(&f.server, &subuser, &["control.start"]).await?;
    let subuser_token = issue(&subuser, &["*"], None).await?;
    let url = format!("/api/v1/client/servers/{}/websocket", f.server.id);

    app.get(&url)
        .token(&subuser_token)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", "You do not have permission to perform this action.");

    let mut server = f.server.clone();
    update!(server { status: "transferring" }).await?;
    app.get(&url)
        .token(&f.token)
        .await
        .assert_status(422)
        .assert_json_path("errors.0.code", "DaemonUnavailable")
        .assert_json_path(
            "errors.0.detail",
            "The console is unavailable while this server is being transferred to another node.",
        );

    update!(server { status: "running" }).await?;
    let mut node = f.node.clone();
    update!(node { daemon_uuid: None }).await?;
    app.get(&url)
        .token(&f.token)
        .await
        .assert_status(422)
        .assert_json_path("errors.0.code", "DaemonUnavailable")
        .assert_json_path("errors.0.detail", "The websocket is not available for this server yet.");

    Ok(())
}

// ---------------------------------------------------------------- power

#[laravel::test]
async fn client_api_forbids_non_owner_subuser_from_triggering_reinstall(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(&server_url(&f, "/power"), json!({ "ok": true }));
    let subuser = app::testing::user().await?;
    share(&f.server, &subuser, &["control.start"]).await?;
    let key = issue(&subuser, &["*"], None).await?;
    let url = format!("/api/v1/client/servers/{}/power", f.server.id);

    app.post(&url)
        .token(&key)
        .json(json!({ "signal": "reinstall" }))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", "This action is unauthorized.");
    // The signal the subuser holds works; one it lacks doesn't.
    app.post(&url)
        .token(&key)
        .json(json!({ "signal": "stop" }))
        .await
        .assert_forbidden();
    http.assert_nothing_sent();
    app.post(&url)
        .token(&key)
        .json(json!({ "signal": "start" }))
        .await
        .assert_ok();
    http.assert_sent(|request| request.json::<Value>().unwrap()["signal"] == "start");

    Ok(())
}

#[laravel::test]
async fn subusers_granted_control_reinstall_may_reinstall(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(&server_url(&f, "/power"), json!({ "ok": true }));
    let subuser = app::testing::user().await?;
    share(&f.server, &subuser, &["control.console", "control.reinstall"]).await?;
    let url = format!("/api/v1/client/servers/{}/power", f.server.id);

    // The key must hold the permission too.
    let narrow = issue(&subuser, &["control.console"], None).await?;
    app.post(&url)
        .token(&narrow)
        .json(json!({ "signal": "reinstall" }))
        .await
        .assert_forbidden();
    http.assert_nothing_sent();

    let key = issue(&subuser, &["*"], None).await?;
    app.post(&url)
        .token(&key)
        .json(json!({ "signal": "reinstall" }))
        .await
        .assert_ok();
    http.assert_sent(|request| request.json::<Value>().unwrap()["signal"] == "reinstall");
    app.post(&url)
        .token(&key)
        .json(json!({ "signal": "start" }))
        .await
        .assert_forbidden();

    // The console token carries it, so the daemon accepts the reinstall too.
    let response = app
        .get(format!("/api/v1/client/servers/{}/websocket", f.server.id))
        .token(&key)
        .await;
    response.assert_ok();
    let claims = token_claims(response.json()["attributes"]["token"].as_str().unwrap());
    assert_eq!(permissions_of(&claims), ["control.console", "control.reinstall"]);

    Ok(())
}

#[laravel::test]
async fn owners_and_admins_may_reinstall_with_a_key_that_holds_control_reinstall(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(&server_url(&f, "/power"), json!({ "ok": true }));
    let url = format!("/api/v1/client/servers/{}/power", f.server.id);

    let start_only = issue(&f.owner, &["control.start"], None).await?;
    app.post(&url)
        .token(&start_only)
        .json(json!({ "signal": "reinstall" }))
        .await
        .assert_forbidden();
    http.assert_nothing_sent();

    let reinstall = issue(&f.owner, &["control.reinstall"], None).await?;
    app.post(&url)
        .token(&reinstall)
        .json(json!({ "signal": "reinstall" }))
        .await
        .assert_ok();

    let admin = app::testing::admin().await?;
    let admin_key = issue(&admin, &["control.reinstall"], None).await?;
    app.post(&url)
        .token(&admin_key)
        .json(json!({ "signal": "reinstall" }))
        .await
        .assert_ok();
    http.assert_sent_count(2);

    // Out of the key's server scope.
    let scoped = issue(&f.owner, &["control.reinstall"], Some(vec![f.server.id + 1])).await?;
    app.post(&url)
        .token(&scoped)
        .json(json!({ "signal": "reinstall" }))
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn client_api_authorizes_power_requests_before_validation(app: Application) -> laravel::Result<()> {
    let owner_a = app::testing::user().await?;
    let owner_b = app::testing::user().await?;
    let a = fixture_for(owner_a, "a.example.com", "A").await?;
    let b = fixture_for(owner_b, "b.example.com", "B").await?;
    let http = fake_daemon();

    app.post(format!("/api/v1/client/servers/{}/power", b.server.id))
        .token(&a.token)
        .json(json!({ "signal": "not-a-signal" }))
        .await
        .assert_forbidden();

    // A subuser with only console access can't probe the input either.
    let subuser = app::testing::user().await?;
    share(&a.server, &subuser, &["control.console"]).await?;
    let subuser_key = issue(&subuser, &["*"], None).await?;
    app.post(format!("/api/v1/client/servers/{}/power", a.server.id))
        .token(&subuser_key)
        .json(json!({ "signal": "not-a-signal" }))
        .await
        .assert_forbidden();

    // On their own server the input is validated.
    let url = format!("/api/v1/client/servers/{}/power", a.server.id);
    for (body, detail) in [
        (json!({ "signal": "not-a-signal" }), "The selected signal is invalid."),
        (json!({}), "The signal field is required."),
        (json!({ "signal": 5 }), "The signal field must be a string."),
    ] {
        app.post(&url)
            .token(&a.token)
            .json(body)
            .await
            .assert_status(422)
            .assert_json_path("errors.0.code", "ValidationException")
            .assert_json_path("errors.0.source.field", "signal")
            .assert_json_path("errors.0.detail", detail);
    }
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn power_reports_daemon_failures_and_unavailable_servers(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let url = format!("/api/v1/client/servers/{}/power", f.server.id);
    let _http = fake_daemon().with(
        &server_url(&f, "/power"),
        client::sequence()
            .push(
                client::response()
                    .status(409)
                    .json(json!({ "message": "The server is already running." })),
            )
            .push(client::response().status(500))
            .push(client::failed_connection()),
    );

    for detail in [
        "The server is already running.",
        "The daemon rejected the power action.",
        "Failed to contact the daemon for this server.",
    ] {
        app.post(&url)
            .token(&f.token)
            .json(json!({ "signal": "stop" }))
            .await
            .assert_status(422)
            .assert_json_path("errors.0.code", "DaemonPowerError")
            .assert_json_path("errors.0.detail", detail);
    }

    let mut server = f.server.clone();
    update!(server { status: "transferring" }).await?;
    app.post(&url)
        .token(&f.token)
        .json(json!({ "signal": "stop" }))
        .await
        .assert_status(422)
        .assert_json_path(
            "errors.0.detail",
            "This server is being transferred to another node. Power actions are unavailable until the transfer completes.",
        );

    update!(server { status: "running" }).await?;
    let mut node = f.node.clone();
    update!(node { daemon_uuid: None }).await?;
    app.post(&url)
        .token(&f.token)
        .json(json!({ "signal": "stop" }))
        .await
        .assert_status(422)
        .assert_json_path(
            "errors.0.detail",
            "Power controls are not available for this server yet.",
        );

    Ok(())
}

// ---------------------------------------------------------------- files

#[laravel::test]
async fn client_file_endpoints_proxy_full_filesystem_lifecycle_via_daemon(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(
        &daemon_url(&f.node, "/*"),
        json!({
            "path": "",
            "entries": [{ "name": "server.properties", "type": "file", "size": 12 }],
            "content": "motd=Skyport",
        }),
    );
    let base = format!("/api/v1/client/servers/{}/files", f.server.id);
    let t = &f.token;

    app.get(format!("{base}/list?path=/plugins/"))
        .token(t)
        .await
        .assert_ok()
        .assert_json_path("object", "directory_listing")
        .assert_json_path("attributes.entries.0.name", "server.properties");
    app.get(format!("{base}/contents?path=server.properties"))
        .token(t)
        .await
        .assert_ok()
        .assert_json_path("object", "file_contents")
        .assert_json_path("attributes.content", "motd=Skyport");
    let calls: [(Method, &str, Value, u16, &str); 10] = [
        (
            Method::PUT,
            "contents",
            json!({ "path": "server.properties", "contents": "motd=Updated" }),
            200,
            "file_write",
        ),
        (
            Method::POST,
            "create-file",
            json!({ "path": "", "name": "notes.txt" }),
            201,
            "file_entry",
        ),
        (
            Method::POST,
            "create-folder",
            json!({ "path": "", "name": "plugins" }),
            201,
            "file_entry",
        ),
        (
            Method::PATCH,
            "rename",
            json!({ "path": "notes.txt", "name": "readme.txt" }),
            200,
            "file_rename",
        ),
        (
            Method::POST,
            "move",
            json!({ "paths": ["readme.txt"], "destination": "plugins" }),
            200,
            "file_move",
        ),
        (
            Method::POST,
            "copy",
            json!({ "paths": ["plugins/readme.txt"], "destination": "backups" }),
            200,
            "file_copy",
        ),
        (
            Method::PATCH,
            "permissions",
            json!({ "paths": ["plugins/readme.txt"], "permissions": "0644" }),
            200,
            "file_permissions",
        ),
        (
            Method::POST,
            "archive",
            json!({ "paths": ["plugins"], "path": "", "name": "plugins.tar.gz" }),
            200,
            "file_archive",
        ),
        (
            Method::POST,
            "extract",
            json!({ "path": "plugins.tar.gz", "destination": "extracted" }),
            200,
            "file_extract",
        ),
        (
            Method::DELETE,
            "delete",
            json!({ "paths": ["plugins.tar.gz"] }),
            200,
            "file_delete",
        ),
    ];
    for (method, path, body, status, object) in calls {
        app.request(method, format!("{base}/{path}"))
            .token(t)
            .json(body)
            .await
            .assert_status(status)
            .assert_json_path("object", object);
    }
    app.post(format!("{base}/upload"))
        .token(t)
        .header("accept", "application/json")
        .attach("file", Attachment::from_data(vec![7_u8; 64], "plugin.jar"))
        .form([("path", "plugins")])
        .await
        .assert_status(201)
        .assert_json_path("object", "file_upload");

    let daemon = |path: &str| format!("https://node.example.com:2800/api/daemon/servers/{}{path}", f.server.id);
    let body_is = |request: &client::Request, method: Method, path: &str, expected: Value| {
        let Ok(body) = request.json::<Value>() else {
            return false;
        };
        request.method() == method
            && request.url() == daemon(path)
            && expected
                .as_object()
                .unwrap()
                .iter()
                .all(|(key, value)| body[key] == *value)
            && body["uuid"] == UUID
            && body["protocol_version"] == 3
    };
    http.assert_sent(|request| {
        request.method() == Method::GET
            && request.url().starts_with(&daemon("/files?"))
            && request.url().contains("path=plugins&")
            && request.url().contains(&format!("uuid={UUID}"))
    });
    http.assert_sent(|request| {
        request.method() == Method::GET
            && request.url().starts_with(&daemon("/files/contents?"))
            && request.url().contains("path=server.properties")
    });
    http.assert_sent(|r| {
        body_is(
            r,
            Method::PUT,
            "/files/contents",
            json!({ "path": "server.properties", "contents": "motd=Updated" }),
        )
    });
    http.assert_sent(|r| body_is(r, Method::POST, "/files", json!({ "path": "", "name": "notes.txt" })));
    http.assert_sent(|r| {
        body_is(
            r,
            Method::POST,
            "/files/directories",
            json!({ "path": "", "name": "plugins" }),
        )
    });
    http.assert_sent(|r| {
        body_is(
            r,
            Method::PATCH,
            "/files/rename",
            json!({ "path": "notes.txt", "name": "readme.txt" }),
        )
    });
    http.assert_sent(|r| {
        body_is(
            r,
            Method::POST,
            "/files/move",
            json!({ "paths": ["readme.txt"], "destination": "plugins" }),
        )
    });
    http.assert_sent(|r| {
        body_is(
            r,
            Method::POST,
            "/files/copy",
            json!({ "paths": ["plugins/readme.txt"], "destination": "backups" }),
        )
    });
    http.assert_sent(|r| {
        body_is(
            r,
            Method::PATCH,
            "/files/permissions",
            json!({ "paths": ["plugins/readme.txt"], "permissions": "0644" }),
        )
    });
    http.assert_sent(|r| {
        body_is(
            r,
            Method::POST,
            "/files/archive",
            json!({ "paths": ["plugins"], "path": "", "name": "plugins.tar.gz" }),
        )
    });
    http.assert_sent(|r| {
        body_is(
            r,
            Method::POST,
            "/files/extract",
            json!({ "path": "plugins.tar.gz", "destination": "extracted" }),
        )
    });
    http.assert_sent(|r| body_is(r, Method::DELETE, "/files", json!({ "paths": ["plugins.tar.gz"] })));
    http.assert_sent(|request| {
        request.method() == Method::POST
            && request.url().starts_with(&daemon("/files/upload?"))
            && request.url().contains("name=plugin.jar")
            && request.url().contains("path=plugins")
            && request.url().contains("overwrite=true")
            && request.body() == [7_u8; 64]
    });
    http.assert_sent_count(13);

    Ok(())
}

#[laravel::test]
async fn optional_paths_default_to_the_root(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(&daemon_url(&f.node, "/*"), json!({ "ok": true }));
    let base = format!("/api/v1/client/servers/{}/files", f.server.id);

    app.get(format!("{base}/list")).token(&f.token).await.assert_ok();
    app.post(format!("{base}/create-file"))
        .token(&f.token)
        .json(json!({ "name": "a.txt" }))
        .await
        .assert_created();
    app.post(format!("{base}/create-folder"))
        .token(&f.token)
        .json(json!({ "name": "dir", "path": null }))
        .await
        .assert_created();
    app.post(format!("{base}/archive"))
        .token(&f.token)
        .json(json!({ "name": "a.zip", "paths": ["a.txt"] }))
        .await
        .assert_ok();
    app.post(format!("{base}/extract"))
        .token(&f.token)
        .json(json!({ "path": "a.zip" }))
        .await
        .assert_ok();
    app.post(format!("{base}/upload"))
        .token(&f.token)
        .header("accept", "application/json")
        .attach("file", Attachment::from_data(vec![1_u8; 4], "x.bin"))
        .await
        .assert_created();

    http.assert_sent(|request| request.url().contains("/files?") && request.url().contains("path=&"));
    for path in ["/files", "/files/directories", "/files/archive"] {
        http.assert_sent(|request| {
            request.url().ends_with(path) && request.json::<Value>().is_ok_and(|body| body["path"] == "")
        });
    }
    http.assert_sent(|request| {
        request.url().ends_with("/files/extract") && request.json::<Value>().is_ok_and(|body| body["destination"] == "")
    });
    http.assert_sent(|request| request.url().contains("/files/upload?") && request.url().contains("path=&"));

    Ok(())
}

#[laravel::test]
async fn client_api_upload_only_requests_overwrite_when_the_key_grants_file_update(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(&server_url(&f, "/files/upload*"), json!({ "ok": true }));
    let base = format!("/api/v1/client/servers/{}/files", f.server.id);

    let create_only = issue(&f.owner, &["file.create"], None).await?;
    app.post(format!("{base}/upload"))
        .token(&create_only)
        .header("accept", "application/json")
        .attach("file", Attachment::from_data(vec![1_u8; 4], "a.jar"))
        .form([("path", "plugins")])
        .await
        .assert_created()
        .assert_json_path("attributes.ok", true);
    http.assert_sent(|request| request.url().contains("name=a.jar") && !request.url().contains("overwrite"));

    let create_and_update = issue(&f.owner, &["file.create", "file.update"], None).await?;
    app.post(format!("{base}/upload"))
        .token(&create_and_update)
        .header("accept", "application/json")
        .attach("file", Attachment::from_data(vec![1_u8; 4], "b.jar"))
        .form([("path", "plugins")])
        .await
        .assert_created();
    http.assert_sent(|request| request.url().contains("name=b.jar") && request.url().contains("&overwrite=true"));

    // A subuser who may create but not update files never overwrites, even with a full key.
    let subuser = app::testing::user().await?;
    share(&f.server, &subuser, &["file.create"]).await?;
    let subuser_key = issue(&subuser, &["*"], None).await?;
    app.post(format!("{base}/upload"))
        .token(&subuser_key)
        .header("accept", "application/json")
        .attach("file", Attachment::from_data(vec![1_u8; 4], "c.jar"))
        .await
        .assert_created();
    http.assert_sent(|request| request.url().contains("name=c.jar") && !request.url().contains("overwrite"));

    Ok(())
}

#[laravel::test]
async fn file_endpoints_validate_their_input(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon();
    let base = format!("/api/v1/client/servers/{}/files", f.server.id);
    let long = "a".repeat(4097);
    let long_name = "a".repeat(256);

    let cases: Vec<(Method, &str, Value, &str, &str)> = vec![
        (
            Method::PUT,
            "contents",
            json!({ "contents": "x" }),
            "path",
            "Please choose a file to save.",
        ),
        (
            Method::PUT,
            "contents",
            json!({ "path": "a", "contents": "" }),
            "contents",
            "The file contents cannot be empty.",
        ),
        (
            Method::PUT,
            "contents",
            json!({ "path": long, "contents": "x" }),
            "path",
            "The path field must not be greater than 4096 characters.",
        ),
        (
            Method::POST,
            "create-file",
            json!({}),
            "name",
            "Please enter a file name.",
        ),
        (
            Method::POST,
            "create-file",
            json!({ "name": "a/b" }),
            "name",
            "The file name cannot contain path separators.",
        ),
        (
            Method::POST,
            "create-file",
            json!({ "name": long_name }),
            "name",
            "The name field must not be greater than 255 characters.",
        ),
        (
            Method::POST,
            "create-folder",
            json!({ "name": "a\\b" }),
            "name",
            "The directory name cannot contain path separators.",
        ),
        (
            Method::POST,
            "create-folder",
            json!({}),
            "name",
            "Please enter a directory name.",
        ),
        (
            Method::DELETE,
            "delete",
            json!({}),
            "paths",
            "Please select at least one file or directory.",
        ),
        (
            Method::DELETE,
            "delete",
            json!({ "paths": [] }),
            "paths",
            "Please select at least one file or directory.",
        ),
        (
            Method::PATCH,
            "rename",
            json!({ "name": "b" }),
            "path",
            "Please choose a file or directory to rename.",
        ),
        (
            Method::PATCH,
            "rename",
            json!({ "path": "a", "name": "x/y" }),
            "name",
            "The file or directory name cannot contain path separators.",
        ),
        (
            Method::PATCH,
            "rename",
            json!({ "path": "a" }),
            "name",
            "Please enter a new name.",
        ),
        (
            Method::POST,
            "move",
            json!({ "destination": "d" }),
            "paths",
            "Please choose at least one file or directory to move.",
        ),
        (
            Method::POST,
            "move",
            json!({ "paths": ["a"] }),
            "destination",
            "Please choose a destination directory.",
        ),
        (
            Method::POST,
            "copy",
            json!({ "paths": [], "destination": "d" }),
            "paths",
            "Please choose at least one file or directory to copy.",
        ),
        (
            Method::POST,
            "copy",
            json!({ "paths": ["a"] }),
            "destination",
            "Please choose a destination directory.",
        ),
        (
            Method::PATCH,
            "permissions",
            json!({ "paths": ["a"], "permissions": "999" }),
            "permissions",
            "Please enter a valid permission mode such as 644 or 755.",
        ),
        (
            Method::PATCH,
            "permissions",
            json!({ "paths": ["a"] }),
            "permissions",
            "Please enter a permission mode.",
        ),
        (
            Method::PATCH,
            "permissions",
            json!({ "permissions": "644" }),
            "paths",
            "Please choose at least one file or directory.",
        ),
        (
            Method::POST,
            "archive",
            json!({ "name": "a.zip" }),
            "paths",
            "Please choose at least one file or directory to archive.",
        ),
        (
            Method::POST,
            "archive",
            json!({ "paths": ["a"] }),
            "name",
            "Please enter an archive name.",
        ),
        (
            Method::POST,
            "archive",
            json!({ "paths": ["a"], "name": "x/a.zip" }),
            "name",
            "The archive name cannot contain path separators.",
        ),
        (
            Method::POST,
            "extract",
            json!({}),
            "path",
            "Please choose an archive to extract.",
        ),
        (
            Method::POST,
            "extract",
            json!({ "path": "a.zip", "destination": long }),
            "destination",
            "The destination field must not be greater than 4096 characters.",
        ),
    ];
    for (method, path, body, field, detail) in cases {
        let response = app
            .request(method, format!("{base}/{path}"))
            .token(&f.token)
            .json(body)
            .await;
        response.assert_status(422);
        let errors = response.json()["errors"].clone();
        assert!(
            errors
                .as_array()
                .unwrap()
                .iter()
                .any(|error| error["source"]["field"] == field
                    && error["detail"] == detail
                    && error["code"] == "ValidationException"),
            "{path}: {errors}"
        );
    }

    app.get(format!("{base}/contents"))
        .token(&f.token)
        .await
        .assert_status(422)
        .assert_json_path("errors.0.source.field", "path")
        .assert_json_path("errors.0.detail", "Please choose a file to open.");
    app.get(format!("{base}/contents?path={long}"))
        .token(&f.token)
        .await
        .assert_status(422)
        .assert_json_path(
            "errors.0.detail",
            "The path field must not be greater than 4096 characters.",
        );
    app.post(format!("{base}/upload"))
        .token(&f.token)
        .header("accept", "application/json")
        .form([("path", "plugins")])
        .await
        .assert_status(422)
        .assert_json_path("errors.0.source.field", "file")
        .assert_json_path("errors.0.detail", "Please choose a file to upload.");
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn file_endpoints_deny_keys_and_users_without_the_permission_before_validating(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon();
    let base = format!("/api/v1/client/servers/{}/files", f.server.id);

    // The key lacks the route's permission.
    let read_only = issue(&f.owner, &["file.read"], None).await?;
    app.delete(format!("{base}/delete"))
        .token(&read_only)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "This API key does not have the required permission (file.delete).",
        );

    // The key doesn't reach the server.
    let scoped = issue(&f.owner, &["*"], Some(vec![f.server.id + 1])).await?;
    app.get(format!("{base}/list"))
        .token(&scoped)
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "This API key is not authorized to access this server.",
        );
    app.post(format!("{base}/create-file"))
        .token(&scoped)
        .json(json!({}))
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", "This action is unauthorized.");

    // A subuser without the permission, whatever the key holds.
    let subuser = app::testing::user().await?;
    share(&f.server, &subuser, &["file.read"]).await?;
    let subuser_key = issue(&subuser, &["*"], None).await?;
    for (method, path) in [
        (Method::PUT, "contents"),
        (Method::POST, "create-file"),
        (Method::POST, "create-folder"),
        (Method::DELETE, "delete"),
        (Method::PATCH, "rename"),
        (Method::POST, "move"),
        (Method::POST, "copy"),
        (Method::PATCH, "permissions"),
        (Method::POST, "archive"),
        (Method::POST, "extract"),
        (Method::POST, "upload"),
    ] {
        app.request(method, format!("{base}/{path}"))
            .token(&subuser_key)
            .json(json!({ "name": "a/b", "paths": [] }))
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.code", "AuthorizationException")
            .assert_json_path("errors.0.detail", "This action is unauthorized.");
    }

    // A user with no access to the server.
    let stranger = app::testing::user().await?;
    let stranger_key = issue(&stranger, &["*"], None).await?;
    app.get(format!("{base}/list"))
        .token(&stranger_key)
        .await
        .assert_forbidden();
    app.get(format!("{base}/contents?path=a"))
        .token(&stranger_key)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", "This action is unauthorized.");
    // A subuser lacking `file.read` can't list.
    let other = app::testing::user().await?;
    share(&f.server, &other, &["file.create"]).await?;
    let other_key = issue(&other, &["*"], None).await?;
    app.get(format!("{base}/list"))
        .token(&other_key)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", "You do not have permission to perform this action.");
    http.assert_nothing_sent();

    // The subuser may read.
    let http = fake_daemon().with(&server_url(&f, "/files*"), json!({ "entries": [] }));
    app.get(format!("{base}/list"))
        .token(&subuser_key)
        .await
        .assert_ok()
        .assert_json_path("attributes.entries", json!([]));
    http.assert_sent_count(1);

    Ok(())
}

#[laravel::test]
async fn file_daemon_failures_become_unprocessable_responses(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let base = format!("/api/v1/client/servers/{}/files", f.server.id);
    let _http = fake_daemon()
        .with(
            &server_url(&f, "/files/rename"),
            client::response()
                .status(404)
                .json(json!({ "message": "The file does not exist." })),
        )
        .with(&server_url(&f, "/files/move"), client::response().status(500))
        .with(&server_url(&f, "/files/copy"), client::failed_connection())
        .with(&server_url(&f, "/files/contents*"), json!([1, 2]))
        .with(
            &server_url(&f, "/files/upload*"),
            client::sequence()
                .push(
                    client::response()
                        .status(507)
                        .json(json!({ "message": "Disk quota exceeded." })),
                )
                .push(client::response().status(500))
                .push(client::response().status(204)),
        );

    let failures: [(Method, &str, Value, &str); 4] = [
        (
            Method::PATCH,
            "rename",
            json!({ "path": "a", "name": "b" }),
            "The file does not exist.",
        ),
        (
            Method::POST,
            "move",
            json!({ "paths": ["a"], "destination": "d" }),
            "The daemon could not complete the filesystem request.",
        ),
        (
            Method::POST,
            "copy",
            json!({ "paths": ["a"], "destination": "d" }),
            "The daemon could not complete the filesystem request.",
        ),
        (
            Method::PUT,
            "contents",
            json!({ "path": "a", "contents": "b" }),
            "The daemon returned an invalid filesystem response.",
        ),
    ];
    for (method, path, body, detail) in failures {
        app.request(method, format!("{base}/{path}"))
            .token(&f.token)
            .json(body)
            .await
            .assert_status(422)
            .assert_json_path("errors.0.code", "DaemonFilesystemError")
            .assert_json_path("errors.0.detail", detail);
    }

    let upload = || {
        app.post(format!("{base}/upload"))
            .token(&f.token)
            .header("accept", "application/json")
            .attach("file", Attachment::from_data(vec![1_u8; 4], "a.jar"))
    };
    upload()
        .await
        .assert_status(422)
        .assert_json_path("errors.0.detail", "Disk quota exceeded.");
    upload()
        .await
        .assert_status(422)
        .assert_json_path("errors.0.detail", "The file could not be uploaded to the server.");
    upload().await.assert_created().assert_json_path(
        "attributes",
        json!({ "message": "File uploaded successfully.", "ok": true }),
    );

    let mut node = f.node.clone();
    update!(node { daemon_uuid: None }).await?;
    app.get(format!("{base}/list"))
        .token(&f.token)
        .await
        .assert_status(422)
        .assert_json_path(
            "errors.0.detail",
            "The filesystem is not available for this server yet.",
        );

    Ok(())
}

#[laravel::test]
async fn suspended_servers_are_closed_to_their_owner_and_subusers(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let sub = app::testing::user().await?;
    share(&f.server, &sub, &["control.console"]).await?;
    let sub_token = issue(&sub, &["*"], None).await?;
    let mut server = f.server.clone();
    update!(server {
        suspended_at: Some(laravel::now().timestamp())
    })
    .await?;

    for token in [&f.token, &sub_token] {
        app.get(format!("/api/v1/client/servers/{}", f.server.id))
            .token(token)
            .await
            .assert_forbidden();
    }
    app.get(format!("/server/{}/console", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_forbidden();

    // The dashboard still lists it, marked as suspended and without the console.
    app.get("/home")
        .acting_as(&f.owner)
        .await
        .assert_inertia()
        .equals("servers.data.0.is_suspended", true)
        .equals("servers.data.0.can_console", false);

    // Admins keep full access.
    let admin = app::testing::admin().await?;
    app.get(format!("/server/{}/console", f.server.id))
        .acting_as(&admin)
        .await
        .assert_ok();

    Ok(())
}
