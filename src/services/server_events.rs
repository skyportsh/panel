//! A server's lifecycle history (`server_events`): what admins and users did to it, and the
//! install, failure and crash reports skyportd sent about it.

use laravel::model::create;

use crate::models::ServerEvent;

pub const KIND_CREATED: &str = "created";
pub const KIND_INSTALL_STARTED: &str = "install_started";
pub const KIND_INSTALLED: &str = "installed";
pub const KIND_INSTALL_FAILED: &str = "install_failed";
pub const KIND_ERROR: &str = "error";
pub const KIND_REINSTALL_REQUESTED: &str = "reinstall_requested";
pub const KIND_SUSPENDED: &str = "suspended";
pub const KIND_UNSUSPENDED: &str = "unsuspended";

/// How many events a server keeps; older ones are pruned as new ones arrive.
pub const KEEP: u64 = 200;

/// Records an event on the server, by `user_id` when someone caused it.
pub async fn record(
    server_id: i64,
    kind: &str,
    message: Option<&str>,
    user_id: Option<i64>,
) -> laravel::Result<ServerEvent> {
    let event = create!(ServerEvent {
        server_id: server_id,
        kind: kind,
        message: message.map(str::to_owned),
        user_id: user_id,
    })
    .await?;
    prune(server_id).await?;

    Ok(event)
}

async fn prune(server_id: i64) -> laravel::Result<()> {
    let ids = ServerEvent::query()
        .filter(ServerEvent::server_id.eq(server_id))
        .order_by(ServerEvent::id.desc())
        .offset(KEEP)
        .pluck(ServerEvent::id)
        .await?;
    if !ids.is_empty() {
        ServerEvent::query()
            .filter(ServerEvent::id.is_in(&ids))
            .delete()
            .await?;
    }

    Ok(())
}

/// The events a status report from skyportd stands for: `previous` and `previous_error` are the
/// server's status and last error before it, `status` and `error` what skyportd reported.
pub fn for_status_change<'a>(
    previous: &str,
    previous_error: Option<&str>,
    status: &str,
    error: Option<&'a str>,
) -> Vec<(&'static str, Option<&'a str>)> {
    let mut events = Vec::new();
    let installing = |value: &str| matches!(value, "installing" | "pending");

    if status == "installing" && !installing(previous) {
        events.push((KIND_INSTALL_STARTED, None));
    }
    if installing(previous) && matches!(status, "offline" | "starting" | "running") {
        events.push((KIND_INSTALLED, None));
    }
    if status == "install_failed" && previous != "install_failed" {
        events.push((KIND_INSTALL_FAILED, error));
        return events;
    }
    if let Some(error) = error.filter(|error| !error.trim().is_empty())
        && Some(error) != previous_error
        && status != "install_failed"
    {
        events.push((KIND_ERROR, Some(error)));
    }

    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reports_become_lifecycle_events() {
        assert_eq!(
            for_status_change("offline", None, "installing", None),
            [(KIND_INSTALL_STARTED, None)]
        );
        assert!(for_status_change("installing", None, "installing", None).is_empty());
        assert_eq!(
            for_status_change("installing", None, "running", None),
            [(KIND_INSTALLED, None)]
        );
        assert_eq!(
            for_status_change("installing", None, "install_failed", Some("exit 1")),
            [(KIND_INSTALL_FAILED, Some("exit 1"))]
        );
        // A repeated failure report is not a new failure.
        assert!(for_status_change("install_failed", Some("exit 1"), "install_failed", Some("exit 1")).is_empty());
        // A new error (a crash loop) is recorded once.
        assert_eq!(
            for_status_change("running", None, "offline", Some("crashed")),
            [(KIND_ERROR, Some("crashed"))]
        );
        assert!(for_status_change("offline", Some("crashed"), "offline", Some("crashed")).is_empty());
        assert!(for_status_change("running", None, "offline", Some("  ")).is_empty());
        assert!(for_status_change("running", None, "offline", None).is_empty());
    }
}
