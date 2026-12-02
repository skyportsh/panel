//! Private networks between one owner's servers on a node (PHP's `ServerInterconnectService`).
//! Every change pushes the configuration of the servers whose membership changed to skyportd.

use laravel::db;
use laravel::model::create;

use crate::daemon;
use crate::http::handlers::invalid;
use crate::models::{Interconnect, Server, User};
use crate::services::server_access::is_owner_or_admin;

pub const OWNER_ONLY: &str = "Only the server owner or an administrator can manage interconnects.";
pub const FOREIGN_INTERCONNECT: &str = "This interconnect does not belong to this server's owner on this node.";
pub const FOREIGN_SERVER: &str = "The server must belong to the same owner and be on the same node.";

fn authorize_owner_or_admin(actor: &User, server: &Server) -> laravel::Result<()> {
    if is_owner_or_admin(actor, server) {
        Ok(())
    } else {
        Err(laravel::abort_with(403, OWNER_ONLY))
    }
}

/// A `422` unless the interconnect belongs to the server's owner on the server's node.
pub fn authorize_interconnect_access(server: &Server, interconnect: &Interconnect) -> laravel::Result<()> {
    if interconnect.user_id == server.user_id && interconnect.node_id == server.node_id {
        Ok(())
    } else {
        Err(laravel::abort_with(422, FOREIGN_INTERCONNECT))
    }
}

fn same_owner_and_node(server: &Server, target: &Server) -> laravel::Result<()> {
    if target.user_id == server.user_id && target.node_id == server.node_id {
        Ok(())
    } else {
        Err(laravel::abort_with(422, FOREIGN_SERVER))
    }
}

async fn locked_server(id: i64) -> laravel::Result<Server> {
    Server::query()
        .filter(Server::id.eq(id))
        .lock_for_update()
        .first()
        .await?
        .ok_or_else(|| laravel::abort(404))
}

async fn is_member(interconnect: &Interconnect, server_id: i64) -> laravel::Result<bool> {
    interconnect
        .servers()
        .query()
        .filter(Server::id.eq(server_id))
        .exists()
        .await
}

/// Deletes the interconnect when no server is left in it, and says whether it did.
async fn delete_if_empty(interconnect: Interconnect) -> laravel::Result<bool> {
    if interconnect.servers().query().count().await? == 0 {
        interconnect.delete().await?;
        return Ok(true);
    }

    Ok(false)
}

async fn sync_servers(ids: &[i64]) -> laravel::Result<()> {
    let mut ids = ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    for server in Server::query().filter(Server::id.is_in(ids)).get().await? {
        daemon::server::push(&server, None).await?;
    }

    Ok(())
}

/// Creates an interconnect named `name` for the server's owner and node, with the server in it.
/// A name already used on the node is a validation error on `name`.
pub async fn create(server: &Server, actor: &User, name: &str) -> laravel::Result<Interconnect> {
    let created = db::transaction(async |_tx| {
        let locked = locked_server(server.id).await?;
        authorize_owner_or_admin(actor, &locked)?;
        let taken = Interconnect::query()
            .filter(
                Interconnect::user_id.eq(locked.user_id)
                    & Interconnect::node_id.eq(locked.node_id)
                    & Interconnect::name.eq(name),
            )
            .exists()
            .await?;
        if taken {
            return Ok(None);
        }

        let interconnect = create!(Interconnect {
            user_id: locked.user_id,
            node_id: locked.node_id,
            name: name
        })
        .await?;
        interconnect.servers().attach(locked.id).await?;
        Ok(Some(interconnect))
    })
    .await?;

    let Some(interconnect) = created else {
        return Err(invalid(
            "name",
            "An interconnect with this name already exists on this node.",
        ));
    };
    sync_servers(&[server.id]).await?;

    Ok(interconnect)
}

/// Adds the server to the interconnect. Returns whether it was already a member.
pub async fn join(server: &Server, actor: &User, interconnect: &Interconnect) -> laravel::Result<bool> {
    let already_member = db::transaction(async |_tx| {
        let locked = locked_server(server.id).await?;
        authorize_owner_or_admin(actor, &locked)?;
        authorize_interconnect_access(&locked, interconnect)?;
        if is_member(interconnect, locked.id).await? {
            return Ok(true);
        }
        interconnect.servers().attach(locked.id).await?;
        Ok(false)
    })
    .await?;

    if !already_member {
        sync_servers(&[server.id]).await?;
    }

    Ok(already_member)
}

/// Takes the server out of the interconnect. Returns whether the interconnect was left empty and
/// deleted.
pub async fn leave(server: &Server, actor: &User, interconnect: Interconnect) -> laravel::Result<bool> {
    authorize_owner_or_admin(actor, server)?;
    authorize_interconnect_access(server, &interconnect)?;

    interconnect.servers().detach(server.id).await?;
    let deleted = delete_if_empty(interconnect).await?;
    sync_servers(&[server.id]).await?;

    Ok(deleted)
}

/// Adds another of the owner's servers on the node to the interconnect. Returns whether it was
/// already a member and its name.
pub async fn add_server(
    server: &Server,
    actor: &User,
    interconnect: &Interconnect,
    target_id: i64,
) -> laravel::Result<(bool, String)> {
    authorize_owner_or_admin(actor, server)?;
    authorize_interconnect_access(server, interconnect)?;

    let (already_member, name) = db::transaction(async |_tx| {
        let mut ids = vec![server.id, target_id];
        ids.sort_unstable();
        ids.dedup();
        let locked = Server::query()
            .filter(Server::id.is_in(ids))
            .order_by(Server::id)
            .lock_for_update()
            .get()
            .await?;
        let find = |id: i64| locked.iter().find(|candidate| candidate.id == id).cloned();
        let (Some(locked_server), Some(target)) = (find(server.id), find(target_id)) else {
            return Err(laravel::abort(404));
        };
        authorize_owner_or_admin(actor, &locked_server)?;
        authorize_interconnect_access(&locked_server, interconnect)?;
        same_owner_and_node(&locked_server, &target)?;

        if is_member(interconnect, target.id).await? {
            return Ok((true, target.name));
        }
        interconnect.servers().attach(target.id).await?;
        Ok((false, target.name))
    })
    .await?;

    if !already_member {
        sync_servers(&[target_id]).await?;
    }

    Ok((already_member, name))
}

/// Takes another of the owner's servers out of the interconnect. Returns whether the
/// interconnect was left empty and deleted.
pub async fn remove_server(
    server: &Server,
    actor: &User,
    interconnect: Interconnect,
    target_id: i64,
) -> laravel::Result<bool> {
    authorize_owner_or_admin(actor, server)?;
    authorize_interconnect_access(server, &interconnect)?;
    let target = Server::find(target_id).await?.ok_or_else(|| laravel::abort(404))?;
    same_owner_and_node(server, &target)?;

    interconnect.servers().detach(target.id).await?;
    let deleted = delete_if_empty(interconnect).await?;
    sync_servers(&[target.id]).await?;

    Ok(deleted)
}

/// Deletes the interconnect and updates every server that was in it.
pub async fn delete(server: &Server, actor: &User, interconnect: Interconnect) -> laravel::Result<()> {
    authorize_owner_or_admin(actor, server)?;
    authorize_interconnect_access(server, &interconnect)?;

    let members: Vec<i64> = interconnect
        .servers()
        .query()
        .get()
        .await?
        .into_iter()
        .map(|member| member.id)
        .collect();
    interconnect.delete().await?;
    sync_servers(&members).await
}
