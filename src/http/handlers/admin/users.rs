//! `/admin/users` (`UsersController`): the user list, account changes, suspension,
//! impersonation and deletion.

use laravel::auth::{Auth, Authenticated, EmailVerification};
use laravel::hash::Password;
use laravel::inertia::{self, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::session::Session;
use laravel::validation::{Rule, Rules, ValidatesRequest};
use serde_json::{Value, json};

use super::{RecordTab, back_with_error, counted, php_boolean, record_tab, search_term, success, success_leaving};
use crate::models::{Node, Server, User};
use crate::routes::path;
use crate::services::{api_keys, two_factor, user_deletion, user_sessions};
use crate::support::time::iso8601_opt;

/// The session key that marks an impersonated session with the admin behind it.
pub const IMPERSONATOR_KEY: &str = "impersonator_id";

/// The session key that binds an impersonated session to the impersonating admin's
/// `remember_token` so credential rotation invalidates active impersonation sessions.
pub const IMPERSONATOR_TOKEN_KEY: &str = "impersonator_token";

pub(crate) fn is_valid_impersonator(admin: &User, token: Option<&str>) -> bool {
    admin.is_admin && !admin.is_suspended() && admin.remember_token.as_ref().map(|t| t.as_str()) == token
}

/// The guard's "remember me" cookie, which must not carry the admin's identity into an
/// impersonated session.
const REMEMBER_COOKIE: &str = "remember_web";

#[laravel::query]
pub struct UserFilters {
    search: Option<String>,
    admin_only: Option<String>,
}

pub async fn index(Query(filters): Query<UserFilters>) -> laravel::Result<Response> {
    let search = search_term(filters.search.as_ref());
    let admin_only = php_boolean(filters.admin_only.as_deref());

    let users = User::query()
        .filter(search.map(|term| User::name.contains(term) | User::email.contains(term)))
        .filter(admin_only.then(|| User::is_admin.eq(true)))
        .order_by(User::updated_at.desc())
        .order_by(User::id.desc())
        .paginate(10)
        .await?
        .with_query_string()
        .map(|user: User| admin_user(&user));

    Ok(inertia::render(
        "admin/users",
        props! {
            users => users,
            filters => json!({ "search": filters.search.clone().unwrap_or_default(), "admin_only": admin_only }),
        },
    )
    .into_response())
}

/// A user as the PHP model serializes it (`toArray()` without the hidden columns).
pub fn admin_user(user: &User) -> Value {
    json!({
        "id": user.id,
        "name": user.name,
        "email": user.email,
        "email_verified_at": iso8601_opt(user.email_verified_at.as_ref()),
        "is_admin": user.is_admin,
        "suspended_at": iso8601_opt(user.suspended_at.as_ref()),
        "two_factor_confirmed_at": iso8601_opt(user.two_factor_confirmed_at.as_ref()),
        "created_at": iso8601_opt(user.created_at.as_ref()),
        "updated_at": iso8601_opt(user.updated_at.as_ref()),
    })
}

/// The tabs of a user's record page.
const USER_TABS: [&str; 4] = ["overview", "settings", "servers", "danger"];

/// `GET /admin/users/{user}`: the user's record page, with the servers they own.
pub async fn show(target: User, Query(query): Query<RecordTab>) -> laravel::Result<Response> {
    let servers = Server::query()
        .filter(Server::user_id.eq(target.id))
        .order_by(Server::id.asc())
        .get()
        .await?;
    let node_ids: Vec<i64> = servers.iter().map(|server| server.node_id).collect();
    let nodes = Node::query().filter(Node::id.is_in(node_ids)).get().await?;
    let servers: Vec<Value> = servers
        .iter()
        .map(|server| {
            json!({
                "id": server.id,
                "name": server.name,
                "status": server.status,
                "memory_mib": server.memory_mib,
                "disk_mib": server.disk_mib,
                "cpu_limit": server.cpu_limit,
                "node": nodes.iter().find(|node| node.id == server.node_id).map(|node| node.name.clone()),
            })
        })
        .collect();

    let mut user = admin_user(&target);
    user["two_factor_enabled"] = json!(target.has_enabled_two_factor());
    user["credentials_protected"] = json!(target.has_protected_credentials());

    Ok(inertia::render(
        "admin/users/show",
        props! {
            user => user,
            servers => servers,
            tab => record_tab(query.tab.as_deref(), &USER_TABS),
        },
    )
    .into_response())
}

#[laravel::input]
#[validate(authenticated)]
pub struct StoreUser {
    #[validate(required, max_length(255))]
    name: String,
    #[validate(required, email, max_length(255), unique(User::email))]
    #[transform(lowercase)]
    email: String,
    #[validate(required, password)]
    password: Password,
    #[serde(default)]
    is_admin: bool,
}

/// Creates an account that is already verified, as the PHP panel marks it, and links the
/// server invitations waiting for its email (PHP's `Verified` listener).
pub async fn store(Valid(input): Valid<StoreUser>) -> laravel::Result<Redirect> {
    let user = create!(User {
        name: input.name,
        email: input.email,
        password: input.password,
        is_admin: input.is_admin,
        email_verified_at: laravel::now(),
    })
    .await?;
    crate::services::server_subusers::link_pending_invitations(&user).await?;

    Ok(success("User created."))
}

/// The PHP panel's `UpdateUserRequest`: the email is trimmed and lowercased, and an
/// administrator's email can't be changed here, so an admin (or a hijacked admin session) can't
/// redirect another admin's password resets (6650560).
#[laravel::input]
pub struct UpdateUser {
    #[validate(required, max_length(255))]
    name: String,
    #[validate(required, email, max_length(255))]
    #[transform(lowercase)]
    email: String,
}

impl ValidatesRequest for UpdateUser {
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        request.authenticated().await
    }

    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let target: User = request.model("user").await?;

        Ok(rules.field("email", [Rule::unique(User::email).ignore(target.id)]))
    }
}

pub async fn update(
    acting: Authenticated<User>,
    verification: EmailVerification<User>,
    mut target: User,
    Valid(input): Valid<UpdateUser>,
) -> laravel::Result<Redirect> {
    let email = input.email.trim().to_owned();
    let email_changed = email != target.email.to_lowercase();

    if target.has_protected_credentials() && email_changed {
        let message = if target.id == acting.id {
            "Change your own email address from your profile settings."
        } else {
            "You cannot change the email address of another administrator or former administrator."
        };
        return Err(crate::http::handlers::invalid("email", message));
    }

    if email_changed {
        let previous_email = target.email.clone();
        update!(target {
            name: input.name,
            email: email,
            email_verified_at: None,
        })
        .await?;
        user_sessions::revoke_all_for_email_change(target.id, None, &previous_email).await?;
        verification.send_link(&target).await?;
    } else {
        update!(target {
            name: input.name,
            email: email
        })
        .await?;
    }
    api_keys::flush_cache_for_user(target.id).await?;

    Ok(success("User updated."))
}

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateUserPassword {
    #[validate(required, password, confirmed)]
    password: Password,
}

/// Sets a new password for the user, signs every one of their sessions out and removes their
/// passkeys.
/// An administrator's or former administrator's password can only be changed by that user.
pub async fn update_password(
    acting: Authenticated<User>,
    mut target: User,
    Valid(input): Valid<UpdateUserPassword>,
) -> laravel::Result<Redirect> {
    if target.has_protected_credentials() {
        let message = if target.id == acting.id {
            "Change your own password from your profile settings."
        } else {
            "You cannot set the password of another administrator or former administrator."
        };
        return Err(crate::http::handlers::invalid("password", message));
    }

    update!(target {
        password: input.password
    })
    .await?;
    user_sessions::revoke_all(target.id, None).await?;
    crate::services::passkeys::remove_all(target.id).await?;

    Ok(success(
        "Password updated. The user has been signed out everywhere and their passkeys were removed.",
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateUserRole {
    #[serde(default)]
    is_admin: bool,
}

/// Grants or revokes administrator access. Admins can't change their own role, so the panel
/// can't lose its last administrator this way. A changed role revokes the user's sessions and keys'
/// cached verification, so the change takes effect at once.
pub async fn update_role(
    acting: Authenticated<User>,
    mut target: User,
    Valid(input): Valid<UpdateUserRole>,
) -> laravel::Result<Redirect> {
    if target.id == acting.id {
        return Ok(back_with_error("is_admin", "You cannot change your own role."));
    }
    if target.is_admin == input.is_admin {
        return Ok(success("Role unchanged."));
    }

    update!(target {
        is_admin: input.is_admin
    })
    .await?;
    if !input.is_admin {
        update!(target {
            admin_revoked_at: laravel::now().timestamp()
        })
        .await?;
    }
    user_sessions::revoke_all(target.id, None).await?;

    Ok(success(if input.is_admin {
        format!("{} is now an administrator.", target.name)
    } else {
        format!("{} is no longer an administrator.", target.name)
    }))
}

/// Turns two-factor authentication off for a user who lost their device.
pub async fn reset_two_factor(target: User) -> laravel::Result<Redirect> {
    if !target.has_two_factor_secret() {
        return Ok(back_with_error(
            "two_factor",
            "Two-factor authentication is not enabled for this user.",
        ));
    }

    two_factor::disable(&target).await?;
    user_sessions::revoke_all(target.id, None).await?;

    Ok(success(format!(
        "Two-factor authentication has been reset for {}.",
        target.name
    )))
}

pub async fn suspend(acting: Authenticated<User>, mut target: User) -> laravel::Result<Redirect> {
    if target.id == acting.id {
        return Ok(back_with_error("suspend", "You cannot suspend yourself."));
    }

    update!(target {
        suspended_at: laravel::now()
    })
    .await?;
    api_keys::flush_cache_for_user(target.id).await?;

    Ok(success(format!("{} has been suspended.", target.name)))
}

pub async fn unsuspend(mut target: User) -> laravel::Result<Redirect> {
    update!(target {
        suspended_at: None::<laravel::time::Timestamp>
    })
    .await?;
    api_keys::flush_cache_for_user(target.id).await?;

    Ok(success(format!("{} has been unsuspended.", target.name)))
}

/// Signs in as a regular, active user. The admin's session is invalidated first, so nothing it
/// held (a password confirmation, an intended URL, recent servers) carries over, and the admin's
/// remember cookie is dropped.
pub async fn impersonate(
    auth: Auth<User>,
    acting: Authenticated<User>,
    session: Session,
    target: User,
) -> laravel::Result<Response> {
    let refusal = if session.has(IMPERSONATOR_KEY) {
        Some("You are already impersonating a user.")
    } else if target.id == acting.id {
        Some("You cannot impersonate yourself.")
    } else if target.is_admin {
        Some("You cannot impersonate another administrator.")
    } else if target.is_suspended() {
        Some("You cannot impersonate a suspended user.")
    } else {
        None
    };
    if let Some(message) = refusal {
        return Ok(back_with_error("impersonate", message).into_response());
    }

    let impersonator_id = acting.id;
    let impersonator_token = acting.remember_token.as_ref().map(|token| token.as_str().to_owned());
    session.invalidate()?;
    auth.login(&target).await?;
    session.put(IMPERSONATOR_KEY, impersonator_id);
    if let Some(token) = impersonator_token {
        session.put(IMPERSONATOR_TOKEN_KEY, token);
    }
    session.regenerate_token()?;

    Ok(inertia::location(path("home", &[]))?.without_cookie(REMEMBER_COOKIE))
}

/// Ends an impersonation and signs the admin back in, or signs out when the admin behind it is
/// gone, demoted, suspended, or has rotated credentials. Either way the impersonated user's
/// remember token stays, so their own devices keep working.
pub async fn stop_impersonating(auth: Auth<User>, session: Session) -> laravel::Result<Response> {
    let Some(admin_id) = session.pull::<i64>(IMPERSONATOR_KEY) else {
        return Ok(redirect!(crate::http::handlers::home::index).into_response());
    };
    let impersonator_token = session.pull::<String>(IMPERSONATOR_TOKEN_KEY);

    let admin = User::find(admin_id).await?;
    let Some(admin) = admin.filter(|admin| is_valid_impersonator(admin, impersonator_token.as_deref())) else {
        session.invalidate()?;
        session.regenerate_token()?;
        return Ok(inertia::location(path("login", &[]))?.without_cookie(REMEMBER_COOKIE));
    };

    session.invalidate()?;
    auth.login(&admin).await?;
    session.regenerate_token()?;

    Ok(inertia::location(path("admin.users.index", &[]))?.into_response())
}

pub async fn destroy(acting: Authenticated<User>, target: User, request: Request) -> laravel::Result<Redirect> {
    if target.id == acting.id {
        return Ok(back_with_error("delete", "You cannot delete yourself."));
    }

    let result = user_deletion::delete_by_ids(&[target.id]).await?;
    let response = success_leaving(
        &request,
        &path("admin.users.show", &[&target.id]),
        &path("admin.users.index", &[]),
        format!("{} has been deleted.", target.name),
    );
    if result.remote_failures > 0 {
        return Ok(response.with(
            "warning",
            "Some servers owned by this user could not be removed from skyportd automatically. They may still exist on the node until reconciled.",
        ));
    }

    Ok(response)
}

#[laravel::input]
#[validate(authenticated)]
pub struct BulkDestroyUsers {
    #[validate(required, each(exists(User::id)))]
    ids: Vec<i64>,
}

/// Deletes the chosen users, never the admin doing it.
pub async fn bulk_destroy(
    acting: Authenticated<User>,
    Valid(input): Valid<BulkDestroyUsers>,
) -> laravel::Result<Redirect> {
    let ids: Vec<i64> = input.ids.into_iter().filter(|id| *id != acting.id).collect();

    let result = user_deletion::delete_by_ids(&ids).await?;
    let response = success(format!("{} deleted.", counted(result.deleted_users, "user", "users")));
    if result.remote_failures > 0 {
        return Ok(response.with(
            "warning",
            "Some servers owned by the deleted users could not be removed from skyportd automatically. They may still exist on the node until reconciled.",
        ));
    }

    Ok(response)
}
