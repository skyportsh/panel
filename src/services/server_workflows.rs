//! A server's automation workflows. The PHP panel keeps this logic in its workflow controllers
//! (`ServerWorkflowsController`, `Api\V1\Client\ServerWorkflowController`): only the server's
//! owner and administrators manage them, which the callers check.

use laravel::model::{create, update};
use serde_json::{Value, json};

use crate::models::{Server, Workflow};

pub const OWNER_ONLY: &str = "Only the server owner or an administrator can manage workflows.";

/// The fields of an update; `None` keeps the stored value (PHP's `sometimes` rules).
#[derive(Default)]
pub struct WorkflowChanges {
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub nodes: Option<Value>,
    pub edges: Option<Value>,
}

/// An enabled workflow with no nodes or edges.
pub async fn create(server: &Server, name: &str) -> laravel::Result<Workflow> {
    create!(Workflow {
        server_id: server.id,
        name: name,
        enabled: true,
        nodes: json!([]),
        edges: json!([]),
    })
    .await
}

/// Applies `changes` and returns the stored workflow.
pub async fn update(server: &Server, mut workflow: Workflow, changes: WorkflowChanges) -> laravel::Result<Workflow> {
    if workflow.server_id != server.id {
        return Err(laravel::abort(422));
    }
    let name = changes.name.unwrap_or_else(|| workflow.name.clone());
    let enabled = changes.enabled.unwrap_or(workflow.enabled);
    let nodes = changes.nodes.unwrap_or_else(|| workflow.nodes.clone());
    let edges = changes.edges.unwrap_or_else(|| workflow.edges.clone());
    update!(workflow {
        name: name,
        enabled: enabled,
        nodes: nodes,
        edges: edges
    })
    .await?;

    Ok(Workflow::find(workflow.id).await?.unwrap_or(workflow))
}

/// Deletes one of the server's workflows.
pub async fn delete(server: &Server, workflow: Workflow) -> laravel::Result<()> {
    if workflow.server_id != server.id {
        return Err(laravel::abort(422));
    }
    workflow.delete().await
}
