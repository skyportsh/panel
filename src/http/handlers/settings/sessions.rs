use laravel::auth::Authenticated;
use laravel::config::session::Driver;
use laravel::db::{self, col};
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::session::Session;
use serde_json::{Value, json};

use crate::http::handlers::invalid;
use crate::models::User;
use crate::services::user_sessions;

const IMPERSONATING: &str = "Session management is disabled while impersonating another user.";
const UNSUPPORTED_LIST: &str = "Session management is only available when the database session driver is enabled.";
const UNSUPPORTED_REVOKE: &str = "Session revocation is only available when the database session driver is enabled.";

fn managed() -> bool {
    laravel::config().session.driver == Driver::Database
}

fn sessions_table() -> laravel::Result<db::Builder> {
    let config = &laravel::config().session;
    let connection = match &config.connection {
        Some(name) => db::connection(name)?,
        None => db::default_connection()?,
    };
    Ok(connection.table(config.table.as_str()))
}

/// Carbon's `diffForHumans()` for a time in the past.
pub fn diff_for_humans(seconds_ago: i64) -> String {
    let seconds = seconds_ago.max(0);
    let (value, unit) = match seconds {
        0..60 => (seconds, "second"),
        60..3_600 => (seconds / 60, "minute"),
        3_600..86_400 => (seconds / 3_600, "hour"),
        86_400..604_800 => (seconds / 86_400, "day"),
        604_800..2_629_746 => (seconds / 604_800, "week"),
        2_629_746..31_556_952 => (seconds / 2_629_746, "month"),
        _ => (seconds / 31_556_952, "year"),
    };
    format!("{value} {unit}{} ago", if value == 1 { "" } else { "s" })
}

pub async fn edit(user: Authenticated<User>, session: Session) -> laravel::Result<Response> {
    let notice = if session.has("impersonator_id") {
        Some(IMPERSONATING)
    } else if !managed() {
        Some(UNSUPPORTED_LIST)
    } else {
        None
    };
    if let Some(notice) = notice {
        return Ok(inertia::render(
            "settings/sessions",
            props! { canManageSessions => false, sessionManagementNotice => notice, sessions => Vec::<Value>::new() },
        )
        .into_response());
    }

    let now = laravel::now().timestamp().as_second();
    let threshold = now - laravel::config().session.lifetime.as_secs() as i64;
    let current = session.id();
    let rows: Vec<(String, Option<String>, Option<String>, i64)> = sessions_table()?
        .filter(col("user_id").eq(user.id) & col("last_activity").ge(threshold))
        .order_by(col("last_activity").desc())
        .select(["id", "ip_address", "user_agent", "last_activity"])
        .get()
        .await?;
    let sessions: Vec<Value> = rows
        .into_iter()
        .map(|(id, ip_address, user_agent, last_activity)| {
            json!({
                "is_current": id == current,
                "id": id,
                "ip_address": ip_address,
                "user_agent": user_agent,
                "last_activity": diff_for_humans(now - last_activity),
            })
        })
        .collect();

    Ok(inertia::render(
        "settings/sessions",
        props! { canManageSessions => true, sessionManagementNotice => None::<String>, sessions => sessions },
    )
    .into_response())
}

pub async fn destroy(
    user: Authenticated<User>,
    session: Session,
    Params(session_id): Params<String>,
) -> laravel::Result<Redirect> {
    if session.has("impersonator_id") {
        return Err(invalid("session", IMPERSONATING));
    }
    if !managed() {
        return Err(invalid("session", UNSUPPORTED_REVOKE));
    }
    if session_id == session.id() {
        return Err(invalid("session", "You cannot revoke your current session."));
    }

    let deleted = sessions_table()?
        .filter(col("id").eq(&session_id) & col("user_id").eq(user.id))
        .delete()
        .await?;
    if deleted == 0 {
        return Err(invalid("session", "Session not found."));
    }
    user_sessions::rotate_remember_token(user.id).await?;

    Ok(Redirect::back().with("success", "Session revoked."))
}

pub async fn destroy_others(user: Authenticated<User>, session: Session) -> laravel::Result<Redirect> {
    if session.has("impersonator_id") {
        return Err(invalid("session", IMPERSONATING));
    }
    if !managed() {
        return Err(invalid("session", UNSUPPORTED_REVOKE));
    }
    user_sessions::revoke_all(user.id, Some(&session.id())).await?;

    Ok(Redirect::back().with("success", "All other sessions revoked."))
}

#[cfg(test)]
mod tests {
    #[test]
    fn describes_times_like_carbon() {
        assert_eq!(super::diff_for_humans(1), "1 second ago");
        assert_eq!(super::diff_for_humans(125), "2 minutes ago");
        assert_eq!(super::diff_for_humans(3_600), "1 hour ago");
        assert_eq!(super::diff_for_humans(86_400 * 3), "3 days ago");
    }
}
