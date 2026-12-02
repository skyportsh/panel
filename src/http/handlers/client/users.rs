//! The subusers page (`ServerUsersController`): `user.read` may view it, only the server's owner
//! or an administrator may change who has access.

use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::{Field, InputValue, RuleError, ValidationRule};
use serde_json::{Value, json};

use crate::authorize_server_request;
use crate::http::handlers::invalid;
use crate::models::{Server, ServerUser, User};
use crate::services::server_access;
use crate::services::server_subusers::{self, OWNER_ONLY, effective_email};
use crate::support::time::iso8601;

pub async fn index(user: Authenticated<User>, server: Server) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("user.read")).await?;

    let mut subusers: Vec<Value> = Vec::new();
    for subuser in ServerUser::query()
        .filter(ServerUser::server_id.eq(server.id))
        .order_by(ServerUser::created_at.desc())
        .order_by(ServerUser::id.desc())
        .get()
        .await?
    {
        subusers.push(json!({
            "id": subuser.id,
            "email": effective_email(&subuser).await?,
            "permissions": subuser.expanded_permissions(),
            "created_at": subuser.created_at.as_ref().map(iso8601),
        }));
    }

    Ok(inertia::render(
        "server/users",
        props! {
            availablePermissions => ServerUser::available_permissions(),
            canManage => server_access::is_owner_or_admin(&user, &server),
            isOwner => user.id == server.user_id,
            permissionGroups => ServerUser::permission_groups(),
            server => json!({
                "id": server.id,
                "name": server.name,
                "status": server.status,
                "user_id": server.user_id,
            }),
            subusers => subusers,
        },
    )
    .into_response())
}

/// Each permission must be one a subuser can hold (empty entries are dropped later, as PHP's
/// `prepareForValidation` does).
pub struct KnownPermission;

impl ValidationRule for KnownPermission {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match field.value.and_then(|value| value.as_str()) {
            Some(permission) if permission.is_empty() || ServerUser::available_permissions().contains(&permission) => {
                Ok(())
            }
            _ => Err(RuleError::invalid("One or more selected permissions are invalid.")),
        }
    }
}

/// PHP drops blank permissions before validating, so a list of only blanks fails `required`.
pub struct AnySelected;

impl ValidationRule for AnySelected {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let any = match field.value {
            Some(InputValue::Array(items)) => items
                .iter()
                .any(|item| item.as_str().is_some_and(|permission| !permission.is_empty())),
            _ => true,
        };
        if any {
            Ok(())
        } else {
            Err(RuleError::invalid("Please select at least one permission."))
        }
    }
}

/// The selected permissions without blanks.
fn selected(permissions: Vec<Option<String>>) -> Vec<String> {
    permissions
        .into_iter()
        .flatten()
        .filter(|permission| !permission.is_empty())
        .collect()
}

#[laravel::input]
pub struct StoreUser {
    #[validate(
        required.message("Please enter an email address."),
        email.message("Please enter a valid email address."),
        max_length(255)
    )]
    email: String,
    #[validate(
        required.message("Please select at least one permission."),
        min_items(1).message("Please select at least one permission."),
        AnySelected,
        each(KnownPermission)
    )]
    permissions: Vec<Option<String>>,
}
authorize_server_request!(StoreUser, owner_or_admin);

pub async fn store(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<StoreUser>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("user.read")).await?;
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;
    let permissions = selected(input.permissions);

    match server_subusers::add(&server, &user, &input.email, &permissions).await? {
        Ok(_) => Ok(Redirect::back()
            .with(
                "success",
                "Subuser permissions saved. If an account matches this email address, access has been granted.",
            )
            .into_response()),
        Err(message) => Err(invalid("email", message)),
    }
}

#[laravel::input]
pub struct UpdateUser {
    #[validate(
        required.message("Please select at least one permission."),
        min_items(1).message("Please select at least one permission."),
        AnySelected,
        each(KnownPermission)
    )]
    permissions: Vec<Option<String>>,
}
authorize_server_request!(UpdateUser, owner_or_admin);

async fn find(id: i64) -> laravel::Result<ServerUser> {
    ServerUser::find(id).await?.ok_or_else(|| laravel::abort(404))
}

pub async fn update(
    user: Authenticated<User>,
    server: Server,
    Params((_, subuser)): Params<(i64, i64)>,
    Valid(input): Valid<UpdateUser>,
) -> laravel::Result<Response> {
    let subuser = find(subuser).await?;
    server_access::authorize(&user, &server, Some("user.read")).await?;
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;
    let permissions = selected(input.permissions);
    server_subusers::update(&server, &subuser, &permissions).await?;

    Ok(Redirect::back().with("success", "Permissions updated.").into_response())
}

pub async fn destroy(
    user: Authenticated<User>,
    server: Server,
    Params((_, subuser)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let subuser = find(subuser).await?;
    server_access::authorize(&user, &server, Some("user.read")).await?;
    server_access::authorize_owner_or_admin(&user, &server, OWNER_ONLY)?;
    server_subusers::remove(&server, subuser).await?;

    Ok(Redirect::back()
        .with("success", "User removed from this server.")
        .into_response())
}
