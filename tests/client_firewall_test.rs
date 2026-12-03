//! Ports of `ServerFirewallTest` and the firewall cases of `ServerSubuserPermissionsTest` (area B).

mod client_support;

use app::models::FirewallRule;
use app::testing::fake_daemon;
use client_support::*;
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

fn rule(source: &str, port: Option<i64>) -> Value {
    json!({ "direction": "inbound", "action": "deny", "protocol": "tcp", "source": source, "port_start": port })
}

async fn rules_for(fixture: &Fixture) -> laravel::Result<Vec<FirewallRule>> {
    FirewallRule::query()
        .filter(FirewallRule::server_id.eq(fixture.server.id))
        .order_by(FirewallRule::id)
        .get()
        .await
}

#[laravel::test]
async fn server_owner_can_view_the_firewall_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;

    app.get(format!("/server/{}/networking/firewall", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .component("server/networking/firewall")
        .equals("server.id", f.server.id)
        .equals("server.name", "Alpha")
        .has_count("rules", 0);

    Ok(())
}

#[laravel::test]
async fn admin_can_view_the_firewall_page_for_any_server(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let admin = app::testing::admin().await?;

    app.get(format!("/server/{}/networking/firewall", f.server.id))
        .acting_as(&admin)
        .await
        .assert_ok();

    Ok(())
}

#[laravel::test]
async fn other_users_cannot_view_the_firewall_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let stranger = app::testing::user().await?;

    app.get(format!("/server/{}/networking/firewall", f.server.id))
        .acting_as(&stranger)
        .await
        .assert_status(403);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_create_a_firewall_rule(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());

    app.post(format!("/server/{}/networking/firewall", f.server.id))
        .acting_as(&f.owner)
        .json(json!({
            "direction": "inbound", "action": "deny", "protocol": "tcp", "source": "0.0.0.0/0",
            "port_start": 22, "port_end": 22, "notes": "Block SSH",
        }))
        .header("accept", "text/html")
        .await
        .assert_redirect()
        .assert_session_has("success", "Firewall rule created.");

    let rules = rules_for(&f).await?;
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].direction, "inbound");
    assert_eq!(rules[0].action, "deny");
    assert_eq!(rules[0].protocol, "tcp");
    assert_eq!(rules[0].port_start, Some(22));
    assert_eq!(rules[0].notes.as_deref(), Some("Block SSH"));

    Ok(())
}

#[laravel::test]
async fn server_owner_can_create_port_range_and_icmp_rules(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    let url = format!("/server/{}/networking/firewall", f.server.id);

    app.post(&url)
        .acting_as(&f.owner)
        .form([
            ("direction", "outbound"),
            ("action", "allow"),
            ("protocol", "udp"),
            ("source", "10.0.0.0/8"),
            ("port_start", "8000"),
            ("port_end", "9000"),
        ])
        .await
        .assert_session_has("success", "Firewall rule created.");
    app.post(&url)
        .acting_as(&f.owner)
        .form([
            ("direction", "inbound"),
            ("action", "deny"),
            ("protocol", "icmp"),
            ("source", "0.0.0.0/0"),
        ])
        .await
        .assert_session_has("success", "Firewall rule created.");

    let rules = rules_for(&f).await?;
    assert_eq!((rules[0].port_start, rules[0].port_end), (Some(8000), Some(9000)));
    assert_eq!((rules[1].protocol.as_str(), rules[1].port_start), ("icmp", None));

    Ok(())
}

#[laravel::test]
async fn rule_fields_are_validated(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon();
    let url = format!("/server/{}/networking/firewall", f.server.id);

    for (body, field) in [
        (rule("0.0.0.0/0", None), "port_start"),
        (
            json!({ "direction": "inbound", "action": "deny", "protocol": "tcp", "source": "0.0.0.0/0", "port_start": 9000, "port_end": 8000 }),
            "port_end",
        ),
        (
            json!({ "action": "deny", "protocol": "tcp", "source": "0.0.0.0/0", "port_start": 1 }),
            "direction",
        ),
        (
            json!({ "direction": "sideways", "action": "deny", "protocol": "tcp", "source": "0.0.0.0/0", "port_start": 1 }),
            "direction",
        ),
        (
            json!({ "direction": "inbound", "action": "maybe", "protocol": "tcp", "source": "0.0.0.0/0", "port_start": 1 }),
            "action",
        ),
        (
            json!({ "direction": "inbound", "action": "deny", "protocol": "gre", "source": "0.0.0.0/0", "port_start": 1 }),
            "protocol",
        ),
        (rule("0.0.0.0/0", Some(70000)), "port_start"),
        (
            json!({ "direction": "inbound", "action": "deny", "protocol": "tcp", "port_start": 1 }),
            "source",
        ),
        (rule(&"1".repeat(50), Some(1)), "source"),
    ] {
        app.post(&url)
            .acting_as(&f.owner)
            .json(body)
            .await
            .assert_status(422)
            .assert_invalid(&[field]);
    }
    app.post(&url)
        .acting_as(&f.owner)
        .json(rule("0.0.0.0/0", None))
        .await
        .assert_json_path(
            "errors.port_start.0",
            "A port or port range is required for TCP and UDP rules.",
        );
    app.post(&url)
        .acting_as(&f.owner)
        .json(json!({ "direction": "inbound", "action": "deny", "protocol": "tcp", "source": "0.0.0.0/0", "port_start": 9000, "port_end": 8000 }))
        .await
        .assert_json_path("errors.port_end.0", "The end port must be greater than or equal to the start port.");

    assert!(rules_for(&f).await?.is_empty());
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn firewall_source_must_be_a_valid_ip_address_or_cidr_range(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    let url = format!("/server/{}/networking/firewall", f.server.id);

    for (source, valid) in [
        ("203.0.113.5", true),
        ("10.0.0.0/8", true),
        ("0.0.0.0/0", true),
        ("2001:db8::1", true),
        ("2001:db8::/32", true),
        ("example.com", false),
        ("1.2.3.4; rm -rf /", false),
        ("10.0.0.0/33", false),
        ("not-an-ip", false),
    ] {
        let response = app.post(&url).acting_as(&f.owner).json(rule(source, Some(25565))).await;
        if valid {
            response.assert_status(302);
            assert!(
                FirewallRule::query()
                    .filter(FirewallRule::source.eq(source))
                    .exists()
                    .await?,
                "{source}"
            );
        } else {
            response.assert_status(422).assert_invalid(&["source"]);
        }
    }
    assert_eq!(rules_for(&f).await?.len(), 5);

    Ok(())
}

#[laravel::test]
async fn firewall_rules_are_capped_per_server(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let server_id = f.server.id;
    FirewallRule::factory()
        .count(50)
        .state(move |rule, _| rule.server_id(server_id))
        .create()
        .await?;

    app.post(format!("/server/{}/networking/firewall", f.server.id))
        .acting_as(&f.owner)
        .json(rule("203.0.113.5", Some(25565)))
        .await
        .assert_status(422)
        .assert_json_path("errors.rules.0", "A server can have at most 50 firewall rules.");
    // The cap is reported alongside field errors, as PHP's `after` hook does.
    app.post(format!("/server/{}/networking/firewall", f.server.id))
        .acting_as(&f.owner)
        .json(rule("not-an-ip", Some(25565)))
        .await
        .assert_status(422)
        .assert_invalid(&["rules", "source"]);
    assert_eq!(rules_for(&f).await?.len(), 50);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_delete_a_firewall_rule(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    let server_id = f.server.id;
    let rule = FirewallRule::factory()
        .state(move |rule, _| rule.server_id(server_id))
        .create()
        .await?;

    app.delete(format!("/server/{}/networking/firewall/{}", f.server.id, rule.id))
        .acting_as(&f.owner)
        .await
        .assert_redirect()
        .assert_session_has("success", "Firewall rule deleted.");
    assert!(rules_for(&f).await?.is_empty());

    app.delete(format!("/server/{}/networking/firewall/{}", f.server.id, rule.id))
        .acting_as(&f.owner)
        .await
        .assert_status(404);

    Ok(())
}

#[laravel::test]
async fn cannot_delete_a_rule_belonging_to_another_server(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let other = FirewallRule::factory().create().await?;

    app.delete(format!("/server/{}/networking/firewall/{}", f.server.id, other.id))
        .acting_as(&f.owner)
        .header("accept", "application/json")
        .await
        .assert_status(422);
    assert!(FirewallRule::find(other.id).await?.is_some());

    // The service refuses it too, whichever handler calls it.
    let error = app::services::server_firewall::delete(&f.server, FirewallRule::find_or_fail(other.id).await?)
        .await
        .expect_err("another server's rule");
    assert_eq!(error.status(), 422);
    assert!(FirewallRule::find(other.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn firewall_rules_are_listed_on_the_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let server_id = f.server.id;
    FirewallRule::factory()
        .state(move |rule, _| {
            rule.server_id(server_id)
                .direction("inbound")
                .action("deny")
                .protocol("tcp")
                .source("0.0.0.0/0")
                .port_start(Some(22))
                .port_end(Some(22))
        })
        .create()
        .await?;
    FirewallRule::factory()
        .state(move |rule, _| {
            rule.server_id(server_id)
                .direction("outbound")
                .action("allow")
                .protocol("udp")
                .source("10.0.0.0/8")
                .notes(Some("DNS".to_owned()))
        })
        .create()
        .await?;

    app.get(format!("/server/{}/networking/firewall", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("rules", 2)
        .equals("rules.0.direction", "outbound")
        .equals("rules.0.notes", "DNS")
        .equals("rules.1.port_start", 22);

    Ok(())
}

#[laravel::test]
async fn creating_and_deleting_firewall_rules_pushes_server_config_to_the_daemon(
    app: Application,
) -> laravel::Result<()> {
    let f = fixture().await?;
    let http = fake_daemon().with(SYNC_URL, ok());

    app.post(format!("/server/{}/networking/firewall", f.server.id))
        .acting_as(&f.owner)
        .json(rule("203.0.113.5", Some(25565)))
        .await
        .assert_session_has("success", "Firewall rule created.")
        .assert_session_missing("warning");
    http.assert_sent(|request| {
        is_sync_of(request, &f.server)
            && request.data()["server"]["firewall_rules"][0]["source"] == "203.0.113.5"
            && request.data()["server"]["firewall_rules"][0]["port_start"] == 25565
    });

    let rule = rules_for(&f).await?.remove(0);
    app.delete(format!("/server/{}/networking/firewall/{}", f.server.id, rule.id))
        .acting_as(&f.owner)
        .await
        .assert_session_has("success", "Firewall rule deleted.");
    http.assert_sent(|request| {
        is_sync_of(request, &f.server) && request.data()["server"]["firewall_rules"] == json!([])
    });

    Ok(())
}

#[laravel::test]
async fn failed_syncs_warn_that_the_daemon_needs_syncing(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, client::response().status(500));

    app.post(format!("/server/{}/networking/firewall", f.server.id))
        .acting_as(&f.owner)
        .json(rule("203.0.113.5", Some(25565)))
        .await
        .assert_session_has("success", "Firewall rule created.")
        .assert_session_has(
            "warning",
            "skyportd could not be updated automatically. This server will need to be synced later.",
        );

    Ok(())
}

#[laravel::test]
async fn subuser_firewall_permissions_are_enforced(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let _http = fake_daemon().with(SYNC_URL, ok());
    let reader = subuser(&f, &["firewall.read"]).await?;
    let creator = subuser(&f, &["firewall.create"]).await?;
    let deleter = subuser(&f, &["firewall.delete"]).await?;
    let server_id = f.server.id;
    let existing = FirewallRule::factory()
        .state(move |rule, _| rule.server_id(server_id))
        .create()
        .await?;
    let page = format!("/server/{}/networking/firewall", f.server.id);
    let delete = format!("{page}/{}", existing.id);

    app.get(&page).acting_as(&reader).await.assert_ok();
    app.get(&page).acting_as(&creator).await.assert_status(403);
    app.post(&page)
        .acting_as(&reader)
        .json(rule("203.0.113.5", Some(1)))
        .await
        .assert_status(403);
    // Authorization runs before validation: an invalid body is still a 403.
    app.post(&page)
        .acting_as(&reader)
        .json(json!({}))
        .await
        .assert_status(403);
    app.delete(&delete).acting_as(&creator).await.assert_status(403);

    app.post(&page)
        .acting_as(&creator)
        .json(rule("203.0.113.5", Some(1)))
        .await
        .assert_status(302);
    app.delete(&delete).acting_as(&deleter).await.assert_status(302);
    assert_eq!(rules_for(&f).await?.len(), 1);

    Ok(())
}
