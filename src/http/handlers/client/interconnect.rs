//! The interconnect page and its private networks (`ServerInterconnectController`). Viewing
//! needs `settings.read`; managing needs the server's owner or an administrator.

use std::collections::HashSet;

use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::{Value, json};

use super::server_summary;
use crate::authorize_server_request;
use crate::models::{Interconnect, Server, ServerUser, User};
use crate::services::server_access;
use crate::services::server_interconnects::{self, OWNER_ONLY};

fn server_entry(server: &Server) -> Value {
    json!({ "id": server.id, "name": server.name, "status": server.status })
}

pub async fn index(user: Authenticated<User>, server: Server) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("settings.read")).await?;

    let can_manage = server_access::is_owner_or_admin(&user, &server);
    let accessible_ids: HashSet<i64> = if can_manage {
        HashSet::new()
    } else {
        ServerUser::query()
            .filter(ServerUser::user_id.eq(user.id))
            .get()
            .await?
            .into_iter()
            .map(|subuser| subuser.server_id)
            .collect()
    };

    let mut interconnects = Vec::new();
    for interconnect in Interconnect::query()
        .filter(Interconnect::user_id.eq(server.user_id) & Interconnect::node_id.eq(server.node_id))
        .order_by(Interconnect::name)
        .order_by(Interconnect::id)
        .get()
        .await?
    {
        let members = interconnect.servers().query().order_by(Server::id).get().await?;
        let is_member = members.iter().any(|member| member.id == server.id);
        if !can_manage && !is_member {
            continue;
        }
        let visible_members: Vec<Value> = members
            .iter()
            .filter(|member| can_manage || member.id == server.id || accessible_ids.contains(&member.id))
            .map(server_entry)
            .collect();
        interconnects.push(json!({
            "id": interconnect.id,
            "name": interconnect.name,
            "servers": visible_members,
            "is_member": is_member,
        }));
    }
    let eligible: Vec<Value> = if can_manage {
        Server::query()
            .filter(Server::user_id.eq(server.user_id) & Server::node_id.eq(server.node_id))
            .order_by(Server::name)
            .order_by(Server::id)
            .get()
            .await?
            .iter()
            .map(server_entry)
            .collect()
    } else {
        Vec::new()
    };

    Ok(inertia::render(
        "server/networking/interconnect",
        props! {
            canManage => can_manage,
            eligibleServers => eligible,
            interconnects => interconnects,
            isOwner => user.id == server.user_id,
            server => server_summary(&server),
        },
    )
    .into_response())
}

#[laravel::input]
pub struct StoreInterconnect {
    #[validate(
        required.message("Please enter a network name."),
        max_length(64),
        regex(r"^[a-zA-Z0-9_-]+$").message("The name may only contain letters, numbers, dashes, and underscores.")
    )]
    name: String,
}
authorize_server_request!(StoreInterconnect, owner_or_admin);

pub async fn store(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<StoreInterconnect>,
) -> laravel::Result<Response> {
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;
    server_interconnects::create(&server, &user, &input.name).await?;

    Ok(Redirect::back()
        .with("success", "Interconnect created.")
        .into_response())
}

async fn find(id: i64) -> laravel::Result<Interconnect> {
    Interconnect::find(id).await?.ok_or_else(|| laravel::abort(404))
}

pub async fn join(
    user: Authenticated<User>,
    server: Server,
    Params((_, interconnect)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let interconnect = find(interconnect).await?;
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;

    let message = if server_interconnects::join(&server, &user, &interconnect).await? {
        "Already a member."
    } else {
        "Joined interconnect."
    };

    Ok(Redirect::back().with("success", message).into_response())
}

pub async fn leave(
    user: Authenticated<User>,
    server: Server,
    Params((_, interconnect)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let interconnect = find(interconnect).await?;
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;

    let message = if server_interconnects::leave(&server, &user, interconnect).await? {
        "Left and deleted empty interconnect."
    } else {
        "Left interconnect."
    };

    Ok(Redirect::back().with("success", message).into_response())
}

#[laravel::input]
pub struct TargetServer {
    #[validate(required, exists(Server::id))]
    server_id: i64,
}
authorize_server_request!(TargetServer, owner_or_admin);

pub async fn add_server(
    user: Authenticated<User>,
    server: Server,
    Params((_, interconnect)): Params<(i64, i64)>,
    Valid(input): Valid<TargetServer>,
) -> laravel::Result<Response> {
    let interconnect = find(interconnect).await?;
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;

    let (already_member, name) =
        server_interconnects::add_server(&server, &user, &interconnect, input.server_id).await?;
    let message = if already_member {
        "Server is already a member.".to_owned()
    } else {
        format!("{name} added to interconnect.")
    };

    Ok(Redirect::back().with("success", message).into_response())
}

pub async fn remove_server(
    user: Authenticated<User>,
    server: Server,
    Params((_, interconnect)): Params<(i64, i64)>,
    Valid(input): Valid<TargetServer>,
) -> laravel::Result<Response> {
    let interconnect = find(interconnect).await?;
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;

    let message = if server_interconnects::remove_server(&server, &user, interconnect, input.server_id).await? {
        "Server removed and empty interconnect deleted."
    } else {
        "Server removed from interconnect."
    };

    Ok(Redirect::back().with("success", message).into_response())
}

pub async fn destroy(
    user: Authenticated<User>,
    server: Server,
    Params((_, interconnect)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let interconnect = find(interconnect).await?;
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;
    server_interconnects::delete(&server, &user, interconnect).await?;

    Ok(Redirect::back()
        .with("success", "Interconnect deleted.")
        .into_response())
}
