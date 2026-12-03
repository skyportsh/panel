//! The Application API's nodes and their allocations (the PHP panel's
//! `Api\V1\Application\NodeController` and `NodeAllocationController`). A changed node is pushed
//! to its daemon (`meta.daemon_synced`); allocations go through `services::node_allocation`.

use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{Rule, Rules, ValidatesRequest};
use serde_json::{Map, json};

use super::resource;
use super::resources::{NodeExtras, loaded_allocation_attributes, node_attributes};
use super::server_resources::allocation_attributes;
use super::support::{
    collection_response, empty_response, paginate_query, query_filled, query_param, requested_includes,
};
use crate::daemon;
use crate::http::handlers::admin::nodes::delete_unused;
use crate::http::handlers::admin::{ValidNodeFqdn, php_boolean};
use crate::http::handlers::invalid;
use crate::models::{Allocation, Location, Node};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::node_allocation::{self, NewAllocations};
use crate::services::node_configuration;
use crate::support::time::iso8601;

const INCLUDES: [&str; 2] = ["location", "allocations"];

/// A node's allocations, each with whether a server uses it as its primary (the loaded `server`).
fn loaded_allocations(node: &Node) -> Vec<(&Allocation, bool)> {
    node.allocations
        .iter()
        .map(|allocation| {
            let primary = allocation.server.try_loaded().is_some_and(|server| server.is_some());
            (allocation, primary)
        })
        .collect()
}

/// `GET /api/v1/application/nodes`: by ID with their server and allocation counts, filtered by
/// `?location_id=`, `?status=` and `?search=` (name or FQDN); `?include=location,allocations`.
pub async fn index(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let includes = requested_includes(&request, &INCLUDES);
    let with_location = includes.contains(&"location");
    let with_allocations = includes.contains(&"allocations");

    let mut query = Node::query()
        .with_count((Node::servers, Node::allocations))
        .order_by(Node::id.asc());
    if with_location {
        query = query.with(Node::location);
    }
    if with_allocations {
        query = query.with(Node::allocations.with(Allocation::server));
    }
    if let Some(location_id) = query_filled(&request, "location_id") {
        query = query.filter(Node::location_id.eq(location_id.trim().parse::<i64>().unwrap_or(0)));
    }
    if let Some(status) = query_filled(&request, "status") {
        query = query.filter(Node::status.eq(status));
    }
    if let Some(search) = query_filled(&request, "search") {
        query = query.filter(Node::name.contains(&search) | Node::fqdn.contains(&search));
    }

    let page = paginate_query(query, &request).await?;
    Ok(collection_response(
        page,
        "node",
        |node| {
            node_attributes(
                node,
                NodeExtras {
                    servers_count: Some(node.servers.count()),
                    allocations_count: Some(node.allocations.count()),
                    location: with_location.then(|| &*node.location),
                    allocations: with_allocations.then(|| loaded_allocations(node)),
                },
            )
        },
        None,
    ))
}

/// `StoreNodeRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct StoreNode {
    #[validate(
        required.message("Please enter a node name."),
        max_length(255),
        unique(Node::name)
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

/// `POST /api/v1/application/nodes`: a draft node, with its location.
pub async fn store(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: StoreNode = request.validate().await?;
    let node = create!(Node {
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

    Ok(resource(
        "node",
        node_attributes(
            &node,
            NodeExtras {
                location: Some(&location),
                ..NodeExtras::default()
            },
        ),
        StatusCode::CREATED,
        None,
    ))
}

/// `GET /api/v1/application/nodes/{node}`: with its location and counts; `?include=allocations`.
pub async fn show(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let node: Node = request.model("node").await?;
    let with_allocations = requested_includes(&request, &INCLUDES).contains(&"allocations");

    let mut query = Node::query()
        .filter(Node::id.eq(node.id))
        .with(Node::location)
        .with_count((Node::servers, Node::allocations));
    if with_allocations {
        query = query.with(Node::allocations.with(Allocation::server));
    }
    let node = query.first().await?.ok_or_else(|| laravel::abort(404))?;

    Ok(resource(
        "node",
        node_attributes(
            &node,
            NodeExtras {
                servers_count: Some(node.servers.count()),
                allocations_count: Some(node.allocations.count()),
                location: Some(&*node.location),
                allocations: with_allocations.then(|| loaded_allocations(&node)),
            },
        ),
        StatusCode::OK,
        None,
    ))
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
    async fn authorize(_request: &Request) -> laravel::Result<bool> {
        Ok(true)
    }

    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let node: Node = request.model("node").await?;
        Ok(rules.field("name", [Rule::unique(Node::name).ignore(node.id)]).field(
            "fqdn",
            [Rule::unique(Node::fqdn)
                .ignore(node.id)
                .message("That FQDN is already in use.")],
        ))
    }
}

/// `PATCH /api/v1/application/nodes/{node}`: saves the node, then sends its new settings to its
/// daemon at the old address (`meta.daemon_synced`).
pub async fn update(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let mut node: Node = request.model("node").await?;
    let input: UpdateNode = request.validate().await?;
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
    let configuration = node_configuration::configuration_payload(&node).await?;
    let synced = daemon::admin::push_node_configuration(&target, configuration).await;
    let location = Location::find_or_fail(node.location_id).await?;

    Ok(resource(
        "node",
        node_attributes(
            &node,
            NodeExtras {
                location: Some(&location),
                ..NodeExtras::default()
            },
        ),
        StatusCode::OK,
        Some(json!({ "daemon_synced": synced })),
    ))
}

/// `DELETE /api/v1/application/nodes/{node}`.
pub async fn destroy(_auth: ApiAuth, node: Node) -> laravel::Result<Response> {
    if !delete_unused(&[node.id]).await? {
        return Err(invalid(
            "node",
            "Cannot delete a node that still has active servers or transfers.",
        ));
    }

    Ok(empty_response())
}

/// `ids` of the nodes' `bulkDestroy`.
#[laravel::input]
#[validate(anyone)]
pub struct BulkDestroyNodes {
    #[validate(required, min_items(1), max_items(100), each(required, exists(Node::id)))]
    ids: Vec<i64>,
}

/// `DELETE /api/v1/application/nodes/bulk`.
pub async fn bulk_destroy(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: BulkDestroyNodes = request.validate().await?;
    let mut ids = input.ids;
    ids.sort_unstable();
    ids.dedup();
    if !delete_unused(&ids).await? {
        return Err(invalid(
            "node",
            "Cannot delete nodes that still have active servers or transfers.",
        ));
    }

    Ok(resource(
        "bulk_node_deletion",
        json!({ "deleted_count": ids.len() }),
        StatusCode::OK,
        None,
    ))
}

/// `POST /api/v1/application/nodes/{node}/configuration-token`: an enrollment token for
/// skyportd's `configure` command.
pub async fn configuration_token(_auth: ApiAuth, mut node: Node) -> laravel::Result<Response> {
    let issued = node_configuration::issue(&mut node).await?;

    Ok(resource(
        "node_configuration_token",
        json!({
            "node_id": node.id,
            "status": "configured",
            "token": issued.token,
            "expires_at": iso8601(&issued.expires_at),
        }),
        StatusCode::CREATED,
        None,
    ))
}

// ---------------------------------------------------------------- allocations

/// `GET /api/v1/application/nodes/{node}/allocations`: by port, filtered by `?status=free|assigned`
/// (or `?assigned=`) and `?search=` (bind IP, alias, or the exact port).
pub async fn allocations(_auth: ApiAuth, node: Node, request: Request) -> laravel::Result<Response> {
    let status = query_filled(&request, "status");
    let status_filter = status
        .as_deref()
        .filter(|status| matches!(*status, "free" | "assigned"));
    let assigned_param = query_param(&request, "assigned");
    let filter_assigned = match status_filter {
        Some(status) => Some(status == "assigned"),
        None => assigned_param.as_deref().map(|value| php_boolean(Some(value))),
    };

    let mut query = Allocation::query()
        .with(Allocation::server)
        .filter(Allocation::node_id.eq(node.id))
        .order_by(Allocation::port.asc())
        .order_by(Allocation::id.asc());
    match filter_assigned {
        Some(true) => query = query.filter(Allocation::server_id.is_not_null() | Allocation::server.exists()),
        Some(false) => query = query.filter(Allocation::server_id.is_null() & !Allocation::server.exists()),
        None => {}
    }
    if let Some(search) = query_filled(&request, "search") {
        let search = search.trim().to_owned();
        let mut condition = Allocation::bind_ip.contains(&search) | Allocation::ip_alias.contains(&search);
        if !search.is_empty() && search.chars().all(|c| c.is_ascii_digit()) {
            condition |= Allocation::port.eq(search.parse::<i64>().unwrap_or(-1));
        }
        query = query.filter(condition);
    }

    let page = paginate_query(query, &request).await?;
    Ok(collection_response(
        page,
        "allocation",
        |allocation| {
            let primary = allocation.server.try_loaded().is_some_and(|server| server.is_some());
            loaded_allocation_attributes(allocation, primary)
        },
        None,
    ))
}

/// `StoreNodeAllocationRequest`. Its `after` checks (the ports the mode needs, their order and
/// the range limit) run once these rules pass.
#[laravel::input]
#[validate(anyone)]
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

/// `POST /api/v1/application/nodes/{node}/allocations`: the allocations of the port or range,
/// existing ones included, with `meta.created_count`. As in PHP, `is_assigned` reads only
/// `server_id` here.
pub async fn store_allocations(_auth: ApiAuth, node: Node, request: Request) -> laravel::Result<Response> {
    let input: StoreAllocations = request.validate().await?;
    let created = node_allocation::create(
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

    let mut meta = Map::new();
    meta.insert("created_count".to_owned(), json!(created.len()));
    let mut response = collection_response(
        created,
        "allocation",
        |allocation| allocation_attributes(allocation, None),
        Some(meta),
    );
    *response.status_mut() = StatusCode::CREATED;
    Ok(response)
}

/// `DELETE /api/v1/application/nodes/{node}/allocations/{allocation}`.
pub async fn destroy_allocation(_auth: ApiAuth, node: Node, allocation: Allocation) -> laravel::Result<Response> {
    node_allocation::delete(&node, &allocation).await?;
    Ok(empty_response())
}

/// `ids` of the allocations' `bulkDestroy`.
#[laravel::input]
#[validate(anyone)]
pub struct BulkDestroyAllocations {
    #[validate(required, min_items(1), max_items(100), each(required, exists(Allocation::id)))]
    ids: Vec<i64>,
}

/// `DELETE /api/v1/application/nodes/{node}/allocations/bulk`.
pub async fn bulk_destroy_allocations(_auth: ApiAuth, node: Node, request: Request) -> laravel::Result<Response> {
    let input: BulkDestroyAllocations = request.validate().await?;
    let count = node_allocation::bulk_delete(&node, &input.ids).await?;

    Ok(resource(
        "bulk_allocation_deletion",
        json!({ "deleted_count": count }),
        StatusCode::OK,
        None,
    ))
}
