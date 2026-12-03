//! The Application API's audit log (the PHP panel's `Api\V1\Application\ActivityController`):
//! every user's activity, unredacted, with the user who did it.

use std::collections::HashMap;

use laravel::db::Condition;
use laravel::prelude::*;
use serde_json::json;

use super::activity_attributes;
use super::support::{Listing, collection_response, paginate_query, query_filled};
use crate::models::{User, UserActivity};
use crate::services::api_key_authentication::ApiAuth;

const AUTH_ROUTES: [&str; 10] = [
    "login.store",
    "logout",
    "password.confirm.store",
    "two-factor.confirm",
    "two-factor.disable",
    "two-factor.enable",
    "two-factor.login.store",
    "two-factor.regenerate-recovery-codes",
    "passkeys.store",
    "passkeys.destroy",
];
const ACCOUNT_ROUTES: [&str; 3] = ["profile.update", "profile.destroy", "user-password.update"];
const SUBUSER_ROUTES: [&str; 6] = [
    "client.servers.users.store",
    "client.servers.users.update",
    "client.servers.users.destroy",
    "api.v1.client.servers.users.store",
    "api.v1.client.servers.users.update",
    "api.v1.client.servers.users.destroy",
];

/// The route names each `?type=` covers; `all`, blank and unknown types show everything. Unlike
/// PHP, whose `orWhere` escapes the other filters, the `admin` and `server` alternatives are
/// grouped.
fn kind_filter(kind: &str) -> Option<Condition> {
    match kind {
        "admin" => Some(
            UserActivity::route_name.starts_with("admin.")
                | UserActivity::route_name.starts_with("api.v1.application."),
        ),
        "api" => Some(UserActivity::route_name.starts_with("api.v1.")),
        "auth" => Some(UserActivity::route_name.is_in(AUTH_ROUTES)),
        "account" => Some(UserActivity::route_name.is_in(ACCOUNT_ROUTES)),
        "subusers" => Some(UserActivity::route_name.is_in(SUBUSER_ROUTES)),
        "server" => Some(
            UserActivity::route_name.starts_with("client.")
                | UserActivity::route_name.starts_with("api.v1.client.servers."),
        ),
        _ => None,
    }
}

/// `GET /api/v1/application/activity`: newest first, filtered by `?user_id=`, `?search=` (action,
/// path, method, or the user's name or email) and `?type=`.
pub async fn index(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let mut query = UserActivity::query().order_by(UserActivity::id.desc());
    if let Some(user_id) = query_filled(&request, "user_id") {
        query = query.filter(UserActivity::user_id.eq(user_id.trim().parse::<i64>().unwrap_or(0)));
    }
    if let Some(search) = query_filled(&request, "search") {
        query = query.filter(
            UserActivity::action.contains(&search)
                | UserActivity::path.contains(&search)
                | UserActivity::method.contains(&search)
                | UserActivity::user.exists_where(User::name.contains(&search) | User::email.contains(&search)),
        );
    }
    if let Some(kind) = query_filled(&request, "type") {
        query = query.filter(kind_filter(&kind));
    }

    let page = paginate_query(query, &request).await?;
    let items = match &page {
        Listing::Offset(page) => page.items(),
        Listing::Cursor(page) => page.items(),
        Listing::Plain(items) => items.as_slice(),
    };
    let user_ids: Vec<i64> = items.iter().map(|activity| activity.user_id).collect();
    let users: HashMap<i64, User> = User::query()
        .filter(User::id.is_in(user_ids))
        .get()
        .await?
        .into_iter()
        .map(|user| (user.id, user))
        .collect();

    Ok(collection_response(
        page,
        "activity",
        |activity| {
            let mut attributes = activity_attributes(activity, false);
            attributes["user"] = users.get(&activity.user_id).map_or(
                serde_json::Value::Null,
                |user| json!({ "id": user.id, "name": user.name, "email": user.email }),
            );
            attributes
        },
        None,
    ))
}
