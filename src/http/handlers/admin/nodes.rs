//! `/admin/nodes` (`NodesController` and `NodeAllocationService`): nodes, their enrollment
//! tokens and their allocations.

use laravel::inertia::{self, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::SignedDuration;
use laravel::validation::{InvalidInput, Rule, Rules, ValidatesRequest};
use serde_json::{Value, json};

use super::{ValidNodeFqdn, counted, search_term, success};
use crate::daemon;
use crate::models::{Allocation, Location, Node, Server, ServerTransfer};
use crate::services::node_configuration;
use crate::support::time::{iso8601, iso8601_opt};

/// The most ports one allocation request may add (`api.limits.max_allocation_range`).
pub const MAX_ALLOCATION_RANGE: i64 = 1000;

#[laravel::query]
pub struct NodeFilters {
    search: Option<String>,
}

pub async fn index(Query(filters): Query<NodeFilters>) -> laravel::Result<Response> {
    let search = search_term(filters.search.as_ref());

    let nodes = Node::query()
        .with(Node::location)
        .with(Node::allocations.with(Allocation::server))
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
            json!({
                "bind_ip": allocation.bind_ip,
                "id": allocation.id,
                "ip_alias": allocation.ip_alias,
                "is_assigned": allocation.server.is_some() || allocation.server_id.is_some(),
                "port": allocation.port,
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
    })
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
    })
    .await?;
    let node = Node::find_or_fail(node.id).await?;
    let location = Location::find_or_fail(node.location_id).await?;

    let configuration = node_configuration::configuration_payload(&node, &location);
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

pub async fn destroy(node: Node) -> laravel::Result<Redirect> {
    node.delete().await?;

    Ok(success("Node deleted."))
}

#[laravel::input]
#[validate(authenticated)]
pub struct BulkDestroyNodes {
    #[validate(required, each(exists(Node::id)))]
    ids: Vec<i64>,
}

pub async fn bulk_destroy(Valid(input): Valid<BulkDestroyNodes>) -> laravel::Result<Redirect> {
    let count = input.ids.len();
    Node::query().filter(Node::id.is_in(&input.ids)).delete().await?;

    Ok(success(format!("{} deleted.", counted(count, "node", "nodes"))))
}

// ---------------------------------------------------------------- allocations

/// `StoreNodeAllocationRequest`. Its `after` checks (the ports the mode needs, their order and
/// the range limit) run in [`store_allocations`] once these rules pass.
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

impl StoreAllocations {
    /// The ports to allocate, or the `after` hook's errors.
    fn ports(&self) -> Result<Vec<i64>, InvalidInput> {
        let mut errors = InvalidInput::new();
        if self.mode == "single" {
            return match self.port {
                Some(port) => Ok(vec![port]),
                None => {
                    errors.add("port", "Please choose a port.");
                    Err(errors)
                }
            };
        }

        if self.start_port.is_none() {
            errors.add("start_port", "Please choose a starting port.");
        }
        if self.end_port.is_none() {
            errors.add("end_port", "Please choose an ending port.");
        }
        if let (Some(start), Some(end)) = (self.start_port, self.end_port) {
            if end < start {
                errors.add(
                    "end_port",
                    "The ending port must be greater than or equal to the starting port.",
                );
            } else if end - start + 1 > MAX_ALLOCATION_RANGE {
                errors.add(
                    "end_port",
                    format!("Allocation port range cannot exceed {MAX_ALLOCATION_RANGE} ports per request."),
                );
            }
        }

        match (self.start_port, self.end_port) {
            (Some(start), Some(end)) if errors.is_empty() => Ok((start..=end).collect()),
            _ => Err(errors),
        }
    }
}

/// Adds the allocations that don't exist yet (`firstOrCreate` on node, bind IP and port). The
/// alias defaults to the node's FQDN.
pub async fn store_allocations(node: Node, Valid(input): Valid<StoreAllocations>) -> laravel::Result<Redirect> {
    let ports = input.ports()?;
    let alias = input
        .ip_alias
        .clone()
        .filter(|alias| !alias.is_empty())
        .unwrap_or_else(|| node.fqdn.clone());

    for port in &ports {
        let exists = Allocation::query()
            .filter(Allocation::node_id.eq(node.id))
            .filter(Allocation::bind_ip.eq(input.bind_ip.clone()))
            .filter(Allocation::port.eq(*port))
            .exists()
            .await?;
        if !exists {
            create!(Allocation {
                node_id: node.id,
                bind_ip: input.bind_ip.clone(),
                port: *port,
                ip_alias: Some(alias.clone()),
            })
            .await?;
        }
    }

    Ok(success(format!(
        "{} created.",
        counted(ports.len(), "allocation", "allocations")
    )))
}

/// Whether an active transfer has reserved the allocation as its target.
async fn reserved_by_transfer(allocation_id: i64) -> laravel::Result<bool> {
    ServerTransfer::query()
        .filter(ServerTransfer::target_allocation_id.eq(allocation_id))
        .filter(ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES))
        .exists()
        .await
}

/// Deletes one of the node's allocations, unless a server uses it or a transfer reserved it.
pub async fn destroy_allocation(node: Node, allocation: Allocation) -> laravel::Result<Redirect> {
    let refusal = if allocation.node_id != node.id {
        Some("This allocation does not belong to this node.")
    } else if allocation.server_id.is_some()
        || Server::query()
            .filter(Server::allocation_id.eq(allocation.id))
            .exists()
            .await?
    {
        Some("This allocation is assigned to a server and cannot be deleted.")
    } else if reserved_by_transfer(allocation.id).await? {
        Some("This allocation is reserved for an in-progress server transfer and cannot be deleted.")
    } else {
        None
    };
    if let Some(message) = refusal {
        return Err(crate::http::handlers::invalid("allocation", message));
    }

    allocation.delete().await?;

    Ok(success("Allocation deleted."))
}

#[laravel::input]
#[validate(authenticated)]
pub struct BulkDestroyAllocations {
    #[validate(required, each(exists(Allocation::id)))]
    ids: Vec<i64>,
}

/// Deletes the node's allocations among `ids`; none when one of them is in use.
pub async fn bulk_destroy_allocations(
    node: Node,
    Valid(input): Valid<BulkDestroyAllocations>,
) -> laravel::Result<Redirect> {
    let allocations = Allocation::query()
        .filter(Allocation::id.is_in(&input.ids))
        .filter(Allocation::node_id.eq(node.id))
        .get()
        .await?;
    let ids: Vec<i64> = allocations.iter().map(|allocation| allocation.id).collect();

    let primaries: Vec<i64> = Server::query()
        .filter(Server::allocation_id.is_in(ids.clone()))
        .get()
        .await?
        .into_iter()
        .filter_map(|server| server.allocation_id)
        .collect();
    let reserved: Vec<i64> = ServerTransfer::query()
        .filter(ServerTransfer::target_allocation_id.is_in(ids.clone()))
        .filter(ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES))
        .get()
        .await?
        .into_iter()
        .map(|transfer| transfer.target_allocation_id)
        .collect();

    let (in_use, free): (Vec<&Allocation>, Vec<&Allocation>) = allocations.iter().partition(|allocation| {
        allocation.server_id.is_some() || primaries.contains(&allocation.id) || reserved.contains(&allocation.id)
    });
    if !in_use.is_empty() {
        return Err(crate::http::handlers::invalid(
            "allocation",
            &format!(
                "{} assigned to a server and cannot be deleted.",
                counted(in_use.len(), "allocation", "allocations")
            ),
        ));
    }

    let free_ids: Vec<i64> = free.iter().map(|allocation| allocation.id).collect();
    // The same conditions again, so a server that claimed one meanwhile keeps it.
    let deleted = Allocation::query()
        .filter(Allocation::id.is_in(free_ids))
        .filter(Allocation::node_id.eq(node.id))
        .filter(Allocation::server_id.is_null())
        .filter(!Allocation::server.exists())
        .delete()
        .await?;

    Ok(success(format!(
        "{} deleted.",
        counted(
            usize::try_from(deleted).unwrap_or(usize::MAX),
            "allocation",
            "allocations"
        )
    )))
}
