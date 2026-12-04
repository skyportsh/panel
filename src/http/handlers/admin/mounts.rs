//! `/admin/mounts`: host directories admins bind into servers (Pterodactyl's mounts).

use laravel::inertia::{self, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::{Rule, Rules, ValidatesRequest};
use serde_json::{Value, json};

use super::{RecordTab, record_tab, search_term, success, success_leaving};
use crate::http::handlers::invalid;
use crate::models::{Mount, Server};
use crate::routes::path;
use crate::services::server_mounts;
use crate::support::time::iso8601_opt;

const MOUNT_TABS: [&str; 4] = ["overview", "settings", "servers", "danger"];

#[laravel::query]
pub struct MountFilters {
    search: Option<String>,
}

fn resource(mount: &Mount, servers_count: usize) -> Value {
    json!({
        "id": mount.id,
        "name": mount.name,
        "description": mount.description,
        "source": mount.source,
        "target": mount.target,
        "read_only": mount.read_only,
        "servers_count": servers_count,
        "created_at": iso8601_opt(mount.created_at.as_ref()),
        "updated_at": iso8601_opt(mount.updated_at.as_ref()),
    })
}

pub async fn index(Query(filters): Query<MountFilters>) -> laravel::Result<Response> {
    let search = search_term(filters.search.as_ref());

    let mounts = Mount::query()
        .with_count(Mount::servers)
        .filter(
            search.map(|term| Mount::name.contains(term) | Mount::source.contains(term) | Mount::target.contains(term)),
        )
        .order_by(Mount::name.asc())
        .paginate(10)
        .await?
        .with_query_string()
        .map(|mount: Mount| -> Value { resource(&mount, usize::try_from(mount.servers.count()).unwrap_or_default()) });

    Ok(inertia::render(
        "admin/mounts",
        props! {
            mounts => mounts,
            filters => json!({ "search": filters.search.clone().unwrap_or_default() }),
        },
    )
    .into_response())
}

/// A mount's page: its paths and the servers it is attached to.
pub async fn show(mount: Mount, Query(query): Query<RecordTab>) -> laravel::Result<Response> {
    let ids = server_mounts::server_ids(&mount).await?;
    let servers = Server::query()
        .with(Server::node)
        .filter(Server::id.is_in(&ids))
        .order_by(Server::name.asc())
        .get()
        .await?;
    let servers: Vec<Value> = servers
        .iter()
        .map(|server| {
            json!({
                "id": server.id,
                "name": server.name,
                "node": server.node.name.clone(),
                "status": server.status,
            })
        })
        .collect();

    Ok(inertia::render(
        "admin/mounts/show",
        props! {
            mount => resource(&mount, servers.len()),
            servers => servers,
            tab => record_tab(query.tab.as_deref(), &MOUNT_TABS),
        },
    )
    .into_response())
}

fn check_paths(source: &str, target: &str) -> laravel::Result<()> {
    if let Some(problem) = server_mounts::path_problem(source, "host path") {
        return Err(invalid("source", &problem));
    }
    if let Some(problem) = server_mounts::target_problem(target) {
        return Err(invalid("target", &problem));
    }
    Ok(())
}

#[laravel::input]
#[validate(authenticated)]
pub struct StoreMount {
    #[validate(
        required.message("Please enter a name for the mount."),
        max_length(255),
        unique(Mount::name).message("Another mount already has that name.")
    )]
    name: String,
    #[validate(max_length(1000))]
    description: Option<String>,
    #[validate(required.message("Please enter the path on the node."), max_length(255))]
    source: String,
    #[validate(required.message("Please enter the path inside the container."), max_length(255))]
    target: String,
    #[serde(default)]
    read_only: bool,
}

pub async fn store(Valid(input): Valid<StoreMount>) -> laravel::Result<Redirect> {
    check_paths(&input.source, &input.target)?;
    let mount = create!(Mount {
        name: input.name.trim(),
        description: input.description.filter(|description| !description.trim().is_empty()),
        source: input.source.trim(),
        target: input.target.trim().trim_end_matches('/'),
        read_only: input.read_only,
    })
    .await?;

    Ok(Redirect::to(path("admin.mounts.show", &[&mount.id])).with("success", "Mount created."))
}

#[laravel::input]
pub struct UpdateMount {
    #[validate(required.message("Please enter a name for the mount."), max_length(255))]
    name: String,
    #[validate(max_length(1000))]
    description: Option<String>,
    #[validate(required.message("Please enter the path on the node."), max_length(255))]
    source: String,
    #[validate(required.message("Please enter the path inside the container."), max_length(255))]
    target: String,
    #[serde(default)]
    read_only: bool,
}

impl ValidatesRequest for UpdateMount {
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        request.authenticated().await
    }

    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let mount: Mount = request.model("mount").await?;

        Ok(rules.field(
            "name",
            [Rule::unique(Mount::name)
                .ignore(mount.id)
                .message("Another mount already has that name.")],
        ))
    }
}

/// Saves the mount and tells the nodes of the servers using it; they apply it on next start.
pub async fn update(mut mount: Mount, Valid(input): Valid<UpdateMount>) -> laravel::Result<Redirect> {
    check_paths(&input.source, &input.target)?;
    update!(mount {
        name: input.name.trim(),
        description: input.description.filter(|description| !description.trim().is_empty()),
        source: input.source.trim(),
        target: input.target.trim().trim_end_matches('/'),
        read_only: input.read_only,
    })
    .await?;
    server_mounts::resync(server_mounts::server_ids(&mount).await?).await?;

    Ok(success(
        "Mount updated. Servers using it pick the change up when they next start.",
    ))
}

pub async fn destroy(mount: Mount, request: Request) -> laravel::Result<Redirect> {
    let servers = server_mounts::server_ids(&mount).await?;
    Mount::query().filter(Mount::id.eq(mount.id)).delete().await?;
    server_mounts::resync(servers).await?;

    Ok(success_leaving(
        &request,
        &path("admin.mounts.show", &[&mount.id]),
        &path("admin.mounts.index", &[]),
        "Mount deleted.",
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct AttachMount {
    #[validate(required.message("Choose a mount."), exists(Mount::id))]
    mount_id: i64,
}

/// `POST /admin/servers/{server}/mounts`: attaches a mount to the server.
pub async fn attach(server: Server, Valid(input): Valid<AttachMount>) -> laravel::Result<Redirect> {
    let mount = Mount::find_or_fail(input.mount_id).await?;
    if server_mounts::attach(&server, &mount).await? {
        return Ok(success("That mount is already attached."));
    }

    Ok(success(format!(
        "{} attached. The server uses it from its next start.",
        mount.name
    )))
}

/// `DELETE /admin/servers/{server}/mounts/{mount}`: detaches a mount from the server.
pub async fn detach(server: Server, Params((_, mount)): Params<(i64, i64)>) -> laravel::Result<Redirect> {
    let mount = Mount::find_or_fail(mount).await?;
    server_mounts::detach(&server, &mount).await?;

    Ok(success(format!("{} detached.", mount.name)))
}
