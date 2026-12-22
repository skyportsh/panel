//! `/home`, the server list (`HomeController@index`).

use std::collections::HashMap;

use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::models::{Allocation, Server, ServerUser, User};
use crate::routes::path;
use crate::support::time::iso8601_opt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServerSort {
    NameAsc,
    NameDesc,
    CreatedDesc,
    CreatedAsc,
}

impl ServerSort {
    pub(crate) fn parse(value: Option<&str>, default: Self) -> Self {
        match value {
            Some("name_asc") => Self::NameAsc,
            Some("name_desc") => Self::NameDesc,
            Some("created_desc") => Self::CreatedDesc,
            Some("created_asc") => Self::CreatedAsc,
            _ => default,
        }
    }

    pub(crate) fn resolve(query: Option<&str>, cookie: Option<&str>, default: Self) -> Self {
        let raw = query.filter(|value| !value.is_empty()).or(cookie);
        Self::parse(raw, default)
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::NameAsc => "name_asc",
            Self::NameDesc => "name_desc",
            Self::CreatedDesc => "created_desc",
            Self::CreatedAsc => "created_asc",
        }
    }
}

#[laravel::query]
pub struct HomeQuery {
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    search: Option<String>,
    #[serde(default)]
    sort: Option<String>,
}

#[laravel::auth::page(home)]
pub async fn index(user: Authenticated<User>, query: Query<HomeQuery>, request: Request) -> laravel::Result<Response> {
    let scope = query.scope.clone().unwrap_or_default();
    let search = query.search.clone().unwrap_or_default();
    let remembered_sort = request.cookie("home_server_sort");
    let sort = ServerSort::resolve(query.sort.as_deref(), remembered_sort.as_deref(), ServerSort::NameAsc);
    let remembered = request.cookie("home_server_scope");
    let show_all = user.is_admin && (scope == "all" || (scope.is_empty() && remembered.as_deref() == Some("all")));

    let mut servers = Server::query();
    if !show_all {
        let shared: Vec<i64> = ServerUser::query()
            .filter(ServerUser::user_id.eq(user.id))
            .get()
            .await?
            .into_iter()
            .map(|subuser| subuser.server_id)
            .collect();
        servers = servers.filter(Server::user_id.eq(user.id) | Server::id.is_in(shared));
    }
    if !search.is_empty() {
        if show_all {
            let owners: Vec<i64> = User::query()
                .filter(User::name.contains(search.as_str()))
                .get()
                .await?
                .into_iter()
                .map(|owner| owner.id)
                .collect();
            servers = servers.filter(Server::name.contains(search.as_str()) | Server::user_id.is_in(owners));
        } else {
            servers = servers.filter(Server::name.contains(search.as_str()));
        }
    }
    let servers = match sort {
        ServerSort::NameAsc => servers.order_by(Server::name.asc()).order_by(Server::id.asc()),
        ServerSort::NameDesc => servers.order_by(Server::name.desc()).order_by(Server::id.desc()),
        ServerSort::CreatedDesc => servers.order_by(Server::created_at.desc()).order_by(Server::id.desc()),
        ServerSort::CreatedAsc => servers.order_by(Server::created_at.asc()).order_by(Server::id.asc()),
    };
    let page = servers.paginate(10).await?.with_query_string();

    let ids: Vec<i64> = page.items().iter().map(|server| server.id).collect();
    let allocation_ids: Vec<i64> = page.items().iter().filter_map(|server| server.allocation_id).collect();
    let owner_ids: Vec<i64> = page.items().iter().map(|server| server.user_id).collect();
    let allocations: HashMap<i64, Allocation> = Allocation::query()
        .filter(Allocation::id.is_in(allocation_ids))
        .get()
        .await?
        .into_iter()
        .map(|a| (a.id, a))
        .collect();
    let owners: HashMap<i64, User> = User::query()
        .filter(User::id.is_in(owner_ids))
        .get()
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    let subusers: HashMap<i64, ServerUser> = ServerUser::query()
        .filter(ServerUser::server_id.is_in(ids) & ServerUser::user_id.eq(user.id))
        .get()
        .await?
        .into_iter()
        .map(|subuser| (subuser.server_id, subuser))
        .collect();

    let page = page.map(|server: Server| -> Value {
        let is_owner = server.user_id == user.id;
        let closed = server.is_suspended() && !user.is_admin;
        let full_access = (is_owner || user.is_admin) && !closed;
        let subuser = subusers.get(&server.id);
        let owner = owners.get(&server.user_id);
        json!({
            "allocation": server.allocation_id.and_then(|id| allocations.get(&id)).map(|allocation| json!({
                "bind_ip": allocation.bind_ip,
                "ip_alias": allocation.ip_alias,
                "port": allocation.port,
            })),
            "can_console": !closed && (full_access || subuser.is_some_and(|subuser| subuser.has_permission("control.console"))),
            "cpu_limit": server.cpu_limit,
            "created_at": iso8601_opt(server.created_at.as_ref()),
            "entry_url": entry_url(server.id, full_access, subuser),
            "id": server.id,
            "is_owner": is_owner,
            "is_suspended": server.is_suspended(),
            "memory_mib": server.memory_mib,
            "name": server.name,
            "status": server.status,
            "user": { "id": server.user_id, "name": owner.map(|owner| owner.name.clone()) },
        })
    });

    Ok(inertia::render(
        "dashboard",
        props! {
            filters => json!({
                "scope": if show_all { "all" } else { "mine" },
                "search": search,
                "sort": sort.as_str(),
            }),
            servers => page,
        },
    )
    .into_response())
}

/// The first server page the user may open.
pub fn entry_url(server_id: i64, full_access: bool, subuser: Option<&ServerUser>) -> String {
    if full_access || subuser.is_some_and(|subuser| subuser.has_permission("control.console")) {
        return path("client.servers.console", &[&server_id]);
    }
    let pages = [
        ("file.read", "client.servers.files"),
        ("backup.read", "client.servers.backups"),
        ("database.read", "client.servers.databases"),
        ("allocation.read", "client.servers.allocations"),
        ("firewall.read", "client.servers.firewall"),
        ("settings.read", "client.servers.settings"),
        ("user.read", "client.servers.users"),
        ("activity.read", "client.servers.activity"),
    ];
    pages
        .iter()
        .find(|(permission, _)| subuser.is_some_and(|subuser| subuser.has_permission(permission)))
        .map_or_else(
            || path("client.servers.console", &[&server_id]),
            |(_, name)| path(name, &[&server_id]),
        )
}

#[cfg(test)]
mod tests {
    use super::ServerSort;

    #[test]
    fn server_sort_parses_known_values_and_falls_back_to_default() {
        assert_eq!(
            ServerSort::parse(Some("name_asc"), ServerSort::CreatedDesc),
            ServerSort::NameAsc
        );
        assert_eq!(
            ServerSort::parse(Some("name_desc"), ServerSort::NameAsc),
            ServerSort::NameDesc
        );
        assert_eq!(
            ServerSort::parse(Some("created_desc"), ServerSort::NameAsc),
            ServerSort::CreatedDesc
        );
        assert_eq!(
            ServerSort::parse(Some("created_asc"), ServerSort::NameAsc),
            ServerSort::CreatedAsc
        );
        assert_eq!(
            ServerSort::parse(Some("invalid"), ServerSort::NameAsc),
            ServerSort::NameAsc
        );
        assert_eq!(
            ServerSort::parse(None, ServerSort::CreatedDesc),
            ServerSort::CreatedDesc
        );
    }

    #[test]
    fn server_sort_round_trips_strings() {
        for sort in [
            ServerSort::NameAsc,
            ServerSort::NameDesc,
            ServerSort::CreatedDesc,
            ServerSort::CreatedAsc,
        ] {
            assert_eq!(ServerSort::parse(Some(sort.as_str()), ServerSort::NameAsc), sort);
        }
    }

    #[test]
    fn server_sort_resolves_query_before_cookie_and_default() {
        assert_eq!(
            ServerSort::resolve(Some("name_desc"), Some("created_desc"), ServerSort::NameAsc),
            ServerSort::NameDesc
        );
        assert_eq!(
            ServerSort::resolve(None, Some("created_desc"), ServerSort::NameAsc),
            ServerSort::CreatedDesc
        );
        assert_eq!(
            ServerSort::resolve(Some(""), Some("created_asc"), ServerSort::NameAsc),
            ServerSort::CreatedAsc
        );
        assert_eq!(
            ServerSort::resolve(Some("invalid"), Some("created_desc"), ServerSort::NameAsc),
            ServerSort::NameAsc
        );
        assert_eq!(
            ServerSort::resolve(None, Some("invalid"), ServerSort::CreatedDesc),
            ServerSort::CreatedDesc
        );
        assert_eq!(
            ServerSort::resolve(None, None, ServerSort::CreatedDesc),
            ServerSort::CreatedDesc
        );
    }
}
