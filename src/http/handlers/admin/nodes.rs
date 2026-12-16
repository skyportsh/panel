//! `/admin/nodes` (`NodesController`): nodes, their enrollment tokens and their allocations, which
//! go through `services::node_allocation` (PHP's `NodeAllocationService`).

use laravel::db::{self, col};
use laravel::inertia::{self, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::SignedDuration;
use laravel::validation::{Rule, Rules, ValidatesRequest};
use serde_json::{Value, json};

use super::{ValidNodeFqdn, back_with_error, counted, search_term, success, success_leaving};
use crate::daemon;
use crate::models::{Allocation, Location, Node, Server, ServerTransfer};
use crate::routes::path;
use crate::services::node_allocation::{self, NewAllocations};
use crate::services::{node_capacity, node_configuration};
use crate::support::time::{iso8601, iso8601_opt};

#[laravel::query]
pub struct NodeFilters {
    search: Option<String>,
}

pub async fn index(Query(filters): Query<NodeFilters>) -> laravel::Result<Response> {
    let search = search_term(filters.search.as_ref());

    let nodes = Node::query()
        .with(Node::location)
        .with(
            Node::allocations
                .with(Allocation::server.with(Server::user).with(Server::cargo))
                .with(Allocation::assigned_server.with(Server::user).with(Server::cargo)),
        )
        .filter(search.map(|term| {
            Node::name.contains(term)
                | Node::fqdn.contains(term)
                | Node::location.exists_where(Location::name.contains(term) | Location::country.contains(term))
        }))
        .order_by(Node::updated_at.desc())
        .order_by(Node::id.desc())
        .paginate(10)
        .await?
        .with_query_string()
        .map(|node: Node| -> Value { resource(&node) });

    let locations: Vec<Value> = Location::query()
        .order_by(Location::name.asc())
        .get()
        .await?
        .iter()
        .map(|location| json!({ "id": location.id, "name": location.name, "country": location.country }))
        .collect();

    Ok(inertia::render(
        "admin/nodes",
        props! {
            nodes => nodes,
            locations => locations,
            filters => json!({ "search": filters.search.clone().unwrap_or_default() }),
        },
    )
    .into_response())
}

/// `Node::connectionStatus`: `draft` and `configured` as they are, otherwise `online` when the
/// daemon checked in within two minutes.
pub fn connection_status(node: &Node) -> &'static str {
    match node.status.as_str() {
        "draft" => "draft",
        "configured" => "configured",
        _ => {
            let cutoff = laravel::now().timestamp() - SignedDuration::from_mins(2);
            if node.last_seen_at.is_some_and(|seen| seen > cutoff) {
                "online"
            } else {
                "offline"
            }
        }
    }
}

fn resource(node: &Node) -> Value {
    let mut allocations: Vec<&Allocation> = node.allocations.iter().collect();
    allocations.sort_by_key(|allocation| allocation.port);
    let allocations: Vec<Value> = allocations
        .into_iter()
        .map(|allocation| {
            let primary_server = allocation.server.as_ref();
            let assigned_server = primary_server.or(allocation.assigned_server.as_ref());
            let server = assigned_server.map(|server| {
                json!({
                    "id": server.id,
                    "name": server.name,
                    "status": server.status,
                    "suspended": server.suspended_at.is_some(),
                    "memory_mib": server.memory_mib,
                    "disk_mib": server.disk_mib,
                    "cpu_limit": server.cpu_limit,
                    "is_primary": primary_server.is_some(),
                    "owner": (server.user.id > 0).then(|| json!({
                        "id": server.user.id,
                        "name": server.user.name,
                        "email": server.user.email,
                    })),
                    "cargo": (server.cargo.id > 0).then(|| json!({
                        "id": server.cargo.id,
                        "name": server.cargo.name,
                    })),
                })
            });
            json!({
                "bind_ip": allocation.bind_ip,
                "id": allocation.id,
                "ip_alias": allocation.ip_alias,
                "is_assigned": assigned_server.is_some() || allocation.server_id.is_some(),
                "port": allocation.port,
                "server": server,
            })
        })
        .collect();
    let location = &*node.location;

    json!({
        "connection_status": connection_status(node),
        "created_at": iso8601_opt(node.created_at.as_ref()),
        "daemon_port": node.daemon_port,
        "daemon_uuid": node.daemon_uuid,
        "daemon_version": node.daemon_version,
        "enrolled_at": iso8601_opt(node.enrolled_at.as_ref()),
        "fqdn": node.fqdn,
        "id": node.id,
        "last_seen_at": iso8601_opt(node.last_seen_at.as_ref()),
        "location": { "country": location.country, "id": location.id, "name": location.name },
        "allocations": allocations,
        "name": node.name,
        "sftp_port": node.sftp_port,
        "status": node.status,
        "updated_at": iso8601_opt(node.updated_at.as_ref()),
        "use_ssl": node.use_ssl,
        "description": node.description,
        "memory_mib": node.memory_mib,
        "memory_overallocate": node.memory_overallocate,
        "disk_mib": node.disk_mib,
        "disk_overallocate": node.disk_overallocate,
        "maintenance_mode": node.maintenance_mode,
    })
}

/// The tabs of a node's record page.
const NODE_TABS: [&str; 6] = [
    "overview",
    "settings",
    "allocations",
    "configuration",
    "servers",
    "danger",
];

/// `GET /admin/nodes/{node}`: the node's record page, with its servers, what they're given against
/// the node's limits, and the host facts from its last heartbeat.
pub async fn show(node: Node, Query(query): Query<super::RecordTab>) -> laravel::Result<Response> {
    let node = Node::query()
        .with(Node::location)
        .with(
            Node::allocations
                .with(Allocation::server.with(Server::user).with(Server::cargo))
                .with(Allocation::assigned_server.with(Server::user).with(Server::cargo)),
        )
        .filter(Node::id.eq(node.id))
        .first_or_fail()
        .await?;
    let servers = Server::query()
        .with(Server::user)
        .filter(Server::node_id.eq(node.id))
        .order_by(Server::id.asc())
        .get()
        .await?;
    let (memory_used, disk_used) = servers.iter().fold((0, 0), |(memory, disk), server| {
        (memory + server.memory_mib, disk + server.disk_mib)
    });
    let server_rows: Vec<Value> = servers
        .iter()
        .map(|server| {
            json!({
                "id": server.id,
                "name": server.name,
                "status": server.status,
                "memory_mib": server.memory_mib,
                "disk_mib": server.disk_mib,
                "cpu_limit": server.cpu_limit,
                "owner": { "id": server.user.id, "name": server.user.name, "email": server.user.email },
            })
        })
        .collect();
    let locations: Vec<Value> = Location::query()
        .order_by(Location::name.asc())
        .get()
        .await?
        .iter()
        .map(|location| json!({ "id": location.id, "name": location.name, "country": location.country }))
        .collect();

    let mut payload = resource(&node);
    payload["system_info"] = node.system_info.clone().unwrap_or(Value::Null);

    Ok(inertia::render(
        "admin/nodes/show",
        props! {
            node => payload,
            servers => server_rows,
            usage => json!({
                "memory_mib": memory_used,
                "memory_ceiling": node_capacity::ceiling(node.memory_mib, node.memory_overallocate),
                "disk_mib": disk_used,
                "disk_ceiling": node_capacity::ceiling(node.disk_mib, node.disk_overallocate),
            }),
            locations => locations,
            tab => super::record_tab(query.tab.as_deref(), &NODE_TABS),
        },
    )
    .into_response())
}

/// `StoreNodeRequest`.
#[laravel::input]
#[validate(authenticated)]
pub struct StoreNode {
    #[validate(
        required.message("Please enter a node name."),
        max_length(255),
        unique(Node::name).message("The name has already been taken.")
    )]
    name: String,
    #[validate(
        required.message("Please choose a location."),
        exists(Location::id).message("Please choose a valid location.")
    )]
    location_id: i64,
    #[validate(
        required.message("Please enter the node FQDN."),
        max_length(253),
        ValidNodeFqdn,
        unique(Node::fqdn).message("That FQDN is already in use.")
    )]
    fqdn: String,
    #[validate(
        required,
        min_value(1).message("The daemon port must be between 1 and 65535."),
        max_value(65535).message("The daemon port must be between 1 and 65535.")
    )]
    daemon_port: i64,
    #[validate(
        required,
        min_value(1).message("The SFTP port must be between 1 and 65535."),
        max_value(65535).message("The SFTP port must be between 1 and 65535.")
    )]
    sftp_port: i64,
    use_ssl: Option<bool>,
}

pub async fn store(Valid(input): Valid<StoreNode>) -> laravel::Result<Redirect> {
    create!(Node {
        name: input.name,
        location_id: input.location_id,
        fqdn: input.fqdn,
        daemon_port: input.daemon_port,
        sftp_port: input.sftp_port,
        use_ssl: input.use_ssl.unwrap_or(false),
    })
    .await?;

    Ok(success("Node created."))
}

/// `UpdateNodeRequest`: the store request, where the node's own name and FQDN aren't clashes.
#[laravel::input]
pub struct UpdateNode {
    #[validate(required.message("Please enter a node name."), max_length(255))]
    name: String,
    #[validate(
        required.message("Please choose a location."),
        exists(Location::id).message("Please choose a valid location.")
    )]
    location_id: i64,
    #[validate(required.message("Please enter the node FQDN."), max_length(253), ValidNodeFqdn)]
    fqdn: String,
    #[validate(
        required,
        min_value(1).message("The daemon port must be between 1 and 65535."),
        max_value(65535).message("The daemon port must be between 1 and 65535.")
    )]
    daemon_port: i64,
    #[validate(
        required,
        min_value(1).message("The SFTP port must be between 1 and 65535."),
        max_value(65535).message("The SFTP port must be between 1 and 65535.")
    )]
    sftp_port: i64,
    use_ssl: Option<bool>,
    #[validate(max_length(1000))]
    description: Option<String>,
    #[validate(min_value(0).message("The memory limit must be 0 (unlimited) or more."))]
    memory_mib: Option<i64>,
    #[validate(
        min_value(0).message("Memory overallocation must be between 0 and 1000%."),
        max_value(1000).message("Memory overallocation must be between 0 and 1000%.")
    )]
    memory_overallocate: Option<i64>,
    #[validate(min_value(0).message("The disk limit must be 0 (unlimited) or more."))]
    disk_mib: Option<i64>,
    #[validate(
        min_value(0).message("Disk overallocation must be between 0 and 1000%."),
        max_value(1000).message("Disk overallocation must be between 0 and 1000%.")
    )]
    disk_overallocate: Option<i64>,
    maintenance_mode: Option<bool>,
}

impl ValidatesRequest for UpdateNode {
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        request.authenticated().await
    }

    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let node: Node = request.model("node").await?;

        Ok(rules
            .field(
                "name",
                [Rule::unique(Node::name)
                    .ignore(node.id)
                    .message("The name has already been taken.")],
            )
            .field(
                "fqdn",
                [Rule::unique(Node::fqdn)
                    .ignore(node.id)
                    .message("That FQDN is already in use.")],
            ))
    }
}

/// Saves the node, then sends its new settings to its daemon at the old address.
pub async fn update(mut node: Node, Valid(input): Valid<UpdateNode>) -> laravel::Result<Redirect> {
    let target = node.clone();
    update!(node {
        name: input.name,
        location_id: input.location_id,
        fqdn: input.fqdn,
        daemon_port: input.daemon_port,
        sftp_port: input.sftp_port,
        use_ssl: input.use_ssl.unwrap_or(false),
        description: input
            .description
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty()),
        memory_mib: input.memory_mib.unwrap_or(target.memory_mib),
        memory_overallocate: input.memory_overallocate.unwrap_or(target.memory_overallocate),
        disk_mib: input.disk_mib.unwrap_or(target.disk_mib),
        disk_overallocate: input.disk_overallocate.unwrap_or(target.disk_overallocate),
        maintenance_mode: input.maintenance_mode.unwrap_or(target.maintenance_mode),
    })
    .await?;
    let node = Node::find_or_fail(node.id).await?;
    let configuration = node_configuration::configuration_payload(&node).await?;
    if daemon::admin::push_node_configuration(&target, configuration).await {
        return Ok(success("Node updated. skyportd applied the new configuration."));
    }

    Ok(success("Node updated.").with(
        "warning",
        "skyportd could not be updated automatically. This node will need to be reconfigured.",
    ))
}

/// Issues an enrollment token for skyportd's `configure` command.
pub async fn configure_token(mut node: Node) -> laravel::Result<Json<Value>> {
    let issued = node_configuration::issue(&mut node).await?;

    Ok(Json(json!({
        "expires_at": iso8601(&issued.expires_at),
        "status": "configured",
        "token": issued.token,
    })))
}

pub async fn destroy(node: Node, request: Request) -> laravel::Result<Redirect> {
    if !delete_unused(&[node.id]).await? {
        return Ok(back_with_error(
            "node",
            "Cannot delete a node that still has active servers or transfers.",
        ));
    }

    Ok(success_leaving(
        &request,
        &path("admin.nodes.show", &[&node.id]),
        &path("admin.nodes.index", &[]),
        "Node deleted.",
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct BulkDestroyNodes {
    #[validate(required, each(exists(Node::id)))]
    ids: Vec<i64>,
}

pub async fn bulk_destroy(Valid(input): Valid<BulkDestroyNodes>) -> laravel::Result<Redirect> {
    let mut ids = input.ids;
    ids.sort_unstable();
    ids.dedup();

    if !delete_unused(&ids).await? {
        return Ok(back_with_error(
            "node",
            "Cannot delete nodes that still have active servers or transfers.",
        ));
    }

    Ok(success(format!("{} deleted.", counted(ids.len(), "node", "nodes"))))
}

/// Deletes the nodes in one transaction that locks them, or none of them when one still has
/// servers or active transfers. Returns whether they were deleted.
pub async fn delete_unused(ids: &[i64]) -> laravel::Result<bool> {
    if ids.is_empty() {
        return Ok(true);
    }

    db::transaction(async |_tx| {
        db::default_connection()?
            .table("nodes")
            .filter(col("id").is_in(ids))
            .order_by(col("id").asc())
            .select(["id"])
            .lock_for_update()
            .get::<(i64,)>()
            .await?;

        let has_servers = Server::query().filter(Server::node_id.is_in(ids)).exists().await?;
        if has_servers {
            return Ok(false);
        }

        let has_active_transfers = ServerTransfer::query()
            .filter(ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES))
            .filter(ServerTransfer::source_node_id.is_in(ids) | ServerTransfer::target_node_id.is_in(ids))
            .exists()
            .await?;
        if has_active_transfers {
            return Ok(false);
        }

        Node::query().filter(Node::id.is_in(ids)).delete().await?;

        Ok(true)
    })
    .await
}

// ---------------------------------------------------------------- allocations

/// `StoreNodeAllocationRequest`. Its `after` checks (the ports the mode needs, their order and
/// the range limit) run in `node_allocation::create` once these rules pass.
#[laravel::input]
#[validate(authenticated)]
pub struct StoreAllocations {
    #[validate(required, one_of("single", "range"))]
    mode: String,
    #[validate(required, ip, max_length(255))]
    bind_ip: String,
    #[validate(max_length(255))]
    ip_alias: Option<String>,
    #[validate(min_value(1), max_value(65535))]
    port: Option<i64>,
    #[validate(min_value(1), max_value(65535))]
    start_port: Option<i64>,
    #[validate(min_value(1), max_value(65535))]
    end_port: Option<i64>,
}

/// Adds the allocations that don't exist yet (`NodeAllocationService::create`).
pub async fn store_allocations(node: Node, Valid(input): Valid<StoreAllocations>) -> laravel::Result<Redirect> {
    let allocations = node_allocation::create(
        &node,
        &NewAllocations {
            mode: input.mode,
            bind_ip: input.bind_ip,
            ip_alias: input.ip_alias,
            port: input.port,
            start_port: input.start_port,
            end_port: input.end_port,
        },
    )
    .await?;

    Ok(success(format!(
        "{} created.",
        counted(allocations.len(), "allocation", "allocations")
    )))
}

/// Deletes one of the node's allocations, unless a server uses it or a transfer reserved it
/// (`NodeAllocationService::delete`).
pub async fn destroy_allocation(node: Node, allocation: Allocation) -> laravel::Result<Redirect> {
    node_allocation::delete(&node, &allocation).await?;

    Ok(success("Allocation deleted."))
}

#[laravel::input]
#[validate(authenticated)]
pub struct BulkDestroyAllocations {
    #[validate(required, each(exists(Allocation::id)))]
    ids: Vec<i64>,
}

/// Deletes the node's allocations among `ids`; none when one of them is in use
/// (`NodeAllocationService::bulkDelete`).
pub async fn bulk_destroy_allocations(
    node: Node,
    Valid(input): Valid<BulkDestroyAllocations>,
) -> laravel::Result<Redirect> {
    let deleted = node_allocation::bulk_delete(&node, &input.ids).await?;

    Ok(success(format!(
        "{} deleted.",
        counted(
            usize::try_from(deleted).unwrap_or(usize::MAX),
            "allocation",
            "allocations"
        )
    )))
}
