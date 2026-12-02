//! The workflow editor page and its workflows (`ServerWorkflowsController`). Only the server's
//! owner and administrators may manage workflows.

use std::collections::BTreeMap;

use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::{Value, json};

use super::server_summary;
use crate::authorize_server_request;
use crate::models::{Server, User, Workflow};
use crate::services::server_access;
use crate::support::time::iso8601;

pub const OWNER_ONLY: &str = "Only the server owner or an administrator can manage workflows.";

pub async fn index(user: Authenticated<User>, server: Server) -> laravel::Result<Response> {
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;

    let workflows: Vec<Value> = Workflow::query()
        .filter(Workflow::server_id.eq(server.id))
        .order_by(Workflow::updated_at.desc())
        .order_by(Workflow::id.desc())
        .get()
        .await?
        .into_iter()
        .map(|workflow| {
            json!({
                "id": workflow.id,
                "name": workflow.name,
                "enabled": workflow.enabled,
                "nodes": workflow.nodes,
                "edges": workflow.edges,
                "updated_at": workflow.updated_at.as_ref().map(iso8601),
            })
        })
        .collect();

    Ok(inertia::render(
        "server/workflows",
        props! { server => server_summary(&server), workflows => workflows },
    )
    .into_response())
}

#[laravel::input]
pub struct StoreWorkflow {
    #[validate(required.message("Please enter a workflow name."), max_length(255))]
    name: String,
}
authorize_server_request!(StoreWorkflow, owner_or_admin);

pub async fn store(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<StoreWorkflow>,
) -> laravel::Result<Response> {
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;

    create!(Workflow {
        server_id: server.id,
        name: input.name,
        enabled: true,
        nodes: json!([]),
        edges: json!([]),
    })
    .await?;

    Ok(Redirect::back().with("success", "Workflow created.").into_response())
}

#[laravel::input]
pub struct WorkflowNode {
    #[validate(required, max_length(100))]
    id: String,
    #[validate(required, one_of("trigger", "condition", "action").message("Invalid node type."))]
    r#type: String,
    #[validate(required.message("Each node must have a kind."), max_length(100))]
    kind: String,
    #[validate(each(max_length(5000).message("Node config values are too large.")))]
    config: Option<BTreeMap<String, String>>,
}

#[laravel::input]
pub struct UpdateWorkflow {
    #[validate(max_length(255))]
    name: Option<String>,
    enabled: Option<bool>,
    #[validate(max_items(100))]
    nodes: Option<Vec<WorkflowNode>>,
    #[validate(max_items(200))]
    edges: Option<Vec<Value>>,
}
authorize_server_request!(UpdateWorkflow, owner_or_admin);

/// The workflow of the route, which must belong to `server` (`422` otherwise, as in PHP).
async fn server_workflow(server: &Server, workflow: i64) -> laravel::Result<Workflow> {
    let workflow = Workflow::find(workflow).await?.ok_or_else(|| laravel::abort(404))?;
    if workflow.server_id != server.id {
        return Err(laravel::abort(422));
    }

    Ok(workflow)
}

pub async fn update(
    user: Authenticated<User>,
    server: Server,
    Params((_, workflow)): Params<(i64, i64)>,
    Valid(input): Valid<UpdateWorkflow>,
) -> laravel::Result<Response> {
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;
    let mut workflow = server_workflow(&server, workflow).await?;

    let name = input.name.unwrap_or_else(|| workflow.name.clone());
    let enabled = input.enabled.unwrap_or(workflow.enabled);
    let nodes = match input.nodes {
        Some(nodes) => Value::Array(
            nodes
                .into_iter()
                .map(|node| {
                    let mut value = json!({ "id": node.id, "type": node.r#type, "kind": node.kind });
                    if let Some(config) = node.config {
                        value["config"] = json!(config);
                    }
                    value
                })
                .collect(),
        ),
        None => workflow.nodes.clone(),
    };
    let edges = input.edges.map_or_else(|| workflow.edges.clone(), Value::Array);
    update!(workflow {
        name: name,
        enabled: enabled,
        nodes: nodes,
        edges: edges
    })
    .await?;

    Ok(Redirect::back().with("success", "Workflow saved.").into_response())
}

pub async fn destroy(
    user: Authenticated<User>,
    server: Server,
    Params((_, workflow)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;
    server_workflow(&server, workflow).await?.delete().await?;

    Ok(Redirect::back().with("success", "Workflow deleted.").into_response())
}
