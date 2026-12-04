//! Console commands and the schedule. Laravel discovers every `#[command]` function in the binary
//! and the `#[schedule::tasks]` function below.

pub mod depot;
pub mod environment;
pub mod routes;
pub mod telemetry;
pub mod users;

use laravel::schedule::{self, Schedule};

/// PHP's `routes/console.php`: the anonymous telemetry heartbeat, once a day (the command itself
/// skips sending when telemetry is turned off), and the depot index, every hour.
#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule
        .command("telemetry:report --event=heartbeat")
        .daily()
        .without_overlapping();
    schedule.command("depot:refresh").hourly().without_overlapping();
}
