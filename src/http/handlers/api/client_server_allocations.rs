//! The Client API's server allocations (the PHP panel's `Api\V1\Client\ServerAllocationController`),
//! over `services::server_allocations`.

use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::{Map, json};

use super::resource;
use super::server_access::{authorize_form_permission, authorize_server_access};
use super::server_resources::allocation_attributes;
use super::support::{collection_response, empty_response, not_found};
use crate::models::{Allocation, Server};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::app_settings;
use crate::services::server_allocations::{self, PrimaryChange};
use crate::services::server_configuration::allocations_for;

pub const NOT_FOUND: &str = "The requested allocation could not be found.";

/// `GET /api/v1/client/servers/{server}/networking/allocations`: primary first, then by port,
/// with `allocations_enabled` and `allocation_limit` (the server's, else the global one) in `meta`.
pub async fn index(auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "allocation.read").await?;

    let allocations = allocations_for(&server).await?;
    let settings = app_settings::current().await?;
    let mut meta = Map::new();
    meta.insert("allocations_enabled".into(), json!(settings.allocations_enabled()));
    meta.insert(
        "allocation_limit".into(),
        json!(server.allocation_limit.unwrap_or_else(|| settings.allocations_limit())),
    );

    Ok(collection_response(
        allocations,
        "allocation",
        |allocation| allocation_attributes(allocation, Some(Some(allocation.id) == server.allocation_id)),
        Some(meta),
    ))
}

/// `POST /api/v1/client/servers/{server}/networking/allocations`: claims a free allocation on the
/// server's node.
pub async fn store(auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "allocation.create").await?;

    let allocation = server_allocations::claim(&server).await?;

    Ok(resource(
        "allocation",
        allocation_attributes(&allocation, Some(false)),
        StatusCode::CREATED,
        None,
    ))
}

/// `UpdateServerPrimaryAllocationRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct UpdatePrimary {
    #[validate(
        required.message("Please select an allocation."),
        exists(Allocation::id).message("The selected allocation is invalid.")
    )]
    allocation_id: i64,
}

/// `PATCH /api/v1/client/servers/{server}/networking/allocations/primary`: makes one of the
/// server's allocations its primary; `meta` says whether skyportd took it and whether anything
/// changed.
pub async fn update_primary(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form_permission(&auth, &server, "allocation.update").await?;
    let input: UpdatePrimary = request.validate().await?;
    authorize_server_access(&auth, &server, "allocation.update").await?;

    let held = match server.allocation_id {
        Some(primary) => Allocation::server_id.eq(server.id) | Allocation::id.eq(primary),
        None => Allocation::server_id.eq(server.id),
    };
    let owns = Allocation::query()
        .filter(Allocation::id.eq(input.allocation_id) & Allocation::node_id.eq(server.node_id) & held)
        .exists()
        .await?;
    if !owns {
        return Err(not_found(NOT_FOUND));
    }

    let (synced, unchanged) = match server_allocations::set_primary(&server, input.allocation_id).await? {
        PrimaryChange::Unchanged => (true, true),
        PrimaryChange::Updated { synced } => (synced, false),
    };
    let fresh = Server::find_or_fail(server.id).await?;
    let primary = match fresh.allocation_id {
        Some(id) => Allocation::find(id).await?,
        None => None,
    }
    .ok_or_else(|| laravel::abort(404))?;

    Ok(resource(
        "allocation",
        allocation_attributes(&primary, Some(true)),
        StatusCode::OK,
        Some(json!({ "daemon_synced": synced, "unchanged": unchanged })),
    ))
}

/// `DELETE /api/v1/client/servers/{server}/networking/allocations/{allocation}`: gives an extra
/// allocation back to the node.
pub async fn destroy(
    auth: ApiAuth,
    server: Server,
    Params((_, allocation)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let allocation = Allocation::find(allocation).await?.ok_or_else(|| laravel::abort(404))?;
    authorize_server_access(&auth, &server, "allocation.delete").await?;
    if allocation.node_id != server.node_id || allocation.server_id != Some(server.id) {
        return Err(not_found(NOT_FOUND));
    }

    server_allocations::release(&server, allocation.id).await?;

    Ok(empty_response())
}
