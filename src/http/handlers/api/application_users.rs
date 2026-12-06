//! The Application API's users (the PHP panel's `Api\V1\Application\UserController`): listing,
//! creating, changing, suspending and deleting accounts. Administrators, admin rights, passwords
//! and email addresses are guarded by the `root.manage_admins` and `root.manage_passwords`
//! permissions, checked before the body is validated where PHP does.

use laravel::hash::Password;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{Rule, Rules, Sometimes, ValidatesRequest};
use serde_json::json;

use super::resource;
use super::resources::{UserExtras, application_user_attributes};
use super::support::{collection_response, empty_response, error_response, paginate_query, query_filled, query_param};
use crate::http::handlers::admin::php_boolean;
use crate::models::User;
use crate::services::api_key_authentication::ApiAuth;
use crate::services::{api_keys, server_subusers, user_deletion, user_sessions};

const ESCALATION: &str = "PrivilegeEscalationDenied";
const SELF_ACTION: &str = "SelfActionForbidden";
const MANAGE_ADMINS: &str = "root.manage_admins";
const MANAGE_PASSWORDS: &str = "root.manage_passwords";

fn denied(detail: &str, field: &str) -> Response {
    error_response(ESCALATION, StatusCode::FORBIDDEN, detail, Some(field))
}

fn self_action(detail: &str, field: &str) -> Response {
    error_response(SELF_ACTION, StatusCode::UNPROCESSABLE_ENTITY, detail, Some(field))
}

/// A user as the show and write endpoints return it, with `servers_count` when `counted`.
async fn user_resource(user: &User, counted: bool) -> laravel::Result<serde_json::Value> {
    let servers_count = if counted {
        Some(
            crate::models::Server::query()
                .filter(crate::models::Server::user_id.eq(user.id))
                .count()
                .await?,
        )
    } else {
        None
    };
    Ok(application_user_attributes(
        user,
        UserExtras {
            servers_count,
            ..UserExtras::default()
        },
    ))
}

/// `GET /api/v1/application/users`: every user by ID with their server and key counts, filtered by
/// `?search=` (name or email), `?admin_only=` and `?suspended=`; `?include=api_keys` adds the keys.
pub async fn index(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let with_keys = super::support::requested_includes(&request, &["api_keys"]).contains(&"api_keys");

    let mut query = User::query()
        .with_count((User::servers, User::api_keys))
        .order_by(User::id.asc());
    if with_keys {
        query = query.with(User::api_keys);
    }
    if let Some(search) = query_filled(&request, "search") {
        query = query.filter(User::name.contains(&search) | User::email.contains(&search));
    }
    if php_boolean(query_param(&request, "admin_only").as_deref()) {
        query = query.filter(User::is_admin.eq(true));
    }
    if php_boolean(query_param(&request, "suspended").as_deref()) {
        query = query.filter(User::suspended_at.is_not_null());
    }

    let page = paginate_query(query, &request).await?;
    Ok(collection_response(
        page,
        "user",
        |user| {
            application_user_attributes(
                user,
                UserExtras {
                    servers_count: Some(user.servers.count()),
                    api_keys_count: Some(user.api_keys.count()),
                    api_keys: with_keys.then(|| &*user.api_keys),
                },
            )
        },
        None,
    ))
}

/// `StoreUserRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct StoreUser {
    #[validate(required, max_length(255))]
    name: String,
    #[validate(required, email, max_length(255), unique(User::email))]
    email: String,
    #[validate(required, password)]
    password: Password,
    #[serde(default)]
    is_admin: bool,
}

/// `POST /api/v1/application/users`: an already verified account. An administrator needs
/// `root.manage_admins`.
pub async fn store(auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: StoreUser = request.validate().await?;
    if input.is_admin && !auth.key.has_permission(MANAGE_ADMINS) {
        return Ok(denied(
            "Creating an administrator user requires the root.manage_admins permission.",
            "is_admin",
        ));
    }

    let user = create!(User {
        name: input.name,
        email: input.email.trim().to_lowercase(),
        password: input.password,
        is_admin: input.is_admin,
        email_verified_at: laravel::now(),
    })
    .await?;
    // PHP fires `Verified`, whose listener links the user's pending server invitations.
    server_subusers::link_pending_invitations(&user).await?;

    Ok(resource(
        "user",
        application_user_attributes(&user, UserExtras::default()),
        StatusCode::CREATED,
        None,
    ))
}

/// `GET /api/v1/application/users/{user}`.
pub async fn show(_auth: ApiAuth, user: User) -> laravel::Result<Response> {
    Ok(resource(
        "user",
        user_resource(&user, true).await?,
        StatusCode::OK,
        None,
    ))
}

/// The inline rules of `update`: every field may be left out.
#[laravel::input]
pub struct UpdateUser {
    #[validate(required, max_length(255))]
    name: Sometimes<String>,
    #[validate(required, email, max_length(255))]
    email: Sometimes<String>,
    #[validate(required, password)]
    password: Sometimes<Password>,
    is_admin: Sometimes<bool>,
}

impl ValidatesRequest for UpdateUser {
    async fn authorize(_request: &Request) -> laravel::Result<bool> {
        Ok(true)
    }

    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let user: User = request.model("user").await?;
        Ok(rules.field("email", [Rule::unique(User::email).ignore(user.id)]))
    }
}

/// `PATCH /api/v1/application/users/{user}`. Administrators, admin rights, passwords and email
/// addresses need the root permissions; an administrator's email and password can't be changed
/// here at all. A new email must be verified again, and a new email or password revokes the
/// user's sessions.
pub async fn update(auth: ApiAuth, mut request: Request) -> laravel::Result<Response> {
    let user: User = request.model("user").await?;
    if user.is_admin && !auth.key.has_permission(MANAGE_ADMINS) {
        return Ok(denied(
            "Modifying an administrator account requires the root.manage_admins permission.",
            "user",
        ));
    }

    request.transform_input(|input| {
        if let Some(serde_json::Value::String(email)) = input.get("email") {
            let email = email.trim().to_lowercase();
            input.insert("email".to_owned(), json!(email));
        }
    });
    let input: UpdateUser = request.validate().await?;

    if let Some(is_admin) = input.is_admin.present()
        && *is_admin != user.is_admin
        && !auth.key.has_permission(MANAGE_ADMINS)
    {
        return Ok(denied(
            "Changing administrator privileges requires the root.manage_admins permission.",
            "is_admin",
        ));
    }
    let password = input.password.present();
    if password.is_some() && !auth.key.has_permission(MANAGE_PASSWORDS) {
        return Ok(denied(
            "Resetting user passwords via the API requires the root.manage_passwords permission.",
            "password",
        ));
    }
    let email = input.email.present().cloned();
    let email_changed = email
        .as_ref()
        .is_some_and(|email| email.to_lowercase() != user.email.to_lowercase());
    if email_changed && !auth.key.has_permission(MANAGE_PASSWORDS) {
        return Ok(denied(
            "Changing a user email address via the API requires the root.manage_passwords permission.",
            "email",
        ));
    }
    if user.has_protected_credentials() && (email_changed || password.is_some()) {
        return Ok(denied(
            "Administrator email addresses and passwords, including former administrators', can only be changed by that user from their account settings.",
            if email_changed { "email" } else { "password" },
        ));
    }
    if input.is_admin.present() == Some(&false) && user.id == auth.user.id {
        return Ok(self_action(
            "You cannot revoke your own administrator privileges.",
            "is_admin",
        ));
    }

    let mut updated = user.clone();
    if let Some(name) = input.name.present() {
        update!(updated { name: name.clone() }).await?;
    }
    if let Some(email) = email {
        update!(updated { email: email }).await?;
    }
    if let Some(password) = password {
        let hash = laravel::hash::make(password.as_str()).await?;
        update!(updated { password: hash }).await?;
    }
    if let Some(is_admin) = input.is_admin.present() {
        update!(updated { is_admin: *is_admin }).await?;
        if user.is_admin && !*is_admin {
            update!(updated {
                admin_revoked_at: laravel::now().timestamp()
            })
            .await?;
        }
    }
    if email_changed {
        update!(updated {
            email_verified_at: None::<laravel::time::Timestamp>
        })
        .await?;
    }
    if email_changed {
        user_sessions::revoke_all_for_email_change(user.id, None, &user.email).await?;
    } else if password.is_some() {
        user_sessions::revoke_all(user.id, None).await?;
    }
    if password.is_some() {
        crate::services::passkeys::remove_all(user.id).await?;
    }
    api_keys::flush_cache_for_user(user.id).await?;

    let fresh = User::find_or_fail(user.id).await?;
    Ok(resource(
        "user",
        application_user_attributes(&fresh, UserExtras::default()),
        StatusCode::OK,
        None,
    ))
}

/// `POST /api/v1/application/users/{user}/suspend`: never the key's own owner.
pub async fn suspend(auth: ApiAuth, user: User) -> laravel::Result<Response> {
    if user.is_admin && !auth.key.has_permission(MANAGE_ADMINS) {
        return Ok(denied(
            "Suspending an administrator account requires the root.manage_admins permission.",
            "user",
        ));
    }
    if user.id == auth.user.id {
        return Ok(self_action("You cannot suspend yourself.", "user"));
    }

    let mut updated = user.clone();
    update!(updated {
        suspended_at: laravel::now()
    })
    .await?;
    api_keys::flush_cache_for_user(user.id).await?;

    let fresh = User::find_or_fail(user.id).await?;
    Ok(resource(
        "user",
        application_user_attributes(&fresh, UserExtras::default()),
        StatusCode::OK,
        None,
    ))
}

/// `POST /api/v1/application/users/{user}/unsuspend`.
pub async fn unsuspend(auth: ApiAuth, user: User) -> laravel::Result<Response> {
    if user.is_admin && !auth.key.has_permission(MANAGE_ADMINS) {
        return Ok(denied(
            "Unsuspending an administrator account requires the root.manage_admins permission.",
            "user",
        ));
    }

    let mut updated = user.clone();
    update!(updated {
        suspended_at: None::<laravel::time::Timestamp>
    })
    .await?;
    api_keys::flush_cache_for_user(user.id).await?;

    let fresh = User::find_or_fail(user.id).await?;
    Ok(resource(
        "user",
        application_user_attributes(&fresh, UserExtras::default()),
        StatusCode::OK,
        None,
    ))
}

/// `DELETE /api/v1/application/users/{user}`: deletes the account with its servers (removed from
/// their nodes). `204`, or `200` with a warning when a node couldn't remove a server.
pub async fn destroy(auth: ApiAuth, user: User) -> laravel::Result<Response> {
    if user.is_admin && !auth.key.has_permission(MANAGE_ADMINS) {
        return Ok(denied(
            "Deleting an administrator account requires the root.manage_admins permission.",
            "user",
        ));
    }
    if user.id == auth.user.id {
        return Ok(self_action("You cannot delete yourself.", "user"));
    }

    let result = user_deletion::delete(&user).await?;
    if result.remote_failures > 0 {
        return Ok(resource(
            "user_deletion",
            json!({
                "deleted": true,
                "deleted_servers": result.deleted_servers,
                "remote_failures": result.remote_failures,
                "warning": "Some servers owned by this user could not be removed from skyportd automatically.",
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
pub struct BulkDestroyUsers {
    #[validate(required, min_items(1), max_items(100), each(required, exists(User::id)))]
    ids: Vec<i64>,
}

/// `DELETE /api/v1/application/users/bulk`: deletes the listed users, never the key's owner.
/// Administrators among them need `root.manage_admins`.
pub async fn bulk_destroy(auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: BulkDestroyUsers = request.validate().await?;
    let mut ids: Vec<i64> = input.ids.into_iter().filter(|id| *id != auth.user.id).collect();
    ids.sort_unstable();
    ids.dedup();

    if !ids.is_empty()
        && !auth.key.has_permission(MANAGE_ADMINS)
        && User::query()
            .filter(User::id.is_in(&ids) & User::is_admin.eq(true))
            .exists()
            .await?
    {
        return Ok(denied(
            "Deleting administrator accounts requires the root.manage_admins permission.",
            "ids",
        ));
    }

    let result = user_deletion::delete_by_ids(&ids).await?;
    Ok(resource(
        "bulk_user_deletion",
        json!({
            "deleted_users": result.deleted_users,
            "deleted_servers": result.deleted_servers,
            "remote_failures": result.remote_failures,
        }),
        StatusCode::OK,
        None,
    ))
}
