//! `/admin/servers` (`ServersController`): servers, their startup settings and allocations, and
//! the skyportd calls that keep the node in step.

use std::collections::HashMap;

use laravel::inertia::{self, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::InvalidInput;
use serde_json::{Map, Value, json};

use super::{counted, search_term, success, success_leaving};
use crate::daemon;
use crate::http::handlers::home::ServerSort;
use crate::models::{Allocation, Cargo, Node, Server, ServerDatabase, ServerEvent, ServerTransfer, User};
use crate::routes::path;
use crate::services::server_management::{self, PrimaryChange, ServerFields};
use crate::services::{server_events, server_power, server_variables};
use crate::support::time::iso8601_opt;

const SYNC_WARNING: &str = "skyportd could not be updated automatically. This server will need to be synced later.";

#[laravel::query]
pub struct ServerFilters {
    search: Option<String>,
    sort: Option<String>,
}

pub async fn index(Query(filters): Query<ServerFilters>, request: Request) -> laravel::Result<Response> {
    let search = search_term(filters.search.as_ref());
    let remembered_sort = request.cookie("admin_server_sort");
    let sort = ServerSort::resolve(
        filters.sort.as_deref(),
        remembered_sort.as_deref(),
        ServerSort::CreatedDesc,
    );

    let servers_query = Server::query()
        .with((Server::allocation, Server::cargo, Server::node, Server::user))
        .with(Server::allocations.with(Allocation::server))
        .filter(search.map(|term| {
            Server::name.contains(term)
                | Server::status.contains(term)
                | Server::user.exists_where(User::name.contains(term) | User::email.contains(term))
                | Server::node.exists_where(Node::name.contains(term))
                | Server::cargo.exists_where(Cargo::name.contains(term))
        }));
    let servers_query = match sort {
        ServerSort::NameAsc => servers_query.order_by(Server::name.asc()).order_by(Server::id.asc()),
        ServerSort::NameDesc => servers_query.order_by(Server::name.desc()).order_by(Server::id.desc()),
        ServerSort::CreatedDesc => servers_query
            .order_by(Server::created_at.desc())
            .order_by(Server::id.desc()),
        ServerSort::CreatedAsc => servers_query
            .order_by(Server::created_at.asc())
            .order_by(Server::id.asc()),
    };
    let page = servers_query.paginate(10).await?.with_query_string();

    let ids: Vec<i64> = page.items().iter().map(|server| server.id).collect();
    let transfers = active_transfers(&ids).await?;
    let database_counts = database_counts(&ids).await?;
    let servers = page.map(|server: Server| -> Value {
        let transfer = transfers.get(&server.id);
        resource(&server, transfer, database_counts.get(&server.id).copied().unwrap_or(0))
    });

    let (users, nodes, allocations, cargo) = form_options().await?;

    Ok(inertia::render(
        "admin/servers",
        props! {
            servers => servers,
            filters => json!({
                "search": filters.search.clone().unwrap_or_default(),
                "sort": sort.as_str(),
            }),
            users => users,
            nodes => nodes,
            allocations => allocations,
            cargo => cargo,
        },
    )
    .into_response())
}

/// The choices the server forms offer: users, nodes, every allocation, and cargo with their images
/// and variables.
async fn form_options() -> laravel::Result<(Vec<Value>, Vec<Value>, Vec<Value>, Vec<Value>)> {
    let users: Vec<Value> = User::query()
        .order_by(User::name.asc())
        .get()
        .await?
        .iter()
        .map(|user| json!({ "id": user.id, "name": user.name, "email": user.email }))
        .collect();
    let nodes: Vec<Value> = Node::query()
        .order_by(Node::name.asc())
        .get()
        .await?
        .iter()
        .map(|node| json!({ "id": node.id, "name": node.name }))
        .collect();
    let allocations: Vec<Value> = Allocation::query()
        .with(Allocation::server)
        .order_by(Allocation::port.asc())
        .order_by(Allocation::id.asc())
        .get()
        .await?
        .iter()
        .map(|allocation| {
            json!({
                "bind_ip": allocation.bind_ip,
                "id": allocation.id,
                "ip_alias": allocation.ip_alias,
                "node_id": allocation.node_id,
                "port": allocation.port,
                "server_id": allocation.server.as_ref().map(|server| server.id).or(allocation.server_id),
            })
        })
        .collect();
    let cargo: Vec<Value> = Cargo::query()
        .order_by(Cargo::name.asc())
        .get()
        .await?
        .iter()
        .map(|cargo| {
            let images: Vec<Value> = match &cargo.docker_images {
                Some(Value::Object(images)) => images
                    .iter()
                    .map(|(label, image)| json!({ "image": image, "label": label }))
                    .collect(),
                Some(Value::Array(images)) => images
                    .iter()
                    .enumerate()
                    .map(|(label, image)| json!({ "image": image, "label": label.to_string() }))
                    .collect(),
                _ => Vec::new(),
            };
            json!({
                "id": cargo.id,
                "name": cargo.name,
                "docker_images": images,
                "variables": cargo.variables.clone().filter(|value| !value.is_null()).unwrap_or(json!([])),
            })
        })
        .collect();

    Ok((users, nodes, allocations, cargo))
}

/// The tabs of a server's record page.
const SERVER_TABS: [&str; 8] = [
    "overview",
    "settings",
    "allocations",
    "startup",
    "mounts",
    "history",
    "transfer",
    "danger",
];

/// `GET /admin/servers/{server}`: the server's record page.
pub async fn show(server: Server, Query(query): Query<super::RecordTab>) -> laravel::Result<Response> {
    let server = Server::query()
        .with((Server::allocation, Server::cargo, Server::node, Server::user))
        .with(Server::allocations.with(Allocation::server))
        .filter(Server::id.eq(server.id))
        .first_or_fail()
        .await?;
    let transfers = active_transfers(&[server.id]).await?;
    let databases = database_counts(&[server.id]).await?;
    let (users, nodes, allocations, cargo) = form_options().await?;
    let history = history(&server).await?;
    let mounts = mount_options(&server).await?;
    // When the current install started: the latest install report, while still installing.
    let installing_since = if matches!(server.status.as_str(), "installing" | "pending") {
        history
            .iter()
            .find(|event| {
                matches!(
                    event["kind"].as_str(),
                    Some(
                        server_events::KIND_INSTALL_STARTED
                            | server_events::KIND_CREATED
                            | server_events::KIND_REINSTALL_REQUESTED
                    )
                )
            })
            .map(|event| event["created_at"].clone())
    } else {
        None
    };

    Ok(inertia::render(
        "admin/servers/show",
        props! {
            server => resource(&server, transfers.get(&server.id), databases.get(&server.id).copied().unwrap_or(0)),
            history => history,
            installing_since => installing_since,
            users => users,
            nodes => nodes,
            allocations => allocations,
            cargo => cargo,
            mounts => mounts,
            tab => super::record_tab(query.tab.as_deref(), &SERVER_TABS),
        },
    )
    .into_response())
}

/// Every mount, with whether it is attached to `server`.
async fn mount_options(server: &Server) -> laravel::Result<Vec<Value>> {
    let attached: Vec<i64> = server
        .mounts()
        .query()
        .get()
        .await?
        .into_iter()
        .map(|mount| mount.id)
        .collect();
    Ok(crate::models::Mount::query()
        .order_by(crate::models::Mount::name.asc())
        .get()
        .await?
        .into_iter()
        .map(|mount| {
            json!({
                "id": mount.id,
                "name": mount.name,
                "description": mount.description,
                "source": mount.source,
                "target": mount.target,
                "read_only": mount.read_only,
                "attached": attached.contains(&mount.id),
            })
        })
        .collect())
}

/// The server's lifecycle events, newest first, with who caused each.
async fn history(server: &Server) -> laravel::Result<Vec<Value>> {
    let events = ServerEvent::query()
        .with(ServerEvent::user)
        .filter(ServerEvent::server_id.eq(server.id))
        .order_by(ServerEvent::id.desc())
        .limit(server_events::KEEP)
        .get()
        .await?;

    Ok(events
        .iter()
        .map(|event| {
            json!({
                "id": event.id,
                "kind": event.kind,
                "message": event.message,
                "user": event.user.as_ref().map(|user| json!({ "id": user.id, "name": user.name })),
                "created_at": iso8601_opt(event.created_at.as_ref()),
            })
        })
        .collect())
}

/// Suspends the server: its owner and subusers lose access (web, API, SFTP and console) until it's
/// unsuspended. skyportd is told it's suspended, so the node itself won't start it again, and to
/// stop it.
pub async fn suspend(user: Authenticated<User>, mut server: Server) -> laravel::Result<Redirect> {
    if server.is_suspended() {
        return Ok(success(format!("{} is already suspended.", server.name)));
    }
    update!(server {
        suspended_at: laravel::now()
    })
    .await?;
    server_events::record(server.id, server_events::KIND_SUSPENDED, None, Some(user.id)).await?;

    let synced = daemon::server::push(&server, None).await?;
    let stopped = match server_power::dispatch(&server, "kill").await {
        Ok(Ok(_)) => true,
        Ok(Err(_)) => false,
        Err(error) => {
            tracing::warn!(server_id = server.id, %error, "could not stop a suspended server");
            false
        }
    };
    let response = success(format!("{} has been suspended.", server.name));
    if stopped {
        return Ok(if synced {
            response
        } else {
            response.with("warning", SYNC_WARNING)
        });
    }

    Ok(response.with(
        "warning",
        "skyportd could not be reached to stop the server. It may keep running until it's stopped from the node.",
    ))
}

/// Gives the server back to its users. It stays stopped until someone starts it; skyportd is told
/// so it allows starting it again.
pub async fn unsuspend(user: Authenticated<User>, mut server: Server) -> laravel::Result<Redirect> {
    let was_suspended = server.is_suspended();
    update!(server {
        suspended_at: None::<laravel::time::Timestamp>
    })
    .await?;
    if was_suspended {
        server_events::record(server.id, server_events::KIND_UNSUSPENDED, None, Some(user.id)).await?;
    }

    let message = format!("{} has been unsuspended.", server.name);
    if daemon::server::push(&server, None).await? {
        return Ok(success(message));
    }

    Ok(success(message).with("warning", SYNC_WARNING))
}

/// The latest active transfer of each server, with its nodes' names.
async fn active_transfers(server_ids: &[i64]) -> laravel::Result<HashMap<i64, Value>> {
    let transfers = ServerTransfer::query()
        .with((ServerTransfer::source_node, ServerTransfer::target_node))
        .filter(ServerTransfer::server_id.is_in(server_ids))
        .filter(ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES))
        .order_by(ServerTransfer::created_at.desc())
        .order_by(ServerTransfer::id.desc())
        .get()
        .await?;

    let mut latest = HashMap::new();
    for transfer in &transfers {
        latest
            .entry(transfer.server_id)
            .or_insert_with(|| format_transfer(transfer));
    }

    Ok(latest)
}

async fn database_counts(server_ids: &[i64]) -> laravel::Result<HashMap<i64, u64>> {
    let mut counts = HashMap::new();
    for database in ServerDatabase::query()
        .filter(ServerDatabase::server_id.is_in(server_ids))
        .get()
        .await?
    {
        *counts.entry(database.server_id).or_insert(0) += 1;
    }

    Ok(counts)
}

/// `formatTransfer`.
fn format_transfer(transfer: &ServerTransfer) -> Value {
    let source_cleanup = (transfer.status == "completed").then(|| {
        if transfer.source_cleaned_at.is_some() {
            transfer
                .source_cleanup_outcome
                .clone()
                .unwrap_or_else(|| "removed".to_owned())
        } else if transfer.source_cleanup_attempts > 0 {
            "retrying".to_owned()
        } else {
            "pending".to_owned()
        }
    });

    json!({
        "id": transfer.id,
        "status": transfer.status,
        "is_active": transfer.is_active(),
        "progress": transfer.progress.unwrap_or(0),
        "bytes_done": transfer.bytes_done,
        "bytes_total": transfer.bytes_total,
        "bytes_per_second": transfer.bytes_per_second,
        "error": transfer.error,
        "source_cleanup": source_cleanup,
        "source_cleanup_error": transfer.source_cleanup_error,
        "source_node": transfer.source_node.try_loaded().map(|node| node.name.clone()),
        "target_node": transfer.target_node.try_loaded().map(|node| node.name.clone()),
        "started_at": iso8601_opt(transfer.created_at.as_ref()),
        "updated_at": iso8601_opt(transfer.updated_at.as_ref()),
    })
}

/// `formatServerAllocations`: the allocations the server holds on its node, primary first.
fn server_allocations(server: &Server) -> Vec<Value> {
    let mut items: Vec<&Allocation> = server
        .allocations
        .iter()
        .filter(|allocation| {
            allocation.node_id == server.node_id
                && allocation.server.as_ref().is_none_or(|holder| holder.id == server.id)
        })
        .collect();
    if let Some(primary) = server.allocation.as_ref()
        && primary.node_id == server.node_id
        && !items.iter().any(|item| item.id == primary.id)
    {
        items.push(primary);
    }
    items.sort_by_key(|allocation| {
        (
            Some(allocation.id) != server.allocation_id,
            allocation.port,
            allocation.id,
        )
    });

    items
        .into_iter()
        .map(|allocation| {
            json!({
                "bind_ip": allocation.bind_ip,
                "id": allocation.id,
                "ip_alias": allocation.ip_alias,
                "is_primary": Some(allocation.id) == server.allocation_id,
                "port": allocation.port,
            })
        })
        .collect()
}

fn resource(server: &Server, transfer: Option<&Value>, databases_count: u64) -> Value {
    let cargo = &*server.cargo;
    let node = &*server.node;
    let owner = &*server.user;

    json!({
        "allocation": server.allocation.as_ref().map(|allocation| json!({
            "bind_ip": allocation.bind_ip,
            "id": allocation.id,
            "ip_alias": allocation.ip_alias,
            "port": allocation.port,
        })),
        "allocations": server_allocations(server),
        "cargo": { "id": cargo.id, "name": cargo.name },
        "cpu_limit": server.cpu_limit,
        "cpu_pinning": server.cpu_pinning,
        "io_weight": server.io_weight,
        "created_at": iso8601_opt(server.created_at.as_ref()),
        "disk_mib": server.disk_mib,
        "backup_limit": server.backup_limit,
        "allocation_limit": server.allocation_limit,
        "database_limit": server.database_limit,
        "databases_count": databases_count,
        "id": server.id,
        "last_error": server.last_error,
        "memory_mib": server.memory_mib,
        "name": server.name,
        "node": { "id": node.id, "name": node.name },
        "startup_command": cargo.startup_command,
        "startup_command_override": server.startup_command_override,
        "docker_image_override": server.docker_image_override,
        "docker_image": server.docker_image,
        "variables": match &server.variables {
            Some(Value::Object(values)) => Value::Object(values.clone()),
            _ => json!({}),
        },
        "skip_install_script": server.skip_install_script,
        "status": server.status,
        "suspended_at": iso8601_opt(server.suspended_at.as_ref()),
        "transfer": transfer,
        "updated_at": iso8601_opt(server.updated_at.as_ref()),
        "user": { "email": owner.email, "id": owner.id, "name": owner.name },
    })
}

fn synced_redirect(synced: bool, message: &str) -> Redirect {
    if synced {
        success(format!("{message} skyportd saved the new server state."))
    } else {
        success(message).with("warning", SYNC_WARNING)
    }
}

/// `StoreServerRequest`, apart from the cargo-dependent `docker_image` and `variables` checks
/// that [`store`] runs.
#[laravel::input]
#[validate(authenticated)]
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
    skip_install_script: Option<bool>,
    #[validate(max_length(255))]
    cpu_pinning: Option<String>,
    #[validate(min_value(10).message("The IO weight must be between 10 and 1000."), max_value(1000).message("The IO weight must be between 10 and 1000."))]
    io_weight: Option<i64>,
    docker_image: Option<String>,
    variables: Option<Value>,
}

/// The submitted variables as a map (a list's keys are its indexes, as in PHP).
pub fn variable_map(variables: Option<&Value>) -> Option<Map<String, Value>> {
    match variables {
        Some(Value::Object(values)) => Some(values.clone()),
        Some(Value::Array(items)) => Some(
            items
                .iter()
                .enumerate()
                .map(|(index, value)| (index.to_string(), value.clone()))
                .collect(),
        ),
        _ => None,
    }
}

pub async fn store(user: Authenticated<User>, Valid(input): Valid<StoreServer>) -> laravel::Result<Redirect> {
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
    if let Some(pinning) = input
        .cpu_pinning
        .as_deref()
        .map(str::trim)
        .filter(|pinning| !pinning.is_empty())
        && !server_management::is_valid_cpuset(pinning)
    {
        return Err(crate::http::handlers::invalid(
            "cpu_pinning",
            "Enter CPU numbers and ranges separated by commas, such as 0-3,6.",
        ));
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
        skip_install_script: input.skip_install_script,
        cpu_pinning: input.cpu_pinning.clone(),
        io_weight: input.io_weight,
    };
    let (server, synced) = server_management::create(fields, input.docker_image, variables).await?;
    let message = if server.skip_install_script {
        "Created without running the install script."
    } else {
        "Created. Installing."
    };
    server_events::record(server.id, server_events::KIND_CREATED, Some(message), Some(user.id)).await?;

    if synced {
        return Ok(success("Server created. skyportd saved the server state."));
    }

    Ok(success("Server created.").with(
        "warning",
        "skyportd could not be updated automatically. This server will need to be synced later.",
    ))
}

/// `UpdateServerRequest`: the node and cargo can't change after creation.
#[laravel::input]
#[validate(authenticated)]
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
    skip_install_script: Option<bool>,
    #[validate(max_length(255))]
    cpu_pinning: Option<String>,
    #[validate(min_value(10).message("The IO weight must be between 10 and 1000."), max_value(1000).message("The IO weight must be between 10 and 1000."))]
    io_weight: Option<i64>,
}

pub async fn update(server: Server, Valid(input): Valid<UpdateServer>) -> laravel::Result<Redirect> {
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

    if let Some(pinning) = input
        .cpu_pinning
        .as_deref()
        .map(str::trim)
        .filter(|pinning| !pinning.is_empty())
        && !server_management::is_valid_cpuset(pinning)
    {
        return Err(crate::http::handlers::invalid(
            "cpu_pinning",
            "Enter CPU numbers and ranges separated by commas, such as 0-3,6.",
        ));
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
        skip_install_script: input.skip_install_script,
        cpu_pinning: input.cpu_pinning.clone(),
        io_weight: input.io_weight,
    };
    let updated = server_management::update(&server, fields).await?;
    if updated.revoked_subusers > 0 {
        tracing::info!(
            server_id = updated.server.id,
            server_name = %updated.server.name,
            revoked_subusers_count = updated.revoked_subusers,
            "server ownership changed; subusers revoked"
        );
    }

    if updated.synced {
        return Ok(success("Server updated. skyportd saved the new server state."));
    }

    Ok(success("Server updated.").with("warning", SYNC_WARNING))
}

/// `UpdateServerStartupRequest`.
#[laravel::input]
#[validate(authenticated)]
pub struct UpdateStartup {
    #[validate(max_length(1000))]
    startup_command_override: Option<String>,
    #[validate(max_length(500))]
    docker_image_override: Option<String>,
    variables: Option<Value>,
}

pub async fn update_startup(server: Server, Valid(input): Valid<UpdateStartup>) -> laravel::Result<Redirect> {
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

    if synced {
        return Ok(success(
            "Startup settings updated. skyportd saved the new server state.",
        ));
    }

    Ok(success("Startup settings updated.").with("warning", "skyportd could not be updated automatically."))
}

/// `StoreServerAllocationRequest`.
#[laravel::input]
#[validate(authenticated)]
pub struct StoreServerAllocation {
    #[validate(exists(Allocation::id).message("The selected allocation is invalid."))]
    allocation_id: Option<i64>,
}

pub async fn store_allocation(server: Server, Valid(input): Valid<StoreServerAllocation>) -> laravel::Result<Redirect> {
    let synced = server_management::assign_allocation(&server, input.allocation_id).await?;

    Ok(synced_redirect(synced, "Allocation added."))
}

/// `UpdateServerPrimaryAllocationRequest`.
#[laravel::input]
#[validate(authenticated)]
pub struct UpdatePrimaryAllocation {
    #[validate(
        required.message("Please select an allocation."),
        exists(Allocation::id).message("The selected allocation is invalid.")
    )]
    allocation_id: i64,
}

pub async fn update_primary_allocation(
    server: Server,
    Valid(input): Valid<UpdatePrimaryAllocation>,
) -> laravel::Result<Redirect> {
    Ok(
        match server_management::set_primary_allocation(&server, input.allocation_id).await? {
            PrimaryChange::Unchanged => success("Primary allocation unchanged."),
            PrimaryChange::Changed { synced } => synced_redirect(synced, "Primary allocation updated."),
        },
    )
}

pub async fn destroy_allocation(server: Server, allocation: Allocation) -> laravel::Result<Redirect> {
    if allocation.node_id != server.node_id || allocation.server_id != Some(server.id) {
        laravel::abort!(422, "This allocation does not belong to this server.");
    }
    let synced = server_management::release_allocation(&server, allocation.id).await?;

    Ok(synced_redirect(synced, "Allocation released."))
}

/// The server's latest transfer, for the transfer dialog to poll.
pub async fn show_transfer(server: Server) -> laravel::Result<Json<Value>> {
    let transfer = ServerTransfer::query()
        .with((ServerTransfer::source_node, ServerTransfer::target_node))
        .filter(ServerTransfer::server_id.eq(server.id))
        .order_by(ServerTransfer::id.desc())
        .first()
        .await?;

    Ok(Json(json!({ "transfer": transfer.as_ref().map(format_transfer) })))
}

pub async fn destroy(server: Server, request: Request) -> laravel::Result<Redirect> {
    let deleted = server_management::delete(&server).await?;
    let removed_remotely = deleted.remote_failures == 0;
    let databases_failed = deleted.database_cleanup_failures > 0;
    let done = |message: &str| {
        success_leaving(
            &request,
            &path("admin.servers.show", &[&server.id]),
            &path("admin.servers.index", &[]),
            message,
        )
    };

    Ok(match (removed_remotely, databases_failed) {
        (true, false) => done("Server deleted. skyportd removed the server state."),
        (false, true) => done("Server deleted.").with(
            "warning",
            "skyportd and one or more database hosts could not be updated automatically.",
        ),
        (true, true) => done("Server deleted.").with(
            "warning",
            "Some server databases could not be dropped on their database host automatically.",
        ),
        (false, false) => done("Server deleted.").with(
            "warning",
            "skyportd could not be updated automatically. This server may still exist on the node until it is reconciled.",
        ),
    })
}

#[laravel::input]
#[validate(authenticated)]
pub struct BulkDestroyServers {
    #[validate(required, each(exists(Server::id)))]
    ids: Vec<i64>,
}

pub async fn bulk_destroy(Valid(input): Valid<BulkDestroyServers>) -> laravel::Result<Redirect> {
    let mut ids = input.ids.clone();
    ids.sort_unstable();
    ids.dedup();
    let deleted = server_management::bulk_delete(&ids).await?;

    let response = success(format!("{} deleted.", counted(input.ids.len(), "server", "servers")));
    if deleted.remote_failures > 0 || deleted.database_cleanup_failures > 0 {
        return Ok(response.with("warning", "Some servers or databases could not be cleaned up remotely."));
    }

    Ok(response)
}

/// The server's install log as a download, or a warning when skyportd can't provide it.
pub async fn install_log(server: Server) -> laravel::Result<Response> {
    let Some(contents) = daemon::admin::install_log(&server).await else {
        return Ok(Redirect::back()
            .with("warning", "skyportd could not provide the install log for this server.")
            .into_response());
    };

    Ok(Response::new(contents)
        .with_header("content-type", "text/plain; charset=utf-8")
        .with_header("x-content-type-options", "nosniff")
        .with_header(
            "content-disposition",
            format!("attachment; filename=server-{}-install.log", server.id),
        ))
}

#[laravel::input]
struct ReinstallOptions {
    #[serde(default)]
    keep_files: bool,
}

pub async fn reinstall(user: Authenticated<User>, server: Server, request: Request) -> laravel::Result<Redirect> {
    let keep_files = request
        .parse::<ReinstallOptions>()
        .map(|opts| opts.keep_files)
        .unwrap_or(false);

    Ok(match daemon::admin::reinstall_server(&server, keep_files).await? {
        Ok(()) => {
            server_events::record(server.id, server_events::KIND_REINSTALL_REQUESTED, None, Some(user.id)).await?;
            let message = if keep_files {
                "Installer re-run requested. skyportd will keep existing files and run the cargo installer again."
            } else {
                "Server reinstall requested. skyportd will clear the server files and install it again."
            };
            success(message)
        }
        Err(message) => Redirect::back().with("warning", message),
    })
}
