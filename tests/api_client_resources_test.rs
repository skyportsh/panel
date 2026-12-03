//! The Client API's server resources end to end: ports of
//! `client backups, databases, allocations, firewall, interconnects, workflows, subusers, and
//! settings endpoints work end to end` (`ClientServersApiTest.php`) and the cross-tenant and
//! authorize-before-validate cases of `ClientApiPermissionsTest.php`.

mod api_support;
mod client_support;

use api_support::*;
use app::models::{
    Allocation, Backup, DatabaseHost, FirewallRule, Interconnect, ServerDatabase, ServerUser, User, Workflow,
};
use app::services::app_settings;
use app::testing::fake_daemon;
use client_support::*;
use laravel::model::update;
use laravel::testing::prelude::*;
use serde_json::json;

#[laravel::test(app = with_fake_provisioner)]
async fn client_backups_databases_allocations_firewall_interconnects_workflows_subusers_and_settings_endpoints_work_end_to_end(
    app: Application,
) -> laravel::Result<()> {
    let _http = fake_daemon().with("node.example.com:2800/*", ok());
    let (f, token) = api_fixture().await?;

    // Backups: create, show, guard deleting while creating, then complete & delete.
    let response = app
        .post(api(&f, "/backups"))
        .token(&token)
        .json(json!({ "name": "Pre-upgrade" }))
        .await;
    response.assert_created();
    let backup_id = response.json()["attributes"]["id"].as_i64().unwrap();
    app.get(api(&f, &format!("/backups/{backup_id}")))
        .token(&token)
        .await
        .assert_ok();
    app.delete(api(&f, &format!("/backups/{backup_id}")))
        .token(&token)
        .await
        .assert_unprocessable();
    let mut backup = Backup::find_or_fail(backup_id).await?;
    update!(backup { status: "completed" }).await?;
    app.post(api(&f, &format!("/backups/{backup_id}/restore")))
        .token(&token)
        .await
        .assert_ok();
    app.delete(api(&f, &format!("/backups/{backup_id}")))
        .token(&token)
        .await
        .assert_unprocessable();
    let mut backup = Backup::find_or_fail(backup_id).await?;
    update!(backup { status: "completed" }).await?;
    app.delete(api(&f, &format!("/backups/{backup_id}")))
        .token(&token)
        .await
        .assert_no_content();

    // Databases
    let node_id = f.node.id;
    let host = DatabaseHost::factory()
        .state(move |host, _| host.node_id(Some(node_id)))
        .create()
        .await?;
    app.get(api(&f, "/databases/hosts")).token(&token).await.assert_ok();
    let response = app
        .post(api(&f, "/databases"))
        .token(&token)
        .json(json!({ "database_host_id": host.id, "database": "economy", "remote": "%" }))
        .await;
    response.assert_created();
    let database_id = response.json()["attributes"]["id"].as_i64().unwrap();
    app.post(api(&f, &format!("/databases/{database_id}/rotate-password")))
        .token(&token)
        .await
        .assert_ok();
    app.delete(api(&f, &format!("/databases/{database_id}")))
        .token(&token)
        .await
        .assert_no_content();

    // Allocations
    app_settings::set_allocations_enabled(true).await?;
    app_settings::set_allocations_limit(5).await?;
    let free = free_allocation(&f, 25566).await?;
    app.post(api(&f, "/networking/allocations"))
        .token(&token)
        .await
        .assert_created();
    app.patch(api(&f, "/networking/allocations/primary"))
        .token(&token)
        .json(json!({ "allocation_id": free.id }))
        .await
        .assert_ok();
    app.delete(api(&f, &format!("/networking/allocations/{}", f.allocation.id)))
        .token(&token)
        .await
        .assert_no_content();

    // Firewall
    let response = app
        .post(api(&f, "/networking/firewall"))
        .token(&token)
        .json(json!({
            "direction": "inbound",
            "action": "allow",
            "protocol": "tcp",
            "source": "10.0.0.0/8",
            "port_start": 25565,
        }))
        .await;
    response.assert_created();
    let rule_id = response.json()["attributes"]["id"].as_i64().unwrap();
    assert!(FirewallRule::find(rule_id).await?.is_some());
    app.delete(api(&f, &format!("/networking/firewall/{rule_id}")))
        .token(&token)
        .await
        .assert_no_content();

    // Interconnect
    let second = sibling(&f, "Beta", 25567).await?;
    let response = app
        .post(api(&f, "/networking/interconnect"))
        .token(&token)
        .json(json!({ "name": "velocity-mesh" }))
        .await;
    response.assert_created();
    let interconnect_id = response.json()["attributes"]["id"].as_i64().unwrap();
    assert!(Interconnect::find(interconnect_id).await?.is_some());
    app.post(api(
        &f,
        &format!("/networking/interconnect/{interconnect_id}/add-server"),
    ))
    .token(&token)
    .json(json!({ "server_id": second.id }))
    .await
    .assert_ok();
    app.post(api(
        &f,
        &format!("/networking/interconnect/{interconnect_id}/remove-server"),
    ))
    .token(&token)
    .json(json!({ "server_id": second.id }))
    .await
    .assert_ok();
    app.delete(api(&f, &format!("/networking/interconnect/{interconnect_id}")))
        .token(&token)
        .await
        .assert_no_content();

    // Workflows
    let response = app
        .post(api(&f, "/workflows"))
        .token(&token)
        .json(json!({ "name": "Nightly Restart" }))
        .await;
    response.assert_created();
    let workflow_id = response.json()["attributes"]["id"].as_i64().unwrap();
    assert!(Workflow::find(workflow_id).await?.is_some());
    app.patch(api(&f, &format!("/workflows/{workflow_id}")))
        .token(&token)
        .json(json!({ "enabled": true }))
        .await
        .assert_ok();
    app.delete(api(&f, &format!("/workflows/{workflow_id}")))
        .token(&token)
        .await
        .assert_no_content();

    // Subusers
    let invitee = app::testing::user().await?;
    let response = app
        .post(api(&f, "/users"))
        .token(&token)
        .json(json!({ "email": invitee.email, "permissions": ["backup.read"] }))
        .await;
    response.assert_created();
    let subuser_id = response.json()["attributes"]["id"].as_i64().unwrap();
    app.patch(api(&f, &format!("/users/{subuser_id}")))
        .token(&token)
        .json(json!({ "permissions": ["backup.read", "file.read"] }))
        .await
        .assert_ok();
    app.delete(api(&f, &format!("/users/{subuser_id}")))
        .token(&token)
        .await
        .assert_no_content();

    // Settings
    app.get(api(&f, "/settings"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.sftp.host", "node.example.com");
    app_settings::set_sftp_ip_mode("allocation_ip").await?;
    let mut free = free;
    update!(free {
        bind_ip: "198.51.100.25",
        ip_alias: None::<String>
    })
    .await?;
    app.get(api(&f, "/settings"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("attributes.sftp.host", "198.51.100.25");
    app.patch(api(&f, "/settings/general"))
        .token(&token)
        .json(json!({ "name": "Renamed Survival" }))
        .await
        .assert_ok()
        .assert_json_path("attributes.name", "Renamed Survival");
    app.patch(api(&f, "/settings/startup"))
        .token(&token)
        .json(json!({ "docker_image": "ghcr.io/java:21" }))
        .await
        .assert_ok();

    Ok(())
}

#[laravel::test]
async fn client_api_returns_uniform_404_on_cross_tenant_child_server_resources(
    app: Application,
) -> laravel::Result<()> {
    let _http = fake_daemon().with("node.example.com:2800/*", ok());
    let (a, token) = api_fixture().await?;
    let b = foreign_fixture().await?;
    let b_server = b.server.id;

    let other_backup = Backup::factory()
        .state(move |backup, _| backup.server_id(b_server))
        .create()
        .await?;
    let b_node = b.node.id;
    let host = DatabaseHost::factory()
        .state(move |host, _| host.node_id(Some(b_node)))
        .create()
        .await?;
    let host_id = host.id;
    let other_database = ServerDatabase::factory()
        .state(move |database, _| database.server_id(b_server).database_host_id(host_id))
        .create()
        .await?;
    let other_allocation = Allocation::factory()
        .state(move |allocation, _| allocation.node_id(b_node).server_id(Some(b_server)))
        .create()
        .await?;
    let other_rule = FirewallRule::factory()
        .state(move |rule, _| rule.server_id(b_server))
        .create()
        .await?;
    let other_subuser = ServerUser::factory()
        .state(move |subuser, _| subuser.server_id(b_server))
        .create()
        .await?;
    let other_workflow = Workflow::factory()
        .state(move |workflow, _| workflow.server_id(b_server))
        .create()
        .await?;
    let (b_owner, b_node) = (b.owner.id, b.node.id);
    let other_interconnect = Interconnect::factory()
        .state(move |interconnect, _| interconnect.user_id(b_owner).node_id(b_node).name("other-tenant-mesh"))
        .create()
        .await?;

    let cases: Vec<(&str, String, serde_json::Value, &str)> = vec![
        ("GET", format!("/backups/{}", other_backup.id), json!({}), "backup"),
        (
            "POST",
            format!("/backups/{}/restore", other_backup.id),
            json!({}),
            "backup",
        ),
        ("DELETE", format!("/backups/{}", other_backup.id), json!({}), "backup"),
        (
            "GET",
            format!("/backups/{}/download", other_backup.id),
            json!({}),
            "backup",
        ),
        (
            "POST",
            format!("/databases/{}/rotate-password", other_database.id),
            json!({}),
            "database",
        ),
        (
            "DELETE",
            format!("/databases/{}", other_database.id),
            json!({}),
            "database",
        ),
        (
            "PATCH",
            "/networking/allocations/primary".to_owned(),
            json!({ "allocation_id": other_allocation.id }),
            "allocation",
        ),
        (
            "DELETE",
            format!("/networking/allocations/{}", other_allocation.id),
            json!({}),
            "allocation",
        ),
        (
            "DELETE",
            format!("/networking/firewall/{}", other_rule.id),
            json!({}),
            "firewall rule",
        ),
        (
            "PATCH",
            format!("/users/{}", other_subuser.id),
            json!({ "permissions": ["control.console"] }),
            "subuser",
        ),
        ("DELETE", format!("/users/{}", other_subuser.id), json!({}), "subuser"),
        (
            "GET",
            format!("/workflows/{}", other_workflow.id),
            json!({}),
            "workflow",
        ),
        (
            "PATCH",
            format!("/workflows/{}", other_workflow.id),
            json!({ "name": "pwn" }),
            "workflow",
        ),
        (
            "DELETE",
            format!("/workflows/{}", other_workflow.id),
            json!({}),
            "workflow",
        ),
        (
            "POST",
            format!("/networking/interconnect/{}/join", other_interconnect.id),
            json!({}),
            "interconnect",
        ),
        (
            "POST",
            format!("/networking/interconnect/{}/leave", other_interconnect.id),
            json!({}),
            "interconnect",
        ),
        (
            "DELETE",
            format!("/networking/interconnect/{}", other_interconnect.id),
            json!({}),
            "interconnect",
        ),
    ];
    for (method, path, body, what) in cases {
        app.request(method.parse().unwrap(), api(&a, &path))
            .token(&token)
            .json(body)
            .await
            .assert_not_found()
            .assert_json_path("errors.0.code", "NotFoundHttpException")
            .assert_json_path("errors.0.detail", format!("The requested {what} could not be found."));
    }

    // Nothing of the other tenant changed.
    assert!(Backup::find(other_backup.id).await?.is_some());
    assert!(ServerDatabase::find(other_database.id).await?.is_some());
    assert!(FirewallRule::find(other_rule.id).await?.is_some());
    assert!(ServerUser::find(other_subuser.id).await?.is_some());
    assert_eq!(
        Workflow::find_or_fail(other_workflow.id).await?.name,
        other_workflow.name
    );
    assert!(Interconnect::find(other_interconnect.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn missing_child_records_and_servers_are_404s(app: Application) -> laravel::Result<()> {
    let _http = fake_daemon();
    let (f, token) = api_fixture().await?;

    for (method, path) in [
        ("GET", "/backups/999999"),
        ("GET", "/backups/999999/download"),
        ("POST", "/backups/999999/restore"),
        ("DELETE", "/backups/999999"),
        ("POST", "/databases/999999/rotate-password"),
        ("DELETE", "/databases/999999"),
        ("DELETE", "/networking/allocations/999999"),
        ("DELETE", "/networking/firewall/999999"),
        ("POST", "/networking/interconnect/999999/join"),
        ("POST", "/networking/interconnect/999999/leave"),
        ("POST", "/networking/interconnect/999999/add-server"),
        ("POST", "/networking/interconnect/999999/remove-server"),
        ("DELETE", "/networking/interconnect/999999"),
        ("GET", "/workflows/999999"),
        ("PATCH", "/workflows/999999"),
        ("DELETE", "/workflows/999999"),
        ("PATCH", "/users/999999"),
        ("DELETE", "/users/999999"),
    ] {
        app.request(method.parse().unwrap(), api(&f, path))
            .token(&token)
            .json(json!({}))
            .await
            .assert_not_found()
            .assert_json_path("errors.0.detail", "The requested resource could not be found.");
    }
    for path in [
        "/backups",
        "/databases",
        "/databases/hosts",
        "/networking/allocations",
        "/networking/firewall",
        "/networking/interconnect",
        "/workflows",
        "/users",
        "/settings",
    ] {
        app.get(format!("/api/v1/client/servers/999999{path}"))
            .token(&token)
            .await
            .assert_not_found();
    }

    Ok(())
}

#[laravel::test]
async fn client_api_authorizes_form_requests_before_validation_on_every_server_form(
    app: Application,
) -> laravel::Result<()> {
    let _http = fake_daemon();
    let (a, token) = api_fixture().await?;
    let b = foreign_fixture().await?;
    let b_workflow = b.server.id;
    let workflow = Workflow::factory()
        .state(move |workflow, _| workflow.server_id(b_workflow))
        .create()
        .await?;
    let subuser_row = ServerUser::factory()
        .state({
            let server_id = b.server.id;
            move |subuser, _| subuser.server_id(server_id)
        })
        .create()
        .await?;

    // Owner A's full key against owner B's server, with invalid bodies: 403, never 422.
    for (method, path, body) in [
        (
            "POST",
            "/networking/firewall".to_owned(),
            json!({ "direction": "invalid-direction" }),
        ),
        ("POST", "/databases".to_owned(), json!({ "database": "bad name!" })),
        (
            "PATCH",
            "/networking/allocations/primary".to_owned(),
            json!({ "allocation_id": "x" }),
        ),
        (
            "POST",
            "/networking/interconnect".to_owned(),
            json!({ "name": "bad name!" }),
        ),
        ("PATCH", "/settings/general".to_owned(), json!({ "name": "" })),
        (
            "PATCH",
            "/settings/startup".to_owned(),
            json!({ "docker_image": "ghcr.io/attacker/invalid:probe" }),
        ),
        ("POST", "/users".to_owned(), json!({ "email": "not-an-email" })),
        (
            "PATCH",
            format!("/users/{}", subuser_row.id),
            json!({ "permissions": ["nope"] }),
        ),
        ("POST", "/workflows".to_owned(), json!({ "name": "" })),
        (
            "PATCH",
            format!("/workflows/{}", workflow.id),
            json!({ "nodes": "nope" }),
        ),
    ] {
        app.request(
            method.parse().unwrap(),
            format!("/api/v1/client/servers/{}{path}", b.server.id),
        )
        .token(&token)
        .json(body)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException")
        .assert_json_path("errors.0.detail", UNAUTHORIZED);
    }
    // The same requests on A's own server are validated.
    app.post(api(&a, "/networking/firewall"))
        .token(&token)
        .json(json!({ "direction": "invalid-direction" }))
        .await
        .assert_unprocessable();

    Ok(())
}

#[laravel::test]
async fn client_api_returns_403_not_422_when_probing_unowned_or_unscoped_server_settings_startup_with_invalid_docker_image(
    app: Application,
) -> laravel::Result<()> {
    let _http = fake_daemon();
    let (a, a_token) = api_fixture().await?;
    let b = foreign_fixture().await?;
    let probe = json!({ "docker_image": "ghcr.io/attacker/invalid:probe" });

    app.patch(format!("/api/v1/client/servers/{}/settings/startup", b.server.id))
        .token(&a_token)
        .json(probe.clone())
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException");

    let other_owned = sibling(&a, "Other", 25570).await?;
    let scoped = issue(&a.owner, &["settings.startup"], Some(vec![other_owned.id])).await?;
    app.patch(api(&a, "/settings/startup"))
        .token(&scoped)
        .json(probe.clone())
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException");

    let teammate = User::factory().create().await?;
    share(&a.server, &teammate, &["settings.read"]).await?;
    let teammate_token = issue(&teammate, &["*"], None).await?;
    app.patch(api(&a, "/settings/startup"))
        .token(&teammate_token)
        .json(probe)
        .await
        .assert_forbidden()
        .assert_json_path("errors.0.code", "AuthorizationException");

    Ok(())
}
