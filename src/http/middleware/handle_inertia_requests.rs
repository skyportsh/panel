//! Inertia's root view and the props every page shares, as the PHP panel's
//! `HandleInertiaRequests` shares them.

use std::sync::LazyLock;

use laravel::inertia::{self, Props, RootPage, props};
use laravel::prelude::*;
use laravel::session::Session;
use laravel::view::Html;
use regex::Regex;
use serde_json::{Value, json};

use crate::models::{Server, ServerUser, User};
use crate::services::app_settings;
use crate::support::time::iso8601_opt;

static SERVER_PATH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/server/(\d+)").unwrap());

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let settings = app_settings::current().await?;
        let user: Option<User> = request.user().await?;
        let session = request.session()?.clone();
        let server_id = server_id_from_path(request.path());
        let sidebar_open = request.cookie("sidebar_state").is_none_or(|state| state == "true");
        let impersonating = session.has("impersonator_id");

        let access = match (&user, server_id) {
            (Some(user), Some(server_id)) => server_access(user, server_id).await?,
            _ => None,
        };
        let transfer = match (&access, server_id) {
            (Some(_), Some(server_id)) => match Server::find(server_id).await? {
                Some(server) => server.transfer_lock_state().await?.map(|state| json!(state)),
                None => None,
            },
            _ => None,
        };
        let switcher = match &user {
            Some(user) => server_switcher(user, server_id, &session).await?,
            None => Vec::new(),
        };

        let flash_session = session.clone();
        Ok(props! {
            name => settings.app_name(),
            auth => json!({ "user": user.as_ref().map(shared_user) }),
            flash => inertia::lazy(async move || {
                json!({
                    "info": flash_session.get::<String>("info"),
                    "success": flash_session.get::<String>("success"),
                    "warning": flash_session.get::<String>("warning"),
                })
            }),
            sidebarOpen => sidebar_open,
            impersonating => impersonating,
            announcement => settings.announcement(),
            announcementType => settings.announcement_type(),
            announcementDismissable => settings.announcement_dismissable(),
            announcementIcon => settings.announcement_icon(),
            themeCSS => settings.theme_css(None),
            layout => settings.layout(),
            serverTransfer => transfer,
            serverAccess => access,
            serverSwitcher => switcher,
        })
    }

    fn root_view(&self, page: &RootPage<'_>) -> laravel::Result<Html> {
        page.view("app").render()
    }

    fn error_page(&self) -> Option<&str> {
        Some("errors/error")
    }
}

/// The `auth.user` prop.
pub fn shared_user(user: &User) -> Value {
    json!({
        "id": user.id,
        "name": user.name,
        "email": user.email,
        "email_verified_at": iso8601_opt(user.email_verified_at.as_ref()),
        "is_admin": user.is_admin,
        "suspended_at": iso8601_opt(user.suspended_at.as_ref()),
        "two_factor_enabled": user.has_two_factor_secret(),
        "created_at": iso8601_opt(user.created_at.as_ref()),
        "updated_at": iso8601_opt(user.updated_at.as_ref()),
    })
}

/// The server ID of a `/server/{id}` page.
pub fn server_id_from_path(path: &str) -> Option<i64> {
    SERVER_PATH.captures(path).and_then(|captures| captures[1].parse().ok())
}

/// The `serverAccess` prop: what the user may do on the server page they are on.
pub async fn server_access(user: &User, server_id: i64) -> laravel::Result<Option<Value>> {
    let Some(server) = Server::find(server_id).await? else {
        return Ok(None);
    };

    if user.is_admin || server.user_id == user.id {
        return Ok(Some(json!({
            "isOwner": server.user_id == user.id,
            "isAdmin": user.is_admin,
            "canManageUsers": true,
            "permissions": ["*"],
        })));
    }

    let subuser =
        ServerUser::first_where(ServerUser::server_id.eq(server.id) & ServerUser::user_id.eq(user.id)).await?;

    Ok(subuser.map(|subuser| {
        json!({
            "isOwner": false,
            "isAdmin": false,
            "canManageUsers": false,
            "permissions": subuser.expanded_permissions(),
        })
    }))
}

const SWITCHER_SIZE: usize = 10;

/// The `serverSwitcher` prop: recently visited servers first, then the most recently updated,
/// ten in all. Visiting a server page records it in the session's `recent_server_ids`.
pub async fn server_switcher(user: &User, server_id: Option<i64>, session: &Session) -> laravel::Result<Vec<Value>> {
    let entry = |server: &Server| json!({ "id": server.id, "name": server.name, "status": server.status });

    let mut recent: Vec<i64> = session.get("recent_server_ids").unwrap_or_default();
    if let Some(visited) = server_id {
        recent.retain(|id| *id != visited);
        recent.insert(0, visited);
        recent.truncate(SWITCHER_SIZE);
        session.put("recent_server_ids", &recent);
    }

    // An admin looking at someone else's server sees that owner's servers.
    if user.is_admin
        && let Some(server_id) = server_id
        && let Some(server) = Server::find(server_id).await?
        && server.user_id != user.id
    {
        let servers = Server::query()
            .filter(Server::user_id.eq(server.user_id))
            .order_by(Server::updated_at.desc())
            .limit(SWITCHER_SIZE as u64)
            .get()
            .await?;
        return Ok(servers.iter().map(entry).collect());
    }

    let scope = if user.is_admin {
        None
    } else {
        let shared: Vec<i64> = ServerUser::query()
            .filter(ServerUser::user_id.eq(user.id))
            .get()
            .await?
            .into_iter()
            .map(|subuser| subuser.server_id)
            .collect();
        Some(Server::user_id.eq(user.id) | Server::id.is_in(shared))
    };
    let query = || match &scope {
        Some(scope) => Server::query().filter(scope.clone()),
        None => Server::query(),
    };

    let mut servers: Vec<Server> = Vec::new();
    if !recent.is_empty() {
        let mut fetched = query().filter(Server::id.is_in(&recent)).get().await?;
        fetched.sort_by_key(|server| recent.iter().position(|id| *id == server.id).unwrap_or(usize::MAX));
        servers = fetched;
    }

    let needed = SWITCHER_SIZE.saturating_sub(servers.len());
    if needed > 0 {
        let exclude: Vec<i64> = servers.iter().map(|server| server.id).collect();
        let mut more = query();
        if !exclude.is_empty() {
            more = more.filter(Server::id.is_not_in(exclude));
        }
        servers.extend(
            more.order_by(Server::updated_at.desc())
                .limit(needed as u64)
                .get()
                .await?,
        );
    }

    Ok(servers.iter().map(entry).collect())
}
