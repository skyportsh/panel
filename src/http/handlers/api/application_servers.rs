//! The Application API's servers and their allocations (the PHP panel's
//! `Api\V1\Application\ServerController` and `ServerAllocationController`), over
//! `services::{server_management, server_allocations, server_power, server_transfer}`. Changes
//! are pushed to skyportd afterwards (`meta.daemon_synced`).

use std::collections::HashMap;

use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::InvalidInput;
use serde_json::{Map, Value, json};

use super::resource;
use super::resources::{ServerExtras, application_server_attributes};
use super::server_resources::allocation_attributes;
use super::support::{
    Listing, collection_response, empty_response, error_response, not_found, paginate_query, query_filled,
    requested_includes,
};
use crate::daemon;
use crate::http::handlers::admin::servers::variable_map;
use crate::http::middleware::AuditContext;
use crate::models::{Allocation, Cargo, Node, Server, ServerTransfer, User};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::server_allocations::{self, PrimaryChange};
use crate::services::server_configuration::allocations_for;
use crate::services::server_management::{self, ServerFields};
use crate::services::{app_settings, server_power, server_transfer, server_variables};

const INCLUDES: [&str; 6] = ["user", "node", "cargo", "allocation", "allocations", "transfer"];
const ALLOCATION_NOT_FOUND: &str = "The requested allocation could not be found.";

/// The newest active transfer of each server.
async fn active_transfers(server_ids: &[i64]) -> laravel::Result<HashMap<i64, ServerTransfer>> {
    let mut latest = HashMap::new();
    if server_ids.is_empty() {
        return Ok(latest);
    }
    for transfer in ServerTransfer::query()
        .filter(ServerTransfer::server_id.is_in(server_ids))
        .filter(ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES))
        .order_by(ServerTransfer::created_at.desc())
        .order_by(ServerTransfer::id.desc())
        .get()
        .await?
    {
        latest.entry(transfer.server_id).or_insert(transfer);
    }
    Ok(latest)
}

fn query_integer(request: &Request, name: &str) -> Option<i64> {
    query_filled(request, name).map(|value| value.trim().parse::<i64>().unwrap_or(0))
}

/// `GET /api/v1/application/servers`: by ID with their database counts, filtered by `?user_id=`,
/// `?node_id=`, `?cargo_id=`, `?status=` and `?search=` (name or status);
/// `?include=user,node,cargo,allocation,allocations,transfer`.
pub async fn index(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let includes = requested_includes(&request, &INCLUDES);
    let has = |name: &str| includes.contains(&name);

    let mut query = Server::query().with_count(Server::databases).order_by(Server::id.asc());
    if has("user") {
        query = query.with(Server::user);
    }
    if has("node") {
        query = query.with(Server::node);
    }
    if has("cargo") {
        query = query.with(Server::cargo);
    }
    if has("allocation") {
        query = query.with(Server::allocation);
    }
    if has("allocations") {
        query = query.with(Server::allocations.query(|query| query.order_by(Allocation::id.asc())));
    }
    if let Some(user_id) = query_integer(&request, "user_id") {
        query = query.filter(Server::user_id.eq(user_id));
    }
    if let Some(node_id) = query_integer(&request, "node_id") {
        query = query.filter(Server::node_id.eq(node_id));
    }
    if let Some(cargo_id) = query_integer(&request, "cargo_id") {
        query = query.filter(Server::cargo_id.eq(cargo_id));
    }
    if let Some(status) = query_filled(&request, "status") {
        query = query.filter(Server::status.eq(status));
    }
    if let Some(search) = query_filled(&request, "search") {
        query = query.filter(Server::name.contains(&search) | Server::status.contains(&search));
    }

    let page = paginate_query(query, &request).await?;
    let transfers = if has("transfer") {
        let ids: Vec<i64> = match &page {
            Listing::Offset(page) => page.items().iter().map(|server| server.id).collect(),
            Listing::Cursor(page) => page.items().iter().map(|server| server.id).collect(),
            Listing::Plain(items) => items.iter().map(|server| server.id).collect(),
        };
        Some(active_transfers(&ids).await?)
    } else {
        None
    };

    Ok(collection_response(
        page,
        "server",
        |server| {
            application_server_attributes(
                server,
                ServerExtras {
                    databases_count: Some(server.databases.count()),
                    allocation: has("allocation").then(|| server.allocation.as_ref()),
                    allocations: has("allocations").then(|| &server.allocations[..]),
                    user: has("user").then(|| &*server.user),
                    node: has("node").then(|| &*server.node),
                    cargo: has("cargo").then(|| &*server.cargo),
                    active_transfer: transfers.as_ref().map(|transfers| transfers.get(&server.id)),
                    bare_allocations: true,
                },
            )
        },
        None,
    ))
}

/// The server with its primary allocation, cargo, node and owner loaded (what PHP's services
/// `loadMissing` before answering).
async fn with_relations(id: i64) -> laravel::Result<Server> {
    Server::query()
        .filter(Server::id.eq(id))
        .with((Server::allocation, Server::cargo, Server::node, Server::user))
        .first()
        .await?
        .ok_or_else(|| laravel::abort(404))
}

fn related_attributes(server: &Server) -> Value {
    application_server_attributes(
        server,
        ServerExtras {
            allocation: Some(server.allocation.as_ref()),
            user: Some(&*server.user),
            node: Some(&*server.node),
            cargo: Some(&*server.cargo),
            ..ServerExtras::default()
        },
    )
}

/// `StoreServerRequest`, apart from the cargo-dependent `docker_image` and `variables` checks
/// that [`store`] runs once these pass.
#[laravel::input]
#[validate(anyone)]
pub struct StoreServer {
    #[validate(required.message("Please enter a server name."), max_length(255))]
    name: String,
    #[validate(
        required.message("Please choose a user."),
        exists(User::id).message("Please choose a valid user.")
    )]
    user_id: i64,
    #[validate(
        required.message("Please choose a node."),
        exists(Node::id).message("Please choose a valid node.")
    )]
    node_id: i64,
    #[validate(
        required.message("Please choose a cargo."),
        exists(Cargo::id).message("Please choose a valid cargo.")
    )]
    cargo_id: i64,
    #[validate(
        required.message("Please choose an allocation."),
        exists(Allocation::id).message("Please choose a valid allocation.")
    )]
    allocation_id: i64,
    #[validate(
        required.message("Please enter a memory limit."),
        min_value(1).message("The memory limit must be at least 1 MiB.")
    )]
    memory_mib: i64,
    #[validate(
        required.message("Please enter a CPU limit."),
        min_value(0).message("The CPU limit must be 0 or greater.")
    )]
    cpu_limit: i64,
    #[validate(
        required.message("Please enter a disk limit."),
        min_value(1).message("The disk limit must be at least 1 MiB.")
    )]
    disk_mib: i64,
    #[validate(min_value(0))]
    backup_limit: Option<i64>,
    #[validate(min_value(0))]
    allocation_limit: Option<i64>,
    #[validate(min_value(0))]
    database_limit: Option<i64>,
    docker_image: Option<String>,
    variables: Option<Value>,
}

/// `POST /api/v1/application/servers`: creates the server on an online node and pushes it to
/// skyportd (`meta.daemon_synced`).
pub async fn store(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: StoreServer = request.validate().await?;
    let cargo = Cargo::find_or_fail(input.cargo_id).await?;
    let mut errors = InvalidInput::new();
    if let Some(image) = input.docker_image.as_deref() {
        let allowed = match &cargo.docker_images {
            Some(Value::Object(images)) => images.values().any(|value| value == image),
            Some(Value::Array(images)) => images.iter().any(|value| value == image),
            _ => false,
        };
        if !allowed {
            errors.add("docker_image", "Please choose a valid Docker image for this cargo.");
        }
    }
    server_variables::validate(&cargo, input.variables.as_ref(), &mut errors);
    if !errors.is_empty() {
        return Err(errors.into());
    }

    let variables = server_variables::overrides(&cargo, &variable_map(input.variables.as_ref()).unwrap_or_default());
    let fields = ServerFields {
        name: input.name,
        user_id: input.user_id,
        node_id: input.node_id,
        cargo_id: input.cargo_id,
        allocation_id: input.allocation_id,
        memory_mib: input.memory_mib,
        cpu_limit: input.cpu_limit,
        disk_mib: input.disk_mib,
        backup_limit: input.backup_limit,
        allocation_limit: input.allocation_limit,
        database_limit: input.database_limit,
        skip_install_script: None,
        cpu_pinning: None,
        io_weight: None,
    };
    let (server, synced) = server_management::create(fields, input.docker_image, variables).await?;
    let server = with_relations(server.id).await?;

    Ok(resource(
        "server",
        related_attributes(&server),
        StatusCode::CREATED,
        Some(json!({ "daemon_synced": synced })),
    ))
}

/// `GET /api/v1/application/servers/{server}`: with its primary allocation, cargo, node, owner,
/// active transfer and database count; `?include=allocations`.
pub async fn show(_auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    let with_allocations = requested_includes(&request, &INCLUDES).contains(&"allocations");
    let mut query = Server::query()
        .filter(Server::id.eq(server.id))
        .with((Server::allocation, Server::cargo, Server::node, Server::user))
        .with_count(Server::databases);
    if with_allocations {
        query = query.with(Server::allocations.query(|query| query.order_by(Allocation::id.asc())));
    }
    let server = query.first().await?.ok_or_else(|| laravel::abort(404))?;
    let transfer = server.active_transfer().await?;

    Ok(resource(
        "server",
        application_server_attributes(
            &server,
            ServerExtras {
                databases_count: Some(server.databases.count()),
                allocation: Some(server.allocation.as_ref()),
                allocations: with_allocations.then(|| &server.allocations[..]),
                user: Some(&*server.user),
                node: Some(&*server.node),
                cargo: Some(&*server.cargo),
                active_transfer: Some(transfer.as_ref()),
                bare_allocations: true,
            },
        ),
        StatusCode::OK,
        None,
    ))
}

/// `UpdateServerRequest`: the node and cargo can't change after creation.
#[laravel::input]
#[validate(anyone)]
pub struct UpdateServer {
    #[validate(required.message("Please enter a server name."), max_length(255))]
    name: String,
    #[validate(
        required.message("Please choose a user."),
        exists(User::id).message("Please choose a valid user.")
    )]
    user_id: i64,
    #[validate(required.message("Please choose a node."))]
    node_id: i64,
    #[validate(required.message("Please choose a cargo."))]
    cargo_id: i64,
    #[validate(
        required.message("Please choose an allocation."),
        exists(Allocation::id).message("Please choose a valid allocation.")
    )]
    allocation_id: i64,
    #[validate(
        required.message("Please enter a memory limit."),
        min_value(1).message("The memory limit must be at least 1 MiB.")
    )]
    memory_mib: i64,
    #[validate(
        required.message("Please enter a CPU limit."),
        min_value(0).message("The CPU limit must be 0 or greater.")
    )]
    cpu_limit: i64,
    #[validate(
        required.message("Please enter a disk limit."),
        min_value(1).message("The disk limit must be at least 1 MiB.")
    )]
    disk_mib: i64,
    #[validate(min_value(0))]
    backup_limit: Option<i64>,
    #[validate(min_value(0))]
    allocation_limit: Option<i64>,
    #[validate(min_value(0))]
    database_limit: Option<i64>,
}

/// `PATCH /api/v1/application/servers/{server}`: a new owner revokes the subusers, which the
/// activity log records.
pub async fn update(_auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    let input: UpdateServer = request.validate().await?;
    let mut errors = InvalidInput::new();
    if input.node_id != server.node_id {
        errors.add("node_id", "The node cannot be changed after the server is created.");
    }
    if input.cargo_id != server.cargo_id {
        errors.add("cargo_id", "The cargo cannot be changed after the server is created.");
    }
    if !errors.is_empty() {
        return Err(errors.into());
    }

    let fields = ServerFields {
        name: input.name,
        user_id: input.user_id,
        node_id: input.node_id,
        cargo_id: input.cargo_id,
        allocation_id: input.allocation_id,
        memory_mib: input.memory_mib,
        cpu_limit: input.cpu_limit,
        disk_mib: input.disk_mib,
        backup_limit: input.backup_limit,
        allocation_limit: input.allocation_limit,
        database_limit: input.database_limit,
        skip_install_script: None,
        cpu_pinning: None,
        io_weight: None,
    };
    let updated = server_management::update(&server, fields).await?;
    if updated.revoked_subusers > 0 {
        let mut details = Map::new();
        details.insert("server_id".into(), json!(updated.server.id));
        details.insert("server_name".into(), json!(updated.server.name));
        details.insert("revoked_subusers_count".into(), json!(updated.revoked_subusers));
        AuditContext::put(details, None);
    }
    let server = with_relations(server.id).await?;

    Ok(resource(
        "server",
        related_attributes(&server),
        StatusCode::OK,
        Some(json!({ "daemon_synced": updated.synced })),
    ))
}

/// `UpdateServerStartupRequest`, apart from the cargo's variable rules.
#[laravel::input]
#[validate(anyone)]
pub struct UpdateStartup {
    #[validate(max_length(1000))]
    startup_command_override: Option<String>,
    #[validate(max_length(500))]
    docker_image_override: Option<String>,
    variables: Option<Value>,
}

/// `PATCH /api/v1/application/servers/{server}/startup`: the startup overrides and, when sent,
/// the variables (merged into the stored ones).
pub async fn update_startup(_auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    let input: UpdateStartup = request.validate().await?;
    let cargo = Cargo::find_or_fail(server.cargo_id).await?;
    let mut errors = InvalidInput::new();
    server_variables::validate(&cargo, input.variables.as_ref(), &mut errors);
    if !errors.is_empty() {
        return Err(errors.into());
    }

    let synced = server_management::update_startup(
        &server,
        input.startup_command_override,
        input.docker_image_override,
        variable_map(input.variables.as_ref()),
    )
    .await?;
    let server = with_relations(server.id).await?;

    Ok(resource(
        "server",
        related_attributes(&server),
        StatusCode::OK,
        Some(json!({ "daemon_synced": synced })),
    ))
}

/// `POST /api/v1/application/servers/{server}/reinstall`: asks skyportd to reinstall it; a
/// refusal is a `422 DaemonReinstallError`.
pub async fn reinstall(_auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    match server_power::dispatch(&server, "reinstall").await? {
        Ok(updated) => Ok(resource(
            "server",
            application_server_attributes(&updated, ServerExtras::default()),
            StatusCode::OK,
            None,
        )),
        Err(message) => Ok(error_response(
            "DaemonReinstallError",
            StatusCode::UNPROCESSABLE_ENTITY,
            &message,
            None,
        )),
    }
}

pub async fn suspend(auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    change_suspension(auth, server, true).await
}

pub async fn unsuspend(auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    change_suspension(auth, server, false).await
}

async fn change_suspension(auth: ApiAuth, server: Server, suspend: bool) -> laravel::Result<Response> {
    let result = server_management::set_suspended(server.id, auth.user.id, suspend).await?;
    if result.stop_failed || !result.synced {
        return Ok(error_response(
            "DaemonSuspensionError",
            StatusCode::BAD_GATEWAY,
            if result.stop_failed {
                "The server is suspended in the panel but skyportd did not confirm the stop request. Retry suspension."
            } else {
                "The panel saved the change but skyportd did not confirm the configuration. Retry the request."
            },
            None,
        ));
    }
    // A key allowed to suspend may lack read access to the server's environment.
    Ok(resource(
        "server",
        json!({ "id": server.id, "suspended": suspend }),
        StatusCode::OK,
        Some(json!({ "daemon_synced": true, "changed": result.changed })),
    ))
}

/// `GET /api/v1/application/servers/{server}/install-log`: the log from skyportd as a download,
/// or `502 InstallLogUnavailable`.
pub async fn install_log(_auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    let Some(contents) = daemon::admin::install_log(&server).await else {
        return Ok(error_response(
            "InstallLogUnavailable",
            StatusCode::BAD_GATEWAY,
            "skyportd could not provide the install log for this server.",
            None,
        ));
    };

    Ok(Response::new(contents)
        .with_header("content-type", "text/plain; charset=utf-8")
        .with_header("x-content-type-options", "nosniff")
        .with_header(
            "content-disposition",
            format!("attachment; filename=server-{}-install.log", server.id),
        ))
}

/// The transfer request of `transfer`.
#[laravel::input]
#[validate(anyone)]
pub struct StartTransfer {
    #[validate(required, exists(Node::id))]
    target_node_id: i64,
    #[validate(required, exists(Allocation::id))]
    target_allocation_id: i64,
}

/// `POST /api/v1/application/servers/{server}/transfer`: `202` with the transfer, even when the
/// source daemon refused to start it (its status says so).
pub async fn transfer(_auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    let input: StartTransfer = request.validate().await?;
    let transfer = server_transfer::initiate(&server, input.target_node_id, input.target_allocation_id).await?;

    Ok(resource(
        "server_transfer",
        json!({
            "id": transfer.id,
            "server_id": transfer.server_id,
            "source_node_id": transfer.source_node_id,
            "target_node_id": transfer.target_node_id,
            "target_allocation_id": transfer.target_allocation_id,
            "status": transfer.status,
            "progress": transfer.progress,
        }),
        StatusCode::ACCEPTED,
        None,
    ))
}

/// `POST /api/v1/application/servers/{server}/transfer/cancel`.
pub async fn cancel_transfer(_auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    let Some(transfer) = server.active_transfer().await? else {
        return Ok(error_response(
            "NoActiveTransfer",
            StatusCode::UNPROCESSABLE_ENTITY,
            "No active transfer found.",
            None,
        ));
    };
    if !server_transfer::cancel(&transfer).await? {
        return Ok(error_response(
            "TransferNotActive",
            StatusCode::UNPROCESSABLE_ENTITY,
            "Transfer is no longer active.",
            None,
        ));
    }

    Ok(resource(
        "server_transfer",
        json!({ "id": transfer.id, "status": "cancelled" }),
        StatusCode::OK,
        None,
    ))
}

/// `DELETE /api/v1/application/servers/{server}`: `204`, or what was left undone remotely.
pub async fn destroy(_auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    let deleted = server_management::delete(&server).await?;
    if deleted.remote_failures > 0 || deleted.database_cleanup_failures > 0 {
        return Ok(resource(
            "server_deletion",
            json!({
                "deleted": true,
                "daemon_deleted": deleted.remote_failures == 0,
                "database_cleanup_failures": deleted.database_cleanup_failures,
            }),
            StatusCode::OK,
            None,
        ));
    }

    Ok(empty_response())
}

/// `ids` of `bulkDestroy`.
#[laravel::input]
#[validate(anyone)]
pub struct BulkDestroyServers {
    #[validate(required, min_items(1), max_items(100), each(required, exists(Server::id)))]
    ids: Vec<i64>,
}

/// `DELETE /api/v1/application/servers/bulk`.
pub async fn bulk_destroy(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: BulkDestroyServers = request.validate().await?;
    let mut ids = input.ids;
    ids.sort_unstable();
    ids.dedup();
    let deleted = server_management::bulk_delete(&ids).await?;

    Ok(resource(
        "bulk_server_deletion",
        json!({
            "deleted_count": ids.len(),
            "remote_failures": deleted.remote_failures,
            "database_cleanup_failures": deleted.database_cleanup_failures,
        }),
        StatusCode::OK,
        None,
    ))
}

// ---------------------------------------------------------------- allocations

/// `GET /api/v1/application/servers/{server}/allocations`: primary first, then by port, with the
/// server's allocation limit, the effective one and its extra allocation count in `meta`.
pub async fn allocations(_auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    let allocations = allocations_for(&server).await?;
    let extra = allocations
        .len()
        .saturating_sub(usize::from(server.allocation_id.is_some()));
    let settings = app_settings::current().await?;
    let mut meta = Map::new();
    meta.insert("allocation_limit".into(), json!(server.allocation_limit));
    meta.insert(
        "effective_allocation_limit".into(),
        json!(server.allocation_limit.unwrap_or_else(|| settings.allocations_limit())),
    );
    meta.insert("extra_allocations_count".into(), json!(extra));

    Ok(collection_response(
        allocations,
        "allocation",
        |allocation| allocation_attributes(allocation, Some(Some(allocation.id) == server.allocation_id)),
        Some(meta),
    ))
}

/// `StoreServerAllocationRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct StoreServerAllocation {
    #[validate(exists(Allocation::id).message("The selected allocation is invalid."))]
    allocation_id: Option<i64>,
}

/// `POST /api/v1/application/servers/{server}/allocations`: `allocation_id`, or the node's free
/// allocation with the lowest port.
pub async fn store_allocation(_auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    let input: StoreServerAllocation = request.validate().await?;
    let (allocation, synced) = server_management::assign(&server, input.allocation_id).await?;

    Ok(resource(
        "allocation",
        allocation_attributes(&allocation, Some(false)),
        StatusCode::CREATED,
        Some(json!({ "daemon_synced": synced })),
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

/// `PATCH /api/v1/application/servers/{server}/allocations/primary`: `404` for an allocation the
/// server doesn't hold.
pub async fn update_primary_allocation(_auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    let input: UpdatePrimary = request.validate().await?;
    let owns = allocations_for(&server)
        .await?
        .iter()
        .any(|allocation| allocation.id == input.allocation_id);
    if !owns {
        return Err(not_found(ALLOCATION_NOT_FOUND));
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

/// `DELETE /api/v1/application/servers/{server}/allocations/{allocation}`: releases an extra
/// allocation; `404` for one the server doesn't hold.
pub async fn destroy_allocation(
    _auth: ApiAuth,
    server: Server,
    Params((_, allocation)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let allocation = Allocation::find(allocation).await?.ok_or_else(|| laravel::abort(404))?;
    if allocation.node_id != server.node_id || allocation.server_id != Some(server.id) {
        return Err(not_found(ALLOCATION_NOT_FOUND));
    }

    server_allocations::release(&server, allocation.id).await?;

    Ok(empty_response())
}
