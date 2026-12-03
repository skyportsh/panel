//! The Client API's server workflows (the PHP panel's `Api\V1\Client\ServerWorkflowController`),
//! over `services::server_workflows`. Only the server's owner and administrators manage them.

use std::collections::BTreeMap;

use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::{Value, json};

use super::resource;
use super::resources::workflow_attributes;
use super::server_access::{authorize_form_owner_or_admin, authorize_server_owner_or_admin};
use super::support::{collection_response, empty_response, not_found, paginate_query};
use crate::models::{Server, Workflow};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::server_workflows::{self, OWNER_ONLY, WorkflowChanges};

pub const NOT_FOUND: &str = "The requested workflow could not be found.";

fn authorize(auth: &ApiAuth, server: &Server, permission: &str) -> laravel::Result<()> {
    authorize_server_owner_or_admin(auth, server, permission, Some(OWNER_ONLY))
}

/// The `{workflow}` of the route: a `404` when it doesn't exist.
async fn find(id: i64) -> laravel::Result<Workflow> {
    Workflow::find(id).await?.ok_or_else(|| laravel::abort(404))
}

fn ensure_owned(server: &Server, workflow: &Workflow) -> laravel::Result<()> {
    if workflow.server_id == server.id {
        Ok(())
    } else {
        Err(not_found(NOT_FOUND))
    }
}

/// `GET /api/v1/client/servers/{server}/workflows`: newest first.
pub async fn index(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize(&auth, &server, "workflow.read")?;

    let query = Workflow::query()
        .filter(Workflow::server_id.eq(server.id))
        .order_by(Workflow::id.desc());
    let page = paginate_query(query, &request).await?;

    Ok(collection_response(page, "workflow", workflow_attributes, None))
}

/// `StoreWorkflowRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct StoreWorkflow {
    #[validate(required.message("Please enter a workflow name."), max_length(255))]
    name: String,
}

/// `POST /api/v1/client/servers/{server}/workflows`: an empty workflow.
pub async fn store(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form_owner_or_admin(&auth, &server, "workflow.create")?;
    let input: StoreWorkflow = request.validate().await?;
    authorize(&auth, &server, "workflow.create")?;

    let workflow = server_workflows::create(&server, &input.name).await?;

    Ok(resource(
        "workflow",
        workflow_attributes(&workflow),
        StatusCode::CREATED,
        None,
    ))
}

/// `GET /api/v1/client/servers/{server}/workflows/{workflow}`.
pub async fn show(
    auth: ApiAuth,
    server: Server,
    Params((_, workflow)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let workflow = find(workflow).await?;
    authorize(&auth, &server, "workflow.read")?;
    ensure_owned(&server, &workflow)?;

    Ok(resource(
        "workflow",
        workflow_attributes(&workflow),
        StatusCode::OK,
        None,
    ))
}

/// A node of `UpdateWorkflowRequest`; only its validated keys are stored.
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

/// `UpdateWorkflowRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct UpdateWorkflow {
    #[validate(max_length(255))]
    name: Option<String>,
    enabled: Option<bool>,
    #[validate(max_items(100))]
    nodes: Option<Vec<WorkflowNode>>,
    #[validate(max_items(200))]
    edges: Option<Vec<Value>>,
}

/// `PATCH /api/v1/client/servers/{server}/workflows/{workflow}`: changes the given fields.
pub async fn update(
    auth: ApiAuth,
    server: Server,
    Params((_, workflow)): Params<(i64, i64)>,
    request: Request,
) -> laravel::Result<Response> {
    let workflow = find(workflow).await?;
    authorize_form_owner_or_admin(&auth, &server, "workflow.update")?;
    let input: UpdateWorkflow = request.validate().await?;
    authorize(&auth, &server, "workflow.update")?;
    ensure_owned(&server, &workflow)?;

    let nodes = input.nodes.map(|nodes| {
        Value::Array(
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
        )
    });
    let changes = WorkflowChanges {
        name: input.name,
        enabled: input.enabled,
        nodes,
        edges: input.edges.map(Value::Array),
    };
    let updated = server_workflows::update(&server, workflow, changes).await?;

    Ok(resource(
        "workflow",
        workflow_attributes(&updated),
        StatusCode::OK,
        None,
    ))
}

/// `DELETE /api/v1/client/servers/{server}/workflows/{workflow}`.
pub async fn destroy(
    auth: ApiAuth,
    server: Server,
    Params((_, workflow)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let workflow = find(workflow).await?;
    authorize(&auth, &server, "workflow.delete")?;
    ensure_owned(&server, &workflow)?;

    server_workflows::delete(&server, workflow).await?;

    Ok(empty_response())
}
