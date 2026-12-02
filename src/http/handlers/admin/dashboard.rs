//! `/admin` (`DashboardController`): sign-up and provisioning trends, node status and totals.

use std::collections::HashMap;
use std::sync::OnceLock;

use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use serde_json::{Value, json};

use crate::config::Skyport;
use crate::models::{Node, Server, User};

const DAYS: i64 = 30;

pub async fn index() -> laravel::Result<Response> {
    let today = laravel::now().date();
    let start = today.checked_sub((DAYS - 1).days())?;
    let start_timestamp = start.to_zoned_datetime(laravel::time::tz::TimeZone::UTC)?.timestamp();

    let user_dates: Vec<Option<Timestamp>> = User::query()
        .filter(User::created_at.ge(start_timestamp))
        .pluck(User::created_at)
        .await?;
    let server_dates: Vec<Option<Timestamp>> = Server::query()
        .filter(Server::created_at.ge(start_timestamp))
        .pluck(Server::created_at)
        .await?;
    let recent_users = daily_counts(start, &user_dates);
    let recent_servers = daily_counts(start, &server_dates);

    let servers = Server::query().get().await?;
    let total_memory_mib: i64 = servers.iter().map(|server| server.memory_mib).sum();
    let total_disk_mib: i64 = servers.iter().map(|server| server.disk_mib).sum();

    let now = laravel::now().timestamp().as_second();
    let nodes: Vec<Value> = Node::query()
        .with_count((Node::servers, Node::allocations))
        .get()
        .await?
        .iter()
        .map(|node| {
            json!({
                "name": node.name,
                "fqdn": node.fqdn,
                "status": node.status,
                "servers_count": node.servers.count(),
                "allocations_count": node.allocations.count(),
                "last_seen_at": node.last_seen_at.as_ref().map(|seen| {
                    crate::http::handlers::settings::sessions::diff_for_humans(now - seen.as_second())
                }),
            })
        })
        .collect();

    let users_total = total(&recent_users);
    let servers_total = total(&recent_servers);
    let users_trend = trend_text(total(&recent_users[15..]), total(&recent_users[..15]), "signups");
    let servers_trend = trend_text(
        total(&recent_servers[15..]),
        total(&recent_servers[..15]),
        "provisioning",
    );

    Ok(inertia::render(
        "admin/dashboard",
        props! {
            recentUsers => recent_users,
            recentUsersTotal => users_total,
            usersTrendText => users_trend,
            recentServers => recent_servers,
            recentServersTotal => servers_total,
            serversTrendText => servers_trend,
            totalNodes => nodes.len(),
            nodes => nodes,
            totalMemoryMib => total_memory_mib,
            totalDiskMib => total_disk_mib,
            version => Skyport::current().version().to_owned(),
            commit => commit(),
        },
    )
    .into_response())
}

/// One `{amount, day}` entry per day from `start`, counting the timestamps that fall on it (UTC).
fn daily_counts(start: laravel::time::civil::Date, timestamps: &[Option<Timestamp>]) -> Vec<Value> {
    let mut per_day: HashMap<laravel::time::civil::Date, i64> = HashMap::new();
    for timestamp in timestamps.iter().flatten() {
        let day = timestamp.to_zoned_datetime(laravel::time::tz::TimeZone::UTC).date();
        *per_day.entry(day).or_default() += 1;
    }

    (0..DAYS)
        .filter_map(|offset| start.checked_add(offset.days()).ok())
        .map(|day| {
            json!({
                "amount": per_day.get(&day).copied().unwrap_or(0),
                "day": day.strftime("%b %-d").to_string(),
            })
        })
        .collect()
}

fn total(days: &[Value]) -> i64 {
    days.iter().filter_map(|day| day["amount"].as_i64()).sum()
}

/// How the last 15 days compare with the 15 before them.
pub fn trend_text(recent: i64, prior: i64, noun: &str) -> String {
    let noun = ucfirst(noun);
    if recent == 0 && prior == 0 {
        return format!("No {} activity", noun.to_lowercase());
    }
    if prior == 0 {
        return format!("{noun} picking up");
    }

    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "PHP's round()"
    )]
    let change = (((recent - prior) as f64 / prior as f64) * 100.0).round() as i64;
    if change > 10 {
        format!("{noun} trending up {change}%")
    } else if change < -10 {
        format!("{noun} down {}%", change.abs())
    } else {
        format!("{noun} are steady")
    }
}

fn ucfirst(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// The short commit hash of the checkout the panel runs from, or `unknown`.
fn commit() -> String {
    static COMMIT: OnceLock<String> = OnceLock::new();
    COMMIT
        .get_or_init(|| {
            std::process::Command::new("git")
                .arg("-C")
                .arg(&laravel::config().app.base_path)
                .args(["rev-parse", "--short", "HEAD"])
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
                .filter(|commit| !commit.is_empty())
                .unwrap_or_else(|| "unknown".to_owned())
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::trend_text;

    #[test]
    fn trends_read_like_the_php_panel() {
        assert_eq!(trend_text(0, 0, "signups"), "No signups activity");
        assert_eq!(trend_text(3, 0, "signups"), "Signups picking up");
        assert_eq!(trend_text(12, 10, "signups"), "Signups trending up 20%");
        assert_eq!(trend_text(8, 10, "provisioning"), "Provisioning down 20%");
        assert_eq!(trend_text(11, 10, "provisioning"), "Provisioning are steady");
        assert_eq!(trend_text(9, 10, "signups"), "Signups are steady");
    }
}
