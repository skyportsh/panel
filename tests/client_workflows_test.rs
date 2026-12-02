//! Ports of `ServerWorkflowsTest` (area B).

mod client_support;

use app::models::Workflow;
use client_support::*;
use laravel::testing::prelude::*;
use serde_json::json;

async fn workflow_for(fixture: &Fixture) -> laravel::Result<Workflow> {
    let server_id = fixture.server.id;
    Workflow::factory()
        .state(move |workflow, _| workflow.server_id(server_id))
        .create()
        .await
}

#[laravel::test]
async fn server_owner_can_view_workflows_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let workflow = workflow_for(&f).await?;

    app.get(format!("/server/{}/workflows", f.server.id))
        .acting_as(&f.owner)
        .await
        .assert_ok()
        .assert_inertia()
        .component("server/workflows")
        .equals("server.id", f.server.id)
        .has_count("workflows", 1)
        .equals("workflows.0.id", workflow.id)
        .equals("workflows.0.enabled", true)
        .equals("workflows.0.nodes", json!([]));

    Ok(())
}

#[laravel::test]
async fn administrator_can_view_workflows_page(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let admin = app::testing::admin().await?;

    app.get(format!("/server/{}/workflows", f.server.id))
        .acting_as(&admin)
        .await
        .assert_ok();

    Ok(())
}

#[laravel::test]
async fn subuser_with_settings_permission_cannot_access_workflows(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let subuser = subuser(&f, &["settings"]).await?;
    let workflow = workflow_for(&f).await?;
    let base = format!("/server/{}/workflows", f.server.id);
    let item = format!("{base}/{}", workflow.id);

    app.get(&base)
        .acting_as(&subuser)
        .await
        .assert_status(403)
        .assert_inertia()
        .equals(
            "error.message",
            "Only the server owner or an administrator can manage workflows.",
        );
    app.post(&base)
        .acting_as(&subuser)
        .json(json!({ "name": "Exploit Workflow" }))
        .await
        .assert_status(403);
    app.patch(&item)
        .acting_as(&subuser)
        .json(json!({ "name": "Updated" }))
        .await
        .assert_status(403);
    app.delete(&item).acting_as(&subuser).await.assert_status(403);

    // Invalid payloads must still 403: authorization runs before validation.
    app.post(&base)
        .acting_as(&subuser)
        .json(json!({}))
        .await
        .assert_status(403);
    app.patch(&item)
        .acting_as(&subuser)
        .json(json!({ "nodes": "not-an-array" }))
        .await
        .assert_status(403);

    assert_eq!(Workflow::find(workflow.id).await?.map(|w| w.name), Some(workflow.name));

    Ok(())
}

#[laravel::test]
async fn subuser_with_console_permission_cannot_access_workflows(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let subuser = subuser(&f, &["console", "settings"]).await?;

    app.get(format!("/server/{}/workflows", f.server.id))
        .acting_as(&subuser)
        .await
        .assert_status(403);
    app.post(format!("/server/{}/workflows", f.server.id))
        .acting_as(&subuser)
        .json(json!({ "name": "Exploit Workflow" }))
        .await
        .assert_status(403);

    Ok(())
}

#[laravel::test]
async fn server_owner_and_admins_can_create_workflows(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let admin = app::testing::admin().await?;
    let url = format!("/server/{}/workflows", f.server.id);

    app.post(&url)
        .acting_as(&f.owner)
        .json(json!({ "name": "Auto Restart" }))
        .await
        .assert_redirect()
        .assert_session_has("success", "Workflow created.");
    app.post(&url)
        .acting_as(&admin)
        .json(json!({ "name": "Admin Workflow" }))
        .await
        .assert_session_has("success", "Workflow created.");

    let workflows = Workflow::query()
        .filter(Workflow::server_id.eq(f.server.id))
        .order_by(Workflow::id)
        .get()
        .await?;
    assert_eq!(workflows.len(), 2);
    assert_eq!(workflows[0].name, "Auto Restart");
    assert!(workflows[0].enabled);
    assert_eq!(workflows[0].nodes, json!([]));

    app.post(&url)
        .acting_as(&f.owner)
        .json(json!({ "name": "" }))
        .await
        .assert_status(422)
        .assert_json_path("errors.name.0", "Please enter a workflow name.");
    app.post(&url)
        .acting_as(&f.owner)
        .json(json!({ "name": "a".repeat(256) }))
        .await
        .assert_status(422)
        .assert_invalid(&["name"]);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_update_workflow_nodes_and_edges(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let workflow = workflow_for(&f).await?;

    app.patch(format!("/server/{}/workflows/{}", f.server.id, workflow.id))
        .acting_as(&f.owner)
        .json(json!({
            "nodes": [{ "id": "trigger-1", "type": "trigger", "kind": "schedule", "config": { "interval": "10" } }],
            "edges": [],
        }))
        .await
        .assert_redirect()
        .assert_session_has("success", "Workflow saved.");

    let fresh = Workflow::find_or_fail(workflow.id).await?;
    assert_eq!(fresh.nodes.as_array().map(Vec::len), Some(1));
    assert_eq!(fresh.nodes[0]["kind"], "schedule");
    assert_eq!(fresh.nodes[0]["config"]["interval"], "10");
    assert_eq!(fresh.name, workflow.name);

    Ok(())
}

#[laravel::test]
async fn server_owner_can_toggle_workflow_enabled_state(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let workflow = workflow_for(&f).await?;

    app.patch(format!("/server/{}/workflows/{}", f.server.id, workflow.id))
        .acting_as(&f.owner)
        .json(json!({ "enabled": false, "name": "Renamed" }))
        .await
        .assert_redirect();

    let fresh = Workflow::find_or_fail(workflow.id).await?;
    assert!(!fresh.enabled);
    assert_eq!(fresh.name, "Renamed");

    Ok(())
}

#[laravel::test]
async fn workflow_updates_are_validated(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let workflow = workflow_for(&f).await?;
    let url = format!("/server/{}/workflows/{}", f.server.id, workflow.id);
    let node = |kind: &str, kind_type: &str, value: &str| json!({ "id": "n", "type": kind_type, "kind": kind, "config": { "a": value } });

    for (body, field) in [
        (json!({ "nodes": [node("x", "loop", "1")] }), "nodes.0.type"),
        (json!({ "nodes": [{ "id": "n", "type": "action" }] }), "nodes.0.kind"),
        (
            json!({ "nodes": [node("x", "action", &"v".repeat(5001))] }),
            "nodes.0.config.a",
        ),
        (
            json!({ "nodes": (0..101).map(|_| node("x", "action", "1")).collect::<Vec<_>>() }),
            "nodes",
        ),
        (
            json!({ "edges": (0..201).map(|i| json!({ "id": i })).collect::<Vec<_>>() }),
            "edges",
        ),
        (json!({ "name": "a".repeat(256) }), "name"),
    ] {
        app.patch(&url)
            .acting_as(&f.owner)
            .json(body)
            .await
            .assert_status(422)
            .assert_invalid(&[field]);
    }
    app.patch(&url)
        .acting_as(&f.owner)
        .json(json!({ "nodes": [node("x", "loop", "1")] }))
        .await
        .assert_json(json!({ "message": "Invalid node type.", "errors": { "nodes.0.type": ["Invalid node type."] } }));

    Ok(())
}

#[laravel::test]
async fn server_owner_can_delete_a_workflow(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let workflow = workflow_for(&f).await?;

    app.delete(format!("/server/{}/workflows/{}", f.server.id, workflow.id))
        .acting_as(&f.owner)
        .await
        .assert_redirect()
        .assert_session_has("success", "Workflow deleted.");
    assert!(Workflow::find(workflow.id).await?.is_none());

    app.delete(format!("/server/{}/workflows/{}", f.server.id, workflow.id))
        .acting_as(&f.owner)
        .await
        .assert_status(404);

    Ok(())
}

#[laravel::test]
async fn workflows_of_other_servers_cannot_be_changed(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let other = Workflow::factory().create().await?;
    let url = format!("/server/{}/workflows/{}", f.server.id, other.id);

    app.patch(&url)
        .acting_as(&f.owner)
        .json(json!({ "enabled": false }))
        .await
        .assert_status(422);
    app.delete(&url).acting_as(&f.owner).await.assert_status(422);
    assert!(Workflow::find_or_fail(other.id).await?.enabled);

    Ok(())
}

#[laravel::test]
async fn other_users_cannot_access_workflows(app: Application) -> laravel::Result<()> {
    let f = fixture().await?;
    let stranger = app::testing::user().await?;

    app.get(format!("/server/{}/workflows", f.server.id))
        .acting_as(&stranger)
        .await
        .assert_status(403);

    Ok(())
}
