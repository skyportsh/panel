//! The Client API's server networking: allocations, firewall rules and interconnects, with their
//! daemon pushes, validation errors and denials. Includes the port of `client api blocks
//! cross-server interconnect attach and detach when api key is scoped`
//! (`ClientApiPermissionsTest.php`).

mod api_support;
mod client_support;

use api_support::*;
use app::models::{Allocation, FirewallRule, Interconnect, Server, User};
use app::services::app_settings;
use app::testing::fake_daemon;
use client_support::*;
use laravel::http::Method;
use laravel::http::client;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

async fn rule(f: &Fixture, port: i64) -> laravel::Result<FirewallRule> {
    let server_id = f.server.id;
    FirewallRule::factory()
        .state(move |rule, _| {
            rule.server_id(server_id)
                .direction("inbound")
                .action("allow")
                .protocol("tcp")
                .source("10.0.0.0/8")
                .port_start(Some(port))
                .port_end(Some(port))
        })
        .create()
        .await
}

async fn interconnect(f: &Fixture, name: &str, members: &[i64]) -> laravel::Result<Interconnect> {
    let (user_id, node_id, name) = (f.owner.id, f.node.id, name.to_owned());
    let interconnect = Interconnect::factory()
        .state(move |interconnect, _| interconnect.user_id(user_id).node_id(node_id).name(name.clone()))
        .create()
        .await?;
    for member in members {
        interconnect.servers().attach(*member).await?;
    }
    Ok(interconnect)
}

async fn member_ids(interconnect: &Interconnect) -> laravel::Result<Vec<i64>> {
    Ok(interconnect
        .servers()
        .query()
        .order_by(Server::id)
        .get()
        .await?
        .into_iter()
        .map(|server| server.id)
        .collect())
}

// ---------------------------------------------------------------- allocations

#[laravel::test]
async fn allocations_are_listed_primary_first_with_the_settings(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let node_id = f.node.id;
    let server_id = f.server.id;
    let extra = Allocation::factory()
        .state(move |allocation, _| {
            allocation
                .node_id(node_id)
                .server_id(Some(server_id))
                .bind_ip("0.0.0.0")
                .port(25500)
        })
        .create()
        .await?;
    free_allocation(&f, 25501).await?;

    app.get(api(&f, "/networking/allocations"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 2)
        .assert_json_path("data.0.object", "allocation")
        .assert_json_path("data.0.attributes.id", f.allocation.id)
        .assert_json_path("data.0.attributes.is_primary", true)
        .assert_json_path("data.0.attributes.port", 25565)
        .assert_json_path("data.0.attributes.ip_alias", "play.example.test")
        .assert_json_path("data.0.attributes.is_assigned", true)
        .assert_json_path("data.1.attributes.id", extra.id)
        .assert_json_path("data.1.attributes.is_primary", false)
        .assert_json_path("meta.allocations_enabled", false)
        .assert_json_path("meta.allocation_limit", 5)
        .assert_json_path("meta.pagination.mode", "collection");

    // Without a server limit the global one applies.
    app_settings::set_allocations_enabled(true).await?;
    app_settings::set_allocations_limit(7).await?;
    let mut server = f.server.clone();
    update!(server {
        allocation_limit: None::<i64>
    })
    .await?;
    app.get(api(&f, "/networking/allocations"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("meta.allocations_enabled", true)
        .assert_json_path("meta.allocation_limit", 7);

    Ok(())
}

#[laravel::test]
async fn claiming_an_allocation_needs_them_enabled_and_a_free_one(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(SYNC_URL, ok());
    let (f, token) = api_fixture().await?;

    app.post(api(&f, "/networking/allocations"))
        .token(&token)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", "Extra allocations are not enabled.");

    app_settings::set_allocations_enabled(true).await?;
    app.post(api(&f, "/networking/allocations"))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "allocation")
        .assert_json_path(
            "errors.0.detail",
            "No available allocations on this node. Ask an administrator to add more.",
        );
    http.assert_nothing_sent();

    let free = free_allocation(&f, 25566).await?;
    app.post(api(&f, "/networking/allocations"))
        .token(&token)
        .await
        .assert_created()
        .assert_json_path("object", "allocation")
        .assert_json_path("attributes.id", free.id)
        .assert_json_path("attributes.server_id", f.server.id)
        .assert_json_path("attributes.is_primary", false);
    assert_eq!(Allocation::find_or_fail(free.id).await?.server_id, Some(f.server.id));
    http.assert_sent(|request| is_sync_of(request, &f.server));

    // The server's limit.
    let mut server = f.server.clone();
    update!(server {
        allocation_limit: Some(1)
    })
    .await?;
    free_allocation(&f, 25567).await?;
    app.post(api(&f, "/networking/allocations"))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path(
            "errors.0.detail",
            "You have reached the maximum number of extra allocations.",
        );

    Ok(())
}

#[laravel::test]
async fn the_primary_allocation_is_changed_and_pushed(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(SYNC_URL, ok());
    let (f, token) = api_fixture().await?;
    let node_id = f.node.id;
    let server_id = f.server.id;
    let extra = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).server_id(Some(server_id)).port(25600))
        .create()
        .await?;

    app.patch(api(&f, "/networking/allocations/primary"))
        .token(&token)
        .json(json!({ "allocation_id": extra.id }))
        .await
        .assert_ok()
        .assert_json_path("object", "allocation")
        .assert_json_path("attributes.id", extra.id)
        .assert_json_path("attributes.is_primary", true)
        .assert_json_path("meta.daemon_synced", true)
        .assert_json_path("meta.unchanged", false);
    assert_eq!(Server::find_or_fail(f.server.id).await?.allocation_id, Some(extra.id));
    http.assert_sent(|request| is_sync_of(request, &f.server));

    app.patch(api(&f, "/networking/allocations/primary"))
        .token(&token)
        .json(json!({ "allocation_id": extra.id }))
        .await
        .assert_ok()
        .assert_json_path("meta.daemon_synced", true)
        .assert_json_path("meta.unchanged", true);

    // skyportd refusing the push is reported.
    let _http = fake_daemon().with(SYNC_URL, client::response().status(500));
    app.patch(api(&f, "/networking/allocations/primary"))
        .token(&token)
        .json(json!({ "allocation_id": f.allocation.id }))
        .await
        .assert_ok()
        .assert_json_path("attributes.id", f.allocation.id)
        .assert_json_path("meta.daemon_synced", false)
        .assert_json_path("meta.unchanged", false);

    Ok(())
}

#[laravel::test]
async fn the_primary_allocation_must_exist_and_be_the_servers(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let (f, token) = api_fixture().await?;
    let free = free_allocation(&f, 25566).await?;

    for (body, detail) in [
        (json!({}), "Please select an allocation."),
        (
            json!({ "allocation_id": 999999 }),
            "The selected allocation is invalid.",
        ),
    ] {
        app.patch(api(&f, "/networking/allocations/primary"))
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.source.field", "allocation_id")
            .assert_json_path("errors.0.detail", detail);
    }
    app.patch(api(&f, "/networking/allocations/primary"))
        .token(&token)
        .json(json!({ "allocation_id": free.id }))
        .await
        .assert_not_found()
        .assert_json_path("errors.0.detail", "The requested allocation could not be found.");
    http.assert_nothing_sent();
    assert_eq!(
        Server::find_or_fail(f.server.id).await?.allocation_id,
        Some(f.allocation.id)
    );

    Ok(())
}

#[laravel::test]
async fn extra_allocations_are_released_but_never_the_primary(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(SYNC_URL, ok());
    let (f, token) = api_fixture().await?;
    let node_id = f.node.id;
    let server_id = f.server.id;
    let extra = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(node_id).server_id(Some(server_id)).port(25600))
        .create()
        .await?;

    app.delete(api(&f, &format!("/networking/allocations/{}", f.allocation.id)))
        .token(&token)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.detail", "The primary allocation cannot be deleted.");

    app.delete(api(&f, &format!("/networking/allocations/{}", extra.id)))
        .token(&token)
        .await
        .assert_no_content();
    assert_eq!(Allocation::find_or_fail(extra.id).await?.server_id, None);
    http.assert_sent(|request| is_sync_of(request, &f.server));

    // A free allocation isn't the server's.
    app.delete(api(&f, &format!("/networking/allocations/{}", extra.id)))
        .token(&token)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn allocation_endpoints_deny_keys_scopes_and_subusers_without_the_permission(
    app: Application,
) -> laravel::Result<()> {
    let http = fake_daemon();
    let (f, _) = api_fixture().await?;
    app_settings::set_allocations_enabled(true).await?;
    let free = free_allocation(&f, 25566).await?;
    let endpoints = [
        (
            Method::GET,
            "/networking/allocations".to_owned(),
            "allocation.read",
            false,
        ),
        (
            Method::POST,
            "/networking/allocations".to_owned(),
            "allocation.create",
            false,
        ),
        (
            Method::PATCH,
            "/networking/allocations/primary".to_owned(),
            "allocation.update",
            true,
        ),
        (
            Method::DELETE,
            format!("/networking/allocations/{}", f.allocation.id),
            "allocation.delete",
            false,
        ),
    ];

    let files_only = issue(&f.owner, &["file.read"], None).await?;
    let other = sibling(&f, "Other", 25570).await?;
    let scoped = issue(&f.owner, &["allocation.*"], Some(vec![other.id])).await?;
    let teammate = User::factory().create().await?;
    share(&f.server, &teammate, &["file.read"]).await?;
    let teammate_token = issue(&teammate, &["*"], None).await?;
    for (method, path, permission, form) in &endpoints {
        let body = json!({ "allocation_id": "not-a-number" });
        app.request(method.clone(), api(&f, path))
            .token(&files_only)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", key_lacks(permission));
        app.request(method.clone(), api(&f, path))
            .token(&scoped)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", if *form { UNAUTHORIZED } else { NOT_SCOPED });
        app.request(method.clone(), api(&f, path))
            .token(&teammate_token)
            .json(body)
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", if *form { UNAUTHORIZED } else { USER_DENIED });
    }
    http.assert_nothing_sent();
    assert_eq!(Allocation::find_or_fail(free.id).await?.server_id, None);

    Ok(())
}

// ---------------------------------------------------------------- firewall

#[laravel::test]
async fn firewall_rules_are_listed_newest_first(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let older = rule(&f, 25565).await?;
    let newer = rule(&f, 25566).await?;

    app.get(api(&f, "/networking/firewall?per_page=1"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.object", "firewall_rule")
        .assert_json_path("data.0.attributes.id", newer.id)
        .assert_json_path("data.0.attributes.server_id", f.server.id)
        .assert_json_path("data.0.attributes.direction", "inbound")
        .assert_json_path("data.0.attributes.action", "allow")
        .assert_json_path("data.0.attributes.protocol", "tcp")
        .assert_json_path("data.0.attributes.source", "10.0.0.0/8")
        .assert_json_path("data.0.attributes.port_start", 25566)
        .assert_json_path("data.0.attributes.port_end", 25566)
        .assert_json_path("data.0.attributes.notes", Value::Null)
        .assert_json_path("meta.pagination.total", 2)
        .assert_json_path("meta.pagination.total_pages", 2);
    app.get(api(&f, "/networking/firewall?per_page=1&page=2"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("data.0.attributes.id", older.id);

    Ok(())
}

#[laravel::test]
async fn a_firewall_rule_is_stored_and_pushed_to_the_daemon(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(SYNC_URL, ok());
    let (f, token) = api_fixture().await?;

    let response = app
        .post(api(&f, "/networking/firewall"))
        .token(&token)
        .json(json!({
            "direction": "outbound",
            "action": "deny",
            "protocol": "udp",
            "source": "2001:db8::/32",
            "port_start": 1000,
            "port_end": 2000,
            "notes": "block range",
        }))
        .await;
    response
        .assert_created()
        .assert_json_path("object", "firewall_rule")
        .assert_json_path("attributes.direction", "outbound")
        .assert_json_path("attributes.action", "deny")
        .assert_json_path("attributes.protocol", "udp")
        .assert_json_path("attributes.source", "2001:db8::/32")
        .assert_json_path("attributes.port_start", 1000)
        .assert_json_path("attributes.port_end", 2000)
        .assert_json_path("attributes.notes", "block range")
        .assert_json_path("meta.daemon_synced", true);
    let id = response.json()["attributes"]["id"].as_i64().unwrap();
    assert_eq!(FirewallRule::find_or_fail(id).await?.server_id, f.server.id);
    http.assert_sent(|request| is_sync_of(request, &f.server));

    // ICMP needs no port; a daemon that can't be reached is reported.
    let _http = fake_daemon().with(SYNC_URL, client::failed_connection());
    app.post(api(&f, "/networking/firewall"))
        .token(&token)
        .json(json!({ "direction": "inbound", "action": "allow", "protocol": "icmp", "source": "192.0.2.1" }))
        .await
        .assert_created()
        .assert_json_path("attributes.port_start", Value::Null)
        .assert_json_path("meta.daemon_synced", false);

    Ok(())
}

#[laravel::test]
async fn firewall_rules_are_validated_and_capped_at_fifty(app: Application) -> laravel::Result<()> {
    let http = fake_daemon();
    let (f, token) = api_fixture().await?;
    let valid =
        json!({ "direction": "inbound", "action": "allow", "protocol": "tcp", "source": "10.0.0.1", "port_start": 80 });

    let with = |changes: Value| {
        let mut body = valid.clone();
        for (key, value) in changes.as_object().unwrap() {
            body[key] = value.clone();
        }
        body
    };
    for (body, field, detail) in [
        (
            with(json!({ "direction": null })),
            "direction",
            "Please select a direction.",
        ),
        (with(json!({ "action": null })), "action", "Please select an action."),
        (
            with(json!({ "protocol": null })),
            "protocol",
            "Please select a protocol.",
        ),
        (
            with(json!({ "source": null })),
            "source",
            "Please enter a source address.",
        ),
        (
            with(json!({ "source": "not-an-ip" })),
            "source",
            "The source must be a valid IPv4/IPv6 address or CIDR range.",
        ),
        (
            with(json!({ "port_start": null })),
            "port_start",
            "A port or port range is required for TCP and UDP rules.",
        ),
        (
            with(json!({ "port_end": 79 })),
            "port_end",
            "The end port must be greater than or equal to the start port.",
        ),
    ] {
        app.post(api(&f, "/networking/firewall"))
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.source.field", field)
            .assert_json_path("errors.0.detail", detail);
    }
    app.post(api(&f, "/networking/firewall"))
        .token(&token)
        .json(with(json!({ "direction": "sideways", "port_start": 70000 })))
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "direction")
        .assert_json_path("errors.1.source.field", "port_start");

    for port in 0..50 {
        rule(&f, 1000 + port).await?;
    }
    app.post(api(&f, "/networking/firewall"))
        .token(&token)
        .json(valid)
        .await
        .assert_unprocessable()
        .assert_json_path("errors.0.source.field", "rules")
        .assert_json_path("errors.0.detail", "A server can have at most 50 firewall rules.");
    app.post(api(&f, "/networking/firewall"))
        .token(&token)
        .json(json!({ "direction": "sideways" }))
        .await
        .assert_unprocessable()
        .assert_json_fragment(json!({ "source": { "field": "rules" } }));
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn a_firewall_rule_is_deleted_and_the_daemon_updated(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(SYNC_URL, ok());
    let (f, token) = api_fixture().await?;
    let existing = rule(&f, 25565).await?;

    app.delete(api(&f, &format!("/networking/firewall/{}", existing.id)))
        .token(&token)
        .await
        .assert_no_content();
    assert!(FirewallRule::find(existing.id).await?.is_none());
    http.assert_sent(|request| is_sync_of(request, &f.server));

    Ok(())
}

#[laravel::test]
async fn firewall_endpoints_deny_keys_scopes_and_subusers_without_the_permission(
    app: Application,
) -> laravel::Result<()> {
    let http = fake_daemon();
    let (f, _) = api_fixture().await?;
    let existing = rule(&f, 25565).await?;
    let endpoints = [
        (Method::GET, "/networking/firewall".to_owned(), "firewall.read", false),
        (Method::POST, "/networking/firewall".to_owned(), "firewall.create", true),
        (
            Method::DELETE,
            format!("/networking/firewall/{}", existing.id),
            "firewall.delete",
            false,
        ),
    ];

    let files_only = issue(&f.owner, &["file.read"], None).await?;
    let other = sibling(&f, "Other", 25570).await?;
    let scoped = issue(&f.owner, &["firewall.*"], Some(vec![other.id])).await?;
    let teammate = User::factory().create().await?;
    share(&f.server, &teammate, &["firewall.read"]).await?;
    let teammate_token = issue(&teammate, &["*"], None).await?;
    for (method, path, permission, form) in &endpoints {
        let body = json!({ "direction": "invalid-direction" });
        app.request(method.clone(), api(&f, path))
            .token(&files_only)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", key_lacks(permission));
        app.request(method.clone(), api(&f, path))
            .token(&scoped)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", if *form { UNAUTHORIZED } else { NOT_SCOPED });
        if *permission != "firewall.read" {
            app.request(method.clone(), api(&f, path))
                .token(&teammate_token)
                .json(body)
                .await
                .assert_forbidden()
                .assert_json_path("errors.0.detail", if *form { UNAUTHORIZED } else { USER_DENIED });
        }
    }
    // The subuser may read.
    app.get(api(&f, "/networking/firewall"))
        .token(&teammate_token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 1);
    http.assert_nothing_sent();
    assert!(FirewallRule::find(existing.id).await?.is_some());

    Ok(())
}

// ---------------------------------------------------------------- interconnects

#[laravel::test]
async fn interconnects_are_the_owners_on_the_node_with_their_members(app: Application) -> laravel::Result<()> {
    let (f, token) = api_fixture().await?;
    let second = sibling(&f, "Beta", 25567).await?;
    let mesh = interconnect(&f, "mesh", &[f.server.id, second.id]).await?;
    let alone = interconnect(&f, "alpha-only", &[second.id]).await?;
    let elsewhere = foreign_fixture().await?;
    let (other_owner, other_node) = (elsewhere.owner.id, elsewhere.node.id);
    Interconnect::factory()
        .state(move |interconnect, _| {
            interconnect
                .user_id(other_owner)
                .node_id(other_node)
                .name("aaa-foreign")
        })
        .create()
        .await?;

    app.get(api(&f, "/networking/interconnect"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 2)
        .assert_json_path("meta.pagination.mode", "collection")
        .assert_json_path("data.0.object", "interconnect")
        .assert_json_path("data.0.attributes.id", alone.id)
        .assert_json_path("data.0.attributes.is_member", false)
        .assert_json_path("data.0.attributes.servers.0.id", second.id)
        .assert_json_path("data.1.attributes.id", mesh.id)
        .assert_json_path("data.1.attributes.name", "mesh")
        .assert_json_path("data.1.attributes.node_id", f.node.id)
        .assert_json_path("data.1.attributes.is_member", true)
        .assert_json_count_at("data.1.attributes.servers", 2)
        .assert_json_path("data.1.attributes.servers.0.id", f.server.id)
        .assert_json_path("data.1.attributes.servers.0.name", "Alpha")
        .assert_json_path("data.1.attributes.servers.0.status", "running")
        .assert_json_path("data.1.attributes.servers.1.id", second.id);

    // `settings.read` alone is enough for the key; a subuser needs `settings.read` too.
    let settings_key = issue(&f.owner, &["settings.read"], None).await?;
    app.get(api(&f, "/networking/interconnect"))
        .token(&settings_key)
        .await
        .assert_ok();
    let neither = issue(&f.owner, &["file.read"], None).await?;
    app.get(api(&f, "/networking/interconnect"))
        .token(&neither)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", key_lacks("interconnect.read or settings.read"));
    let other = sibling(&f, "Other", 25570).await?;
    let scoped = issue(&f.owner, &["interconnect.read"], Some(vec![other.id])).await?;
    app.get(api(&f, "/networking/interconnect"))
        .token(&scoped)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", NOT_SCOPED);
    let teammate = User::factory().create().await?;
    share(&f.server, &teammate, &["file.read"]).await?;
    let teammate_token = issue(&teammate, &["*"], None).await?;
    app.get(api(&f, "/networking/interconnect"))
        .token(&teammate_token)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.detail", USER_DENIED);
    let reader = User::factory().create().await?;
    share(&f.server, &reader, &["settings.read"]).await?;
    let reader_token = issue(&reader, &["interconnect.read"], None).await?;
    app.get(api(&f, "/networking/interconnect"))
        .token(&reader_token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", mesh.id)
        .assert_json_count_at("data.0.attributes.servers", 1)
        .assert_json_path("data.0.attributes.servers.0.id", f.server.id);

    let owner_scoped = issue(&f.owner, &["interconnect.read"], Some(vec![f.server.id])).await?;
    app.get(api(&f, "/networking/interconnect"))
        .token(&owner_scoped)
        .await
        .assert_ok()
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.attributes.id", mesh.id)
        .assert_json_count_at("data.0.attributes.servers", 1)
        .assert_json_path("data.0.attributes.servers.0.id", f.server.id);

    Ok(())
}

#[laravel::test]
async fn an_interconnect_is_created_with_the_server_in_it(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(SYNC_URL, ok());
    let (f, token) = api_fixture().await?;

    let response = app
        .post(api(&f, "/networking/interconnect"))
        .token(&token)
        .json(json!({ "name": "velocity-mesh" }))
        .await;
    response
        .assert_created()
        .assert_json_path("object", "interconnect")
        .assert_json_path("attributes.name", "velocity-mesh")
        .assert_json_path("attributes.node_id", f.node.id)
        .assert_json_path("attributes.is_member", true)
        .assert_json_path("attributes.servers.0.id", f.server.id);
    let id = response.json()["attributes"]["id"].as_i64().unwrap();
    let created = Interconnect::find_or_fail(id).await?;
    assert_eq!(created.user_id, f.owner.id);
    assert_eq!(member_ids(&created).await?, vec![f.server.id]);
    http.assert_sent(|request| is_sync_of(request, &f.server));

    for (body, detail) in [
        (json!({}), "Please enter a network name."),
        (
            json!({ "name": "bad name!" }),
            "The name may only contain letters, numbers, dashes, and underscores.",
        ),
        (
            json!({ "name": "velocity-mesh" }),
            "An interconnect with this name already exists on this node.",
        ),
    ] {
        app.post(api(&f, "/networking/interconnect"))
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable()
            .assert_json_path("errors.0.source.field", "name")
            .assert_json_path("errors.0.detail", detail);
    }

    Ok(())
}

#[laravel::test]
async fn servers_join_leave_and_are_added_and_removed(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(SYNC_URL, ok());
    let (f, token) = api_fixture().await?;
    let second = sibling(&f, "Beta", 25567).await?;
    let mesh = interconnect(&f, "mesh", &[second.id]).await?;
    let base = format!("/networking/interconnect/{}", mesh.id);

    app.post(api(&f, &format!("{base}/join")))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "interconnect")
        .assert_json_path("attributes.is_member", true)
        .assert_json_count_at("attributes.servers", 2)
        .assert_json_path("meta.already_member", false);
    http.assert_sent(|request| is_sync_of(request, &f.server));
    app.post(api(&f, &format!("{base}/join")))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("meta.already_member", true);

    app.post(api(&f, &format!("{base}/remove-server")))
        .token(&token)
        .json(json!({ "server_id": second.id }))
        .await
        .assert_ok()
        .assert_json_path("object", "interconnect_membership")
        .assert_json_path("attributes.interconnect_id", mesh.id)
        .assert_json_path("attributes.removed_server_id", second.id)
        .assert_json_path("attributes.deleted_empty_interconnect", false);
    assert_eq!(member_ids(&mesh).await?, vec![f.server.id]);

    app.post(api(&f, &format!("{base}/add-server")))
        .token(&token)
        .json(json!({ "server_id": second.id }))
        .await
        .assert_ok()
        .assert_json_path("attributes.is_member", true)
        .assert_json_path("meta.already_member", false);
    app.post(api(&f, &format!("{base}/add-server")))
        .token(&token)
        .json(json!({ "server_id": second.id }))
        .await
        .assert_ok()
        .assert_json_path("meta.already_member", true);

    app.post(api(&f, &format!("{base}/leave")))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("object", "interconnect_membership")
        .assert_json_path("attributes.interconnect_id", mesh.id)
        .assert_json_path("attributes.server_id", f.server.id)
        .assert_json_path("attributes.deleted_empty_interconnect", false);
    app.post(api(&f, &format!("{base}/remove-server")))
        .token(&token)
        .json(json!({ "server_id": second.id }))
        .await
        .assert_ok()
        .assert_json_path("attributes.deleted_empty_interconnect", true);
    assert!(Interconnect::find(mesh.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn target_servers_must_be_given_the_owners_on_the_node_and_in_the_keys_scope(
    app: Application,
) -> laravel::Result<()> {
    let http = fake_daemon();
    let (f, token) = api_fixture().await?;
    let mesh = interconnect(&f, "mesh", &[f.server.id]).await?;
    let foreign = foreign_fixture().await?;

    for action in ["add-server", "remove-server"] {
        let path = api(&f, &format!("/networking/interconnect/{}/{action}", mesh.id));
        for body in [json!({}), json!({ "server_id": 0 })] {
            app.post(&path)
                .token(&token)
                .json(body)
                .await
                .assert_unprocessable()
                .assert_json_path("errors.0.source.field", "server_id");
        }
        for target in [foreign.server.id, 999999] {
            app.post(&path)
                .token(&token)
                .json(json!({ "server_id": target }))
                .await
                .assert_not_found()
                .assert_json_path("errors.0.detail", "The requested server could not be found.");
        }
    }
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn client_api_blocks_cross_server_interconnect_attach_and_detach_when_api_key_is_scoped(
    app: Application,
) -> laravel::Result<()> {
    let http = fake_daemon().with(SYNC_URL, ok());
    let (f, _) = api_fixture().await?;
    let second = sibling(&f, "Beta", 25567).await?;
    let scoped = issue(&f.owner, &["interconnect.*", "settings.read"], Some(vec![f.server.id])).await?;

    let response = app
        .post(api(&f, "/networking/interconnect"))
        .token(&scoped)
        .json(json!({ "name": "mesh-one" }))
        .await;
    response.assert_created();
    let id = response.json()["attributes"]["id"].as_i64().unwrap();

    for action in ["add-server", "remove-server"] {
        app.post(api(&f, &format!("/networking/interconnect/{id}/{action}")))
            .token(&scoped)
            .json(json!({ "server_id": second.id }))
            .await
            .assert_forbidden()
            .assert_json_path(
                "errors.0.detail",
                "This API key is not authorized to access the target server.",
            );
    }
    assert_eq!(
        member_ids(&Interconnect::find_or_fail(id).await?).await?,
        vec![f.server.id]
    );

    let other_only = interconnect(&f, "other-only", &[second.id]).await?;
    app.post(api(&f, &format!("/networking/interconnect/{}/join", other_only.id)))
        .token(&scoped)
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "This API key is not authorized to access the target server.",
        );
    assert_eq!(member_ids(&other_only).await?, vec![second.id]);

    let shared_mesh = interconnect(&f, "shared-mesh", &[f.server.id, second.id]).await?;
    app.post(api(&f, &format!("/networking/interconnect/{}/leave", shared_mesh.id)))
        .token(&scoped)
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "This API key is not authorized to access the target server.",
        );
    app.delete(api(&f, &format!("/networking/interconnect/{}", shared_mesh.id)))
        .token(&scoped)
        .await
        .assert_forbidden()
        .assert_json_path(
            "errors.0.detail",
            "This API key is not authorized to access the target server.",
        );
    assert_eq!(member_ids(&shared_mesh).await?, vec![f.server.id, second.id]);

    http.assert_sent_count(1);

    Ok(())
}

#[laravel::test]
async fn deleting_an_interconnect_updates_every_member(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(SYNC_URL, ok());
    let (f, token) = api_fixture().await?;
    let second = sibling(&f, "Beta", 25567).await?;
    let mesh = interconnect(&f, "mesh", &[f.server.id, second.id]).await?;

    app.delete(api(&f, &format!("/networking/interconnect/{}", mesh.id)))
        .token(&token)
        .await
        .assert_no_content();
    assert!(Interconnect::find(mesh.id).await?.is_none());
    http.assert_sent(|request| is_sync_of(request, &f.server));
    http.assert_sent(|request| is_sync_of(request, &second));

    Ok(())
}

#[laravel::test]
async fn only_owners_and_admins_with_the_key_permission_manage_interconnects(app: Application) -> laravel::Result<()> {
    let http = fake_daemon().with(SYNC_URL, ok());
    let (f, _) = api_fixture().await?;
    let mesh = interconnect(&f, "mesh", &[f.server.id]).await?;
    let base = format!("/networking/interconnect/{}", mesh.id);
    let endpoints = [
        (
            Method::POST,
            "/networking/interconnect".to_owned(),
            "interconnect.create",
            true,
        ),
        (Method::POST, format!("{base}/join"), "interconnect.update", false),
        (Method::POST, format!("{base}/leave"), "interconnect.update", false),
        (Method::POST, format!("{base}/add-server"), "interconnect.update", false),
        (
            Method::POST,
            format!("{base}/remove-server"),
            "interconnect.update",
            false,
        ),
        (Method::DELETE, base.clone(), "interconnect.delete", false),
    ];
    let owner_only = "Only the server owner or an administrator can manage interconnects.";

    let read_only = issue(&f.owner, &["interconnect.read"], None).await?;
    let other = sibling(&f, "Other", 25570).await?;
    let scoped = issue(&f.owner, &["interconnect.*"], Some(vec![other.id])).await?;
    let teammate = User::factory().create().await?;
    share(&f.server, &teammate, &["settings.read", "settings.rename"]).await?;
    let teammate_token = issue(&teammate, &["*"], None).await?;
    for (method, path, permission, form) in &endpoints {
        let body = json!({ "name": "bad name!", "server_id": other.id });
        app.request(method.clone(), api(&f, path))
            .token(&read_only)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", key_lacks(permission));
        app.request(method.clone(), api(&f, path))
            .token(&scoped)
            .json(body.clone())
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", if *form { UNAUTHORIZED } else { NOT_SCOPED });
        app.request(method.clone(), api(&f, path))
            .token(&teammate_token)
            .json(body)
            .await
            .assert_forbidden()
            .assert_json_path("errors.0.detail", if *form { UNAUTHORIZED } else { owner_only });
    }
    http.assert_nothing_sent();
    assert_eq!(member_ids(&mesh).await?, vec![f.server.id]);

    // An admin who doesn't own the server may.
    let admin = app::testing::admin().await?;
    let admin_token = issue(&admin, &["interconnect.*"], None).await?;
    app.post(api(&f, &format!("{base}/leave")))
        .token(&admin_token)
        .await
        .assert_ok()
        .assert_json_path("attributes.deleted_empty_interconnect", true);

    Ok(())
}
