//! The Client API's server subusers (the PHP panel's `Api\V1\Client\ServerUserController`), over
//! `services::server_subusers`. Subusers are listed by email only, never by account.

use std::collections::HashMap;

use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::{Value, json};

use super::resource;
use super::resources::server_user_attributes;
use super::server_access::{authorize_form_owner_or_admin, authorize_server_access, authorize_server_owner_or_admin};
use super::support::{Listing, collection_response, empty_response, not_found, paginate_query};
use crate::http::handlers::client::users::{AnySelected, KnownPermission};
use crate::http::handlers::invalid;
use crate::models::{Server, ServerUser};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::server_subusers::{self, OWNER_ONLY, effective_email};

pub const NOT_FOUND: &str = "The requested subuser could not be found.";
pub const SAVED: &str = "Subuser permissions saved. If an account matches this email address, access has been granted.";

/// The `{serverUser}` of the route: a `404` when it doesn't exist.
async fn find(id: i64) -> laravel::Result<ServerUser> {
    ServerUser::find(id).await?.ok_or_else(|| laravel::abort(404))
}

fn ensure_owned(server: &Server, subuser: &ServerUser) -> laravel::Result<()> {
    if subuser.server_id == server.id {
        Ok(())
    } else {
        Err(not_found(NOT_FOUND))
    }
}

/// The controller's checks: `user.read` on the server, then the owner or an admin with `permission`.
async fn authorize_manage(auth: &ApiAuth, server: &Server, permission: &str) -> laravel::Result<()> {
    authorize_server_access(auth, server, "user.read").await?;
    authorize_server_owner_or_admin(auth, server, permission, Some(OWNER_ONLY))
}

async fn attributes(subuser: &ServerUser) -> laravel::Result<Value> {
    Ok(server_user_attributes(subuser, &effective_email(subuser).await?))
}

/// `prepareForValidation`: the email trimmed and lowercased, and the permissions without blanks,
/// non-strings and duplicates.
fn prepare(request: &mut Request) {
    request.transform_input(|input| {
        if let Some(Value::String(email)) = input.get("email") {
            let email = email.trim().to_lowercase();
            input.insert("email".to_owned(), Value::String(email));
        }
        if let Some(Value::Array(permissions)) = input.get("permissions") {
            let mut unique: Vec<Value> = Vec::new();
            for permission in permissions {
                if permission.as_str().is_some_and(|permission| !permission.is_empty()) && !unique.contains(permission)
                {
                    unique.push(permission.clone());
                }
            }
            input.insert("permissions".to_owned(), Value::Array(unique));
        }
    });
}

fn permissions_of(permissions: Vec<Option<String>>) -> Vec<String> {
    permissions
        .into_iter()
        .flatten()
        .filter(|permission| !permission.is_empty())
        .collect()
}

/// `GET /api/v1/client/servers/{server}/users`: newest first.
pub async fn index(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "user.read").await?;

    let query = ServerUser::query()
        .filter(ServerUser::server_id.eq(server.id))
        .order_by(ServerUser::id.desc());
    let page = paginate_query(query, &request).await?;
    let subusers = match &page {
        Listing::Offset(page) => page.items(),
        Listing::Cursor(page) => page.items(),
        Listing::Plain(items) => items.as_slice(),
    };
    let mut emails = HashMap::new();
    for subuser in subusers {
        emails.insert(subuser.id, effective_email(subuser).await?);
    }

    Ok(collection_response(
        page,
        "subuser",
        |subuser| server_user_attributes(subuser, emails.get(&subuser.id).map_or("", String::as_str)),
        None,
    ))
}

/// `StoreServerUserRequest`, after [`prepare`].
#[laravel::input]
#[validate(anyone)]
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

/// `POST /api/v1/client/servers/{server}/users`: invites `email` with `permissions`.
pub async fn store(auth: ApiAuth, server: Server, mut request: Request) -> laravel::Result<Response> {
    authorize_form_owner_or_admin(&auth, &server, "user.create")?;
    prepare(&mut request);
    let input: StoreUser = request.validate().await?;
    authorize_manage(&auth, &server, "user.create").await?;

    let permissions = permissions_of(input.permissions);
    let subuser = server_subusers::add(&server, &auth.user, &input.email, &permissions)
        .await?
        .map_err(|message| invalid("email", message))?;

    Ok(resource(
        "subuser",
        attributes(&subuser).await?,
        StatusCode::CREATED,
        Some(json!({ "message": SAVED })),
    ))
}

/// `UpdateServerUserRequest`, after [`prepare`].
#[laravel::input]
#[validate(anyone)]
pub struct UpdateUser {
    #[validate(
        required.message("Please select at least one permission."),
        min_items(1).message("Please select at least one permission."),
        AnySelected,
        each(KnownPermission)
    )]
    permissions: Vec<Option<String>>,
}

/// `PATCH /api/v1/client/servers/{server}/users/{serverUser}`: replaces the permissions.
pub async fn update(
    auth: ApiAuth,
    server: Server,
    Params((_, subuser)): Params<(i64, i64)>,
    mut request: Request,
) -> laravel::Result<Response> {
    let subuser = find(subuser).await?;
    authorize_form_owner_or_admin(&auth, &server, "user.update")?;
    prepare(&mut request);
    let input: UpdateUser = request.validate().await?;
    authorize_manage(&auth, &server, "user.update").await?;
    ensure_owned(&server, &subuser)?;

    let updated = server_subusers::update(&server, &subuser, &permissions_of(input.permissions)).await?;

    Ok(resource("subuser", attributes(&updated).await?, StatusCode::OK, None))
}

/// `DELETE /api/v1/client/servers/{server}/users/{serverUser}`.
pub async fn destroy(
    auth: ApiAuth,
    server: Server,
    Params((_, subuser)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let subuser = find(subuser).await?;
    authorize_manage(&auth, &server, "user.delete").await?;
    ensure_owned(&server, &subuser)?;

    server_subusers::remove(&server, subuser).await?;

    Ok(empty_response())
}
