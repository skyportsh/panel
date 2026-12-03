//! The Client API's interconnects (the PHP panel's `Api\V1\Client\ServerInterconnectController`),
//! over `services::server_interconnects`. Reading needs `settings.read` on the server; managing
//! needs its owner or an admin.

use std::collections::HashSet;

use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::json;

use super::resource;
use super::resources::{interconnect_attributes, interconnect_servers};
use super::server_access::{KEY_NOT_SCOPED, authorize_form_owner_or_admin, authorize_server_owner_or_admin};
use super::support::{collection_response, empty_response, forbidden, not_found};
use crate::models::{Interconnect, Server, ServerUser};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::server_access;
use crate::services::server_interconnects::{self, OWNER_ONLY};

pub const NOT_FOUND: &str = "The requested interconnect could not be found.";
pub const SERVER_NOT_FOUND: &str = "The requested server could not be found.";
pub const TARGET_NOT_SCOPED: &str = "This API key is not authorized to access the target server.";

/// The `{interconnect}` of the route: a `404` when it doesn't exist.
async fn find(id: i64) -> laravel::Result<Interconnect> {
    Interconnect::find(id).await?.ok_or_else(|| laravel::abort(404))
}

/// `ensureOwnedInterconnect`: a `404` unless it's the server owner's on the server's node.
fn ensure_owned(server: &Server, interconnect: &Interconnect) -> laravel::Result<()> {
    if interconnect.user_id == server.user_id && interconnect.node_id == server.node_id {
        Ok(())
    } else {
        Err(not_found(NOT_FOUND))
    }
}

/// The interconnect with its visible servers, as `object`, with optional `meta`.
async fn respond(
    auth: &ApiAuth,
    interconnect: &Interconnect,
    server: &Server,
    status: StatusCode,
    meta: Option<serde_json::Value>,
) -> laravel::Result<Response> {
    let servers: Vec<Server> = interconnect_servers(interconnect)
        .await?
        .into_iter()
        .filter(|member| auth.key.allows_server(member.id))
        .collect();

    Ok(resource(
        "interconnect",
        interconnect_attributes(interconnect, Some(&servers), Some(server.id)),
        status,
        meta,
    ))
}

/// `GET /api/v1/client/servers/{server}/networking/interconnect`: the owner's interconnects on the
/// server's node, by name, with their servers visible to both the API key and the user.
pub async fn index(auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    if !auth.key.allows_server(server.id) {
        return Err(forbidden(KEY_NOT_SCOPED));
    }
    if !(auth.key.has_permission("interconnect.read") || auth.key.has_permission("settings.read")) {
        return Err(forbidden(
            "This API key lacks the required permission (interconnect.read or settings.read).",
        ));
    }
    server_access::authorize(&auth.user, &server, Some("settings.read")).await?;

    let is_owner_or_admin = server_access::is_owner_or_admin(&auth.user, &server);
    let accessible_ids: HashSet<i64> = if is_owner_or_admin {
        HashSet::new()
    } else {
        ServerUser::query()
            .filter(ServerUser::user_id.eq(auth.user.id))
            .get()
            .await?
            .into_iter()
            .map(|subuser| subuser.server_id)
            .collect()
    };

    let interconnects = Interconnect::query()
        .filter(Interconnect::user_id.eq(server.user_id) & Interconnect::node_id.eq(server.node_id))
        .order_by(Interconnect::name)
        .get()
        .await?;
    let mut visible = Vec::with_capacity(interconnects.len());
    for interconnect in interconnects {
        let all_members = interconnect_servers(&interconnect).await?;
        let is_member = all_members.iter().any(|member| member.id == server.id);
        if !is_owner_or_admin && !is_member {
            continue;
        }
        let members: Vec<Server> = all_members
            .into_iter()
            .filter(|member| {
                auth.key.allows_server(member.id)
                    && (is_owner_or_admin || member.id == server.id || accessible_ids.contains(&member.id))
            })
            .collect();
        if auth.key.allowed_servers.is_some() && !is_member && members.is_empty() {
            continue;
        }
        visible.push((interconnect, members));
    }

    Ok(collection_response(
        visible,
        "interconnect",
        |(interconnect, servers)| interconnect_attributes(interconnect, Some(servers.as_slice()), Some(server.id)),
        None,
    ))
}

/// `StoreInterconnectRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct StoreInterconnect {
    #[validate(
        required.message("Please enter a network name."),
        max_length(64),
        regex(r"^[a-zA-Z0-9_-]+$").message("The name may only contain letters, numbers, dashes, and underscores.")
    )]
    name: String,
}

/// `POST /api/v1/client/servers/{server}/networking/interconnect`: a new interconnect with the
/// server in it.
pub async fn store(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_form_owner_or_admin(&auth, &server, "interconnect.create")?;
    let input: StoreInterconnect = request.validate().await?;
    authorize_server_owner_or_admin(&auth, &server, "interconnect.create", Some(OWNER_ONLY))?;

    let interconnect = server_interconnects::create(&server, &auth.user, &input.name).await?;

    respond(&auth, &interconnect, &server, StatusCode::CREATED, None).await
}

/// Ensures every current member of `interconnect` is within the API key's `allowed_servers` scope.
async fn ensure_members_scoped(auth: &ApiAuth, interconnect: &Interconnect) -> laravel::Result<()> {
    if auth.key.allowed_servers.is_none() {
        return Ok(());
    }
    for member in interconnect_servers(interconnect).await? {
        if !auth.key.allows_server(member.id) {
            return Err(forbidden(TARGET_NOT_SCOPED));
        }
    }

    Ok(())
}

/// The checks every membership change starts with: the key and the user may manage the server's
/// interconnects with `permission`, the interconnect is the owner's on the node, and every member
/// server is within the API key's scope.
async fn managed(
    auth: &ApiAuth,
    server: &Server,
    interconnect: i64,
    permission: &str,
) -> laravel::Result<Interconnect> {
    authorize_server_owner_or_admin(auth, server, permission, Some(OWNER_ONLY))?;
    let interconnect = find(interconnect).await?;
    ensure_owned(server, &interconnect)?;
    ensure_members_scoped(auth, &interconnect).await?;

    Ok(interconnect)
}

/// `POST ../interconnect/{interconnect}/join`: adds the server (`meta.already_member`).
pub async fn join(
    auth: ApiAuth,
    server: Server,
    Params((_, interconnect)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let interconnect = managed(&auth, &server, interconnect, "interconnect.update").await?;

    let already_member = server_interconnects::join(&server, &auth.user, &interconnect).await?;

    respond(
        &auth,
        &interconnect,
        &server,
        StatusCode::OK,
        Some(json!({ "already_member": already_member })),
    )
    .await
}

/// `POST ../interconnect/{interconnect}/leave`: takes the server out, deleting the interconnect
/// when it's left empty.
pub async fn leave(
    auth: ApiAuth,
    server: Server,
    Params((_, interconnect)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let interconnect = managed(&auth, &server, interconnect, "interconnect.update").await?;
    let interconnect_id = interconnect.id;

    let deleted = server_interconnects::leave(&server, &auth.user, interconnect).await?;

    Ok(resource(
        "interconnect_membership",
        json!({
            "interconnect_id": interconnect_id,
            "server_id": server.id,
            "deleted_empty_interconnect": deleted,
        }),
        StatusCode::OK,
        None,
    ))
}

#[laravel::input]
#[validate(anyone)]
pub struct TargetServer {
    #[validate(required, min_value(1))]
    server_id: i64,
}

/// The `server_id` of the body: another of the owner's servers on the node (`404` otherwise) that
/// the key may reach (`403` otherwise).
async fn target_server(auth: &ApiAuth, server: &Server, request: &Request) -> laravel::Result<Server> {
    let input: TargetServer = request.validate().await?;
    let target = Server::query()
        .filter(
            Server::id.eq(input.server_id) & Server::user_id.eq(server.user_id) & Server::node_id.eq(server.node_id),
        )
        .first()
        .await?
        .ok_or_else(|| not_found(SERVER_NOT_FOUND))?;
    if !auth.key.allows_server(target.id) {
        return Err(forbidden(TARGET_NOT_SCOPED));
    }

    Ok(target)
}

/// `POST ../interconnect/{interconnect}/add-server`: adds another of the owner's servers
/// (`meta.already_member`).
pub async fn add_server(
    auth: ApiAuth,
    server: Server,
    Params((_, interconnect)): Params<(i64, i64)>,
    request: Request,
) -> laravel::Result<Response> {
    let interconnect = managed(&auth, &server, interconnect, "interconnect.update").await?;
    let target = target_server(&auth, &server, &request).await?;

    let (already_member, _) = server_interconnects::add_server(&server, &auth.user, &interconnect, target.id).await?;

    respond(
        &auth,
        &interconnect,
        &server,
        StatusCode::OK,
        Some(json!({ "already_member": already_member })),
    )
    .await
}

/// `POST ../interconnect/{interconnect}/remove-server`: takes another of the owner's servers out,
/// deleting the interconnect when it's left empty.
pub async fn remove_server(
    auth: ApiAuth,
    server: Server,
    Params((_, interconnect)): Params<(i64, i64)>,
    request: Request,
) -> laravel::Result<Response> {
    let interconnect = managed(&auth, &server, interconnect, "interconnect.update").await?;
    let target = target_server(&auth, &server, &request).await?;
    let interconnect_id = interconnect.id;

    let deleted = server_interconnects::remove_server(&server, &auth.user, interconnect, target.id).await?;

    Ok(resource(
        "interconnect_membership",
        json!({
            "interconnect_id": interconnect_id,
            "removed_server_id": target.id,
            "deleted_empty_interconnect": deleted,
        }),
        StatusCode::OK,
        None,
    ))
}

/// `DELETE ../interconnect/{interconnect}`: deletes it and updates every server that was in it.
pub async fn destroy(
    auth: ApiAuth,
    server: Server,
    Params((_, interconnect)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let interconnect = managed(&auth, &server, interconnect, "interconnect.delete").await?;

    server_interconnects::delete(&server, &auth.user, interconnect).await?;

    Ok(empty_response())
}
