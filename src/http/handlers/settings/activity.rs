use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::models::{User, UserActivity};
use crate::support::time::iso8601_opt;

/// Context keys only admins see.
const HIDDEN_CONTEXT: [&str; 3] = ["admin_audit", "target_user_id", "account_matched"];

pub async fn edit(user: Authenticated<User>) -> laravel::Result<Response> {
    let page = UserActivity::query()
        .filter(UserActivity::user_id.eq(user.id))
        .order_by(UserActivity::created_at.desc())
        .paginate(5)
        .await?
        .with_query_string();

    let meta = json!({
        "currentPage": page.current_page(),
        "from": Value::Null,
        "lastPage": page.last_page(),
        "perPage": page.per_page(),
        "to": Value::Null,
        "total": page.total(),
    });
    let paginated = serde_json::to_value(&page)?;
    let mut meta = meta;
    meta["from"] = paginated["from"].clone();
    meta["to"] = paginated["to"].clone();
    let activities: Vec<Value> = page
        .items()
        .iter()
        .map(|activity| {
            let mut context = activity.context.clone().unwrap_or_else(|| json!({}));
            if let Some(map) = context.as_object_mut() {
                HIDDEN_CONTEXT.iter().for_each(|key| {
                    map.remove(*key);
                });
            }
            json!({
                "id": activity.id,
                "action": activity.action,
                "routeName": activity.route_name,
                "method": activity.method,
                "path": activity.path,
                "statusCode": activity.status_code,
                "userAgent": activity.user_agent,
                "context": context,
                "createdAt": iso8601_opt(activity.created_at.as_ref()),
            })
        })
        .collect();

    Ok(inertia::render(
        "settings/activity",
        props! { activities => activities, links => paginated["links"].clone(), meta => meta },
    )
    .into_response())
}
