//! `/admin/activity` (`AuditLogController`): every user's activity log, searchable and filtered
//! by kind.

use std::collections::HashMap;

use laravel::db::{Condition, col};
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde_json::{Value, json};

use super::search_term;
use crate::models::{User, UserActivity};
use crate::support::time::iso8601_opt;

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
const SUBUSER_ROUTES: [&str; 3] = [
    "client.servers.users.store",
    "client.servers.users.update",
    "client.servers.users.destroy",
];

#[laravel::query]
pub struct ActivityFilters {
    search: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

pub async fn index(Query(filters): Query<ActivityFilters>) -> laravel::Result<Response> {
    let search = search_term(filters.search.as_ref());
    let kind = filters.kind.clone().unwrap_or_default();

    let page = UserActivity::query()
        .filter(search.map(|term| {
            UserActivity::action.contains(term)
                | UserActivity::path.contains(term)
                | UserActivity::method.contains(term)
                | col("context").contains(term)
                | UserActivity::user.exists_where(User::name.contains(term) | User::email.contains(term))
        }))
        .filter(kind_filter(&kind))
        .order_by(UserActivity::created_at.desc())
        .order_by(UserActivity::id.desc())
        .paginate(20)
        .await?
        .with_query_string();

    let user_ids: Vec<i64> = page.items().iter().map(|activity| activity.user_id).collect();
    let users: HashMap<i64, User> = User::query()
        .filter(User::id.is_in(user_ids))
        .get()
        .await?
        .into_iter()
        .map(|user| (user.id, user))
        .collect();
    let now = laravel::now();
    let activities = page.map(|activity: UserActivity| -> Value {
        json!({
            "id": activity.id,
            "action": activity.action,
            "routeName": activity.route_name,
            "method": activity.method,
            "path": activity.path,
            "statusCode": activity.status_code,
            "userAgent": activity.user_agent,
            "context": activity.context.clone().unwrap_or_else(|| json!([])),
            "createdAt": iso8601_opt(activity.created_at.as_ref()),
            "createdAtHuman": activity.created_at.as_ref().map(|created| {
                crate::http::handlers::settings::sessions::diff_for_humans(
                    now.timestamp().as_second() - created.as_second(),
                )
            }),
            "user": users.get(&activity.user_id).map(|user| json!({
                "id": user.id,
                "name": user.name,
                "email": user.email,
            })),
        })
    });

    Ok(inertia::render(
        "admin/activity",
        props! {
            activities => activities,
            filters => json!({ "search": filters.search.clone().unwrap_or_default(), "type": kind }),
        },
    )
    .into_response())
}

/// The route names each activity type covers; `all`, blank and unknown types show everything.
fn kind_filter(kind: &str) -> Option<Condition> {
    match kind {
        "admin" => Some(UserActivity::route_name.starts_with("admin.")),
        "auth" => Some(UserActivity::route_name.is_in(AUTH_ROUTES)),
        "account" => Some(UserActivity::route_name.is_in(ACCOUNT_ROUTES)),
        "subusers" => Some(UserActivity::route_name.is_in(SUBUSER_ROUTES)),
        "server" => Some(UserActivity::route_name.starts_with("client.")),
        _ => None,
    }
}
