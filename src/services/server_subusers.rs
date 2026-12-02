//! Server subusers. Area B ports the rest of the PHP panel's `ServerSubuserService` here.

use laravel::auth::MustVerifyEmail;
use laravel::db;
use laravel::model::{create, update};
use serde_json::{Map, json};

use crate::http::middleware::AuditContext;
use crate::models::{Server, ServerUser, User};

/// Links invitations sent to the user's verified email to their account, skipping servers they
/// own or already belong to. Returns how many were linked.
pub async fn link_pending_invitations(user: &User) -> laravel::Result<u64> {
    if !user.has_verified_email() {
        return Ok(0);
    }
    let email = user.email.trim().to_lowercase();
    if email.is_empty() {
        return Ok(0);
    }
    let (id, now) = (user.id, laravel::now().timestamp());

    // The already-linked list goes through a derived table because MySQL can't read the table an
    // UPDATE writes in a plain subquery.
    db::query!(
        "update server_users set user_id = {id}, updated_at = {now}
         where user_id is null and email = {email}
           and server_id not in (select server_id from (select server_id from server_users where user_id = {id}) linked)
           and server_id in (select servers.id from servers where servers.user_id <> {id})"
    )
    .update()
    .await
}

pub const OWNER_ONLY: &str = "Only the server owner or an admin can manage users.";
pub const FOREIGN_SUBUSER: &str = "This user does not belong to this server.";

fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

/// The permissions without duplicates, in the order given.
fn unique(permissions: &[String]) -> Vec<String> {
    let mut unique: Vec<String> = Vec::with_capacity(permissions.len());
    for permission in permissions {
        if !unique.contains(permission) {
            unique.push(permission.clone());
        }
    }
    unique
}

/// The address a subuser is listed under: their account's email once linked.
pub async fn effective_email(subuser: &ServerUser) -> laravel::Result<String> {
    let linked = match subuser.user_id {
        Some(user_id) => User::find(user_id).await?.map(|user| user.email),
        None => None,
    };

    Ok(normalize_email(&linked.unwrap_or_else(|| subuser.email.clone())))
}

fn audit(server: &Server, details: serde_json::Value, action: Option<&str>) {
    let mut context = Map::new();
    context.insert("server_id".into(), json!(server.id));
    context.insert("server_name".into(), json!(server.name));
    if let serde_json::Value::Object(details) = details {
        context.extend(details);
    }
    AuditContext::put(context, action);
}

/// Gives `email` access to the server with `permissions`. An account with that verified address
/// is linked now; otherwise the invitation waits until one is. Returns the error to show on
/// `email` when the address is the actor's own, the owner's, or already listed.
pub async fn add(
    server: &Server,
    actor: &User,
    email: &str,
    permissions: &[String],
) -> laravel::Result<Result<ServerUser, &'static str>> {
    let email = normalize_email(email);
    let permissions = unique(permissions);

    let (outcome, target, created) = db::transaction(async |_tx| {
        let locked = Server::query()
            .filter(Server::id.eq(server.id))
            .lock_for_update()
            .first()
            .await?
            .ok_or_else(|| laravel::abort(404))?;
        if !(actor.is_admin || actor.id == locked.user_id) {
            return Err(laravel::abort_with(403, OWNER_ONLY));
        }

        let target = User::first_where(User::email.eq(email.as_str()))
            .await?
            .filter(|user| normalize_email(&user.email) == email);
        if email == normalize_email(&actor.email) {
            return Ok(("self_rejected", target, None));
        }
        if target.as_ref().is_some_and(|user| user.id == locked.user_id) {
            return Ok(("owner_rejected", target, None));
        }
        let listed = match &target {
            Some(user) => ServerUser::email.eq(email.as_str()) | ServerUser::user_id.eq(user.id),
            None => ServerUser::email.eq(email.as_str()),
        };
        if ServerUser::query()
            .filter(ServerUser::server_id.eq(locked.id) & listed)
            .exists()
            .await?
        {
            return Ok(("duplicate_rejected", target, None));
        }

        let linked = target
            .as_ref()
            .filter(|user| user.has_verified_email())
            .map(|user| user.id);
        let subuser = create!(ServerUser {
            server_id: locked.id,
            user_id: linked,
            email: email.as_str(),
            permissions: json!(permissions),
        })
        .await?;
        Ok(("created", target, Some(subuser)))
    })
    .await?;

    audit(
        server,
        json!({
            "server_user_id": created.as_ref().map(|subuser| subuser.id),
            "target_email": email,
            "permissions": permissions,
            "outcome": outcome,
            "admin_audit": {
                "target_user_id": target.as_ref().map(|user| user.id),
                "account_matched": target.is_some(),
            },
        }),
        (outcome != "created").then_some("Rejected server subuser request"),
    );

    Ok(match (outcome, created) {
        (_, Some(subuser)) => Ok(subuser),
        ("self_rejected", _) => Err("You cannot add yourself as a subuser."),
        ("owner_rejected", _) => Err("You cannot add the server owner as a subuser."),
        _ => Err("This email address has already been added to this server."),
    })
}

/// Replaces a subuser's permissions.
pub async fn update(server: &Server, subuser: &ServerUser, permissions: &[String]) -> laravel::Result<ServerUser> {
    if subuser.server_id != server.id {
        return Err(laravel::abort_with(422, FOREIGN_SUBUSER));
    }
    let permissions = unique(permissions);

    let (updated, previous) = db::transaction(async |_tx| {
        let mut locked = ServerUser::query()
            .filter(ServerUser::id.eq(subuser.id))
            .lock_for_update()
            .first()
            .await?
            .ok_or_else(|| laravel::abort(404))?;
        if locked.server_id != server.id {
            return Err(laravel::abort_with(422, FOREIGN_SUBUSER));
        }
        let previous = locked.expanded_permissions();
        update!(locked {
            permissions: json!(permissions)
        })
        .await?;
        Ok((locked, previous))
    })
    .await?;

    audit(
        server,
        json!({
            "server_user_id": updated.id,
            "target_email": effective_email(&updated).await?,
            "previous_permissions": previous,
            "permissions": permissions,
            "outcome": "updated",
            "admin_audit": {
                "target_user_id": updated.user_id,
                "account_matched": updated.user_id.is_some(),
            },
        }),
        None,
    );

    Ok(updated)
}

/// Takes a subuser's access away.
pub async fn remove(server: &Server, subuser: ServerUser) -> laravel::Result<()> {
    if subuser.server_id != server.id {
        return Err(laravel::abort_with(422, FOREIGN_SUBUSER));
    }
    let target_email = effective_email(&subuser).await?;
    let removed = subuser.expanded_permissions();
    let (id, user_id) = (subuser.id, subuser.user_id);
    subuser.delete().await?;

    audit(
        server,
        json!({
            "server_user_id": id,
            "target_email": target_email,
            "removed_permissions": removed,
            "outcome": "removed",
            "admin_audit": { "target_user_id": user_id, "account_matched": user_id.is_some() },
        }),
        None,
    );

    Ok(())
}
