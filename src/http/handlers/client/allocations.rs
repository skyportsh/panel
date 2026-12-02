//! The allocations page: extra ports a server's users claim and release, and its primary
//! allocation (`ServerAllocationsController`).

use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::{Value, json};

use super::SYNC_WARNING;
use crate::authorize_server_request;
use crate::models::{Allocation, Server, User};
use crate::services::server_allocations::{self, PrimaryChange};
use crate::services::server_configuration::allocations_for;
use crate::services::{app_settings, server_access};

pub async fn index(user: Authenticated<User>, server: Server) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("allocation.read")).await?;

    let allocations: Vec<Value> = allocations_for(&server)
        .await?
        .into_iter()
        .map(|allocation| {
            json!({
                "id": allocation.id,
                "bind_ip": allocation.bind_ip,
                "port": allocation.port,
                "ip_alias": allocation.ip_alias,
                "is_primary": Some(allocation.id) == server.allocation_id,
            })
        })
        .collect();
    let settings = app_settings::current().await?;

    Ok(inertia::render(
        "server/networking/allocations",
        props! {
            allocations => &allocations,
            allocationsEnabled => settings.allocations_enabled(),
            allocationsLimit => server.allocation_limit.unwrap_or_else(|| settings.allocations_limit()),
            currentAllocationCount => allocations.len().saturating_sub(1),
            server => json!({
                "id": server.id,
                "name": server.name,
                "allocation_id": server.allocation_id,
                "status": server.status,
            }),
            usesGlobalLimit => server.allocation_limit.is_none(),
        },
    )
    .into_response())
}

pub async fn store(user: Authenticated<User>, server: Server) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("allocation.create")).await?;
    server_allocations::claim(&server).await?;

    Ok(Redirect::back().with("success", "Allocation added.").into_response())
}

#[laravel::input]
pub struct UpdatePrimary {
    #[validate(
        required.message("Please select an allocation."),
        exists(Allocation::id).message("The selected allocation is invalid.")
    )]
    allocation_id: i64,
}
authorize_server_request!(UpdatePrimary, permission = "allocation.update");

pub async fn update_primary(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<UpdatePrimary>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("allocation.update")).await?;

    Ok(
        match server_allocations::set_primary(&server, input.allocation_id).await? {
            PrimaryChange::Unchanged => Redirect::back().with("success", "Primary allocation unchanged."),
            PrimaryChange::Updated { synced: true } => Redirect::back().with(
                "success",
                "Primary allocation updated. skyportd saved the new server state.",
            ),
            PrimaryChange::Updated { synced: false } => Redirect::back()
                .with("success", "Primary allocation updated.")
                .with("warning", SYNC_WARNING),
        }
        .into_response(),
    )
}

pub async fn destroy(
    user: Authenticated<User>,
    server: Server,
    Params((_, allocation)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    Allocation::find(allocation).await?.ok_or_else(|| laravel::abort(404))?;
    server_access::authorize(&user, &server, Some("allocation.delete")).await?;
    server_allocations::release(&server, allocation).await?;

    Ok(Redirect::back().with("success", "Allocation released.").into_response())
}
