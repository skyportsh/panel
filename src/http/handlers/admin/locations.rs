//! `/admin/locations` (`LocationsController`).

use laravel::db::{self, col};
use laravel::inertia::{self, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{Rule, Rules, ValidatesRequest};
use serde_json::{Value, json};

use super::{RecordTab, back_with_error, counted, record_tab, search_term, success, success_leaving};
use crate::models::{Location, Node, Server, ServerTransfer};
use crate::routes::path;
use crate::support::time::iso8601_opt;

#[laravel::query]
pub struct LocationFilters {
    search: Option<String>,
}

pub async fn index(Query(filters): Query<LocationFilters>) -> laravel::Result<Response> {
    let search = search_term(filters.search.as_ref());

    let locations = Location::query()
        .with_count(Location::nodes)
        .filter(search.map(|term| Location::name.contains(term) | Location::country.contains(term)))
        .order_by(Location::updated_at.desc())
        .order_by(Location::id.desc())
        .paginate(10)
        .await?
        .with_query_string()
        .map(|location: Location| -> Value {
            json!({
                "id": location.id,
                "name": location.name,
                "country": location.country,
                "nodes_count": location.nodes.count(),
                "created_at": iso8601_opt(location.created_at.as_ref()),
                "updated_at": iso8601_opt(location.updated_at.as_ref()),
            })
        });

    Ok(inertia::render(
        "admin/locations",
        props! {
            locations => locations,
            filters => json!({ "search": filters.search.clone().unwrap_or_default() }),
        },
    )
    .into_response())
}

const LOCATION_TABS: [&str; 4] = ["overview", "settings", "nodes", "danger"];

/// A location's page: its details and the nodes in it, with how many servers each runs.
pub async fn show(location: Location, Query(query): Query<RecordTab>) -> laravel::Result<Response> {
    let nodes = Node::query()
        .filter(Node::location_id.eq(location.id))
        .order_by(Node::name.asc())
        .get()
        .await?;
    let node_ids: Vec<i64> = nodes.iter().map(|node| node.id).collect();
    let servers = Server::query().filter(Server::node_id.is_in(node_ids)).get().await?;
    let nodes: Vec<Value> = nodes
        .iter()
        .map(|node| {
            let hosted = servers.iter().filter(|server| server.node_id == node.id);
            json!({
                "id": node.id,
                "name": node.name,
                "fqdn": node.fqdn,
                "maintenance_mode": node.maintenance_mode,
                "memory_mib": node.memory_mib,
                "disk_mib": node.disk_mib,
                "servers_count": hosted.clone().count(),
                "memory_allocated_mib": hosted.map(|server| server.memory_mib).sum::<i64>(),
            })
        })
        .collect();

    Ok(inertia::render(
        "admin/locations/show",
        props! {
            location => json!({
                "id": location.id,
                "name": location.name,
                "country": location.country,
                "nodes_count": nodes.len(),
                "servers_count": servers.len(),
                "created_at": iso8601_opt(location.created_at.as_ref()),
                "updated_at": iso8601_opt(location.updated_at.as_ref()),
            }),
            nodes => nodes,
            tab => record_tab(query.tab.as_deref(), &LOCATION_TABS),
        },
    )
    .into_response())
}

#[laravel::input(fills = Location)]
#[validate(authenticated)]
pub struct StoreLocation {
    #[validate(
        required.message("Please enter a location name."),
        max_length(255),
        unique(Location::name).message("That location name is already in use.")
    )]
    name: String,
    #[validate(required.message("Please choose a country."), max_length(255))]
    country: String,
}

pub async fn store(Valid(input): Valid<StoreLocation>) -> laravel::Result<Redirect> {
    create!(Location { ..input }).await?;

    Ok(success("Location created."))
}

#[laravel::input(fills = Location)]
pub struct UpdateLocation {
    #[validate(required.message("Please enter a location name."), max_length(255))]
    name: String,
    #[validate(required.message("Please choose a country."), max_length(255))]
    country: String,
}

impl ValidatesRequest for UpdateLocation {
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        request.authenticated().await
    }

    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let location: Location = request.model("location").await?;

        Ok(rules.field(
            "name",
            [Rule::unique(Location::name)
                .ignore(location.id)
                .message("That location name is already in use.")],
        ))
    }
}

pub async fn update(mut location: Location, Valid(input): Valid<UpdateLocation>) -> laravel::Result<Redirect> {
    update!(location { ..input }).await?;

    Ok(success("Location updated."))
}

/// Deletes the location unless one of its nodes still has active servers or transfers.
pub async fn destroy(location: Location, request: Request) -> laravel::Result<Redirect> {
    if !delete_unused(&[location.id]).await? {
        return Ok(back_with_error(
            "location",
            "Cannot delete a location that still has nodes with active servers or transfers.",
        ));
    }

    Ok(success_leaving(
        &request,
        &path("admin.locations.show", &[&location.id]),
        &path("admin.locations.index", &[]),
        "Location deleted.",
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct BulkDestroyLocations {
    #[validate(required, each(exists(Location::id)))]
    ids: Vec<i64>,
}

pub async fn bulk_destroy(Valid(input): Valid<BulkDestroyLocations>) -> laravel::Result<Redirect> {
    let mut ids = input.ids;
    ids.sort_unstable();
    ids.dedup();

    if !delete_unused(&ids).await? {
        return Ok(back_with_error(
            "location",
            "Cannot delete locations that still have nodes with active servers or transfers.",
        ));
    }

    Ok(success(format!(
        "{} deleted.",
        counted(ids.len(), "location", "locations")
    )))
}

/// Deletes the locations in one transaction that locks them and their nodes, or none of them
/// when a node in any of them still has servers or active transfers. Returns whether they were
/// deleted.
pub async fn delete_unused(ids: &[i64]) -> laravel::Result<bool> {
    if ids.is_empty() {
        return Ok(true);
    }

    db::transaction(async |_tx| {
        db::default_connection()?
            .table("locations")
            .filter(col("id").is_in(ids))
            .order_by(col("id").asc())
            .select(["id"])
            .lock_for_update()
            .get::<(i64,)>()
            .await?;

        let node_ids: Vec<i64> = db::default_connection()?
            .table("nodes")
            .filter(col("location_id").is_in(ids))
            .order_by(col("id").asc())
            .select(["id"])
            .lock_for_update()
            .get::<(i64,)>()
            .await?
            .into_iter()
            .map(|(id,)| id)
            .collect();

        if !node_ids.is_empty() {
            let has_servers = Server::query()
                .filter(Server::node_id.is_in(&node_ids))
                .exists()
                .await?;
            if has_servers {
                return Ok(false);
            }

            let has_active_transfers = ServerTransfer::query()
                .filter(ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES))
                .filter(
                    ServerTransfer::source_node_id.is_in(&node_ids) | ServerTransfer::target_node_id.is_in(&node_ids),
                )
                .exists()
                .await?;
            if has_active_transfers {
                return Ok(false);
            }
        }

        Location::query().filter(Location::id.is_in(ids)).delete().await?;

        Ok(true)
    })
    .await
}
