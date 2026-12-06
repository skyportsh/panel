//! `telemetry:report` (PHP's `TelemetryReport` command and `TelemetryService`). The scheduler in
//! `console/mod.rs` runs the heartbeat daily.

pub mod logs;
pub mod sanitizer;
pub mod service;

use laravel::console::{Console, command};
use serde::Serialize;
use serde_json::{Map, Value};

pub use self::service::{ErrorEntry, MAX_ERRORS_PER_REPORT, Telemetry};

/// Send anonymous telemetry report to help improve Skyport
#[command("telemetry:report")]
pub async fn telemetry_report(
    /// The event type to report (install, heartbeat)
    #[arg(long, default_value = "heartbeat")]
    event: String,
    /// Print the telemetry payload as JSON without sending it
    #[arg(long)]
    dry_run: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let telemetry = Telemetry::current();

    if dry_run {
        return Ok(match event.as_str() {
            "install" => match telemetry.build_install_payload() {
                Some(payload) => {
                    console.line(pretty_json(payload));
                    0
                }
                None => {
                    console.warn("APP_KEY is empty — install telemetry payload cannot be generated.");
                    0
                }
            },
            "heartbeat" => {
                let payload = telemetry.build_heartbeat_payload(&recent_errors()).await;
                console.line(pretty_json(payload));
                0
            }
            _ => invalid_event(console, &event),
        });
    }

    if !telemetry.is_enabled().await {
        console.info("Telemetry is disabled — skipping.");
        return Ok(0);
    }
    if !telemetry.is_configured() {
        console.info("Telemetry endpoint is not configured — skipping.");
        return Ok(0);
    }

    Ok(match event.as_str() {
        "install" => {
            console.info("Sending install telemetry...");
            if telemetry.report_install().await {
                console.info("Install event reported.");
            } else {
                console.warn("Could not send install telemetry (this is non-critical).");
            }
            0
        }
        "heartbeat" => {
            let errors = recent_errors();
            if telemetry.report_heartbeat(&errors).await {
                console.info(format!(
                    "Heartbeat reported with {} error type(s).",
                    errors.len().min(MAX_ERRORS_PER_REPORT)
                ));
            } else {
                console.warn("Could not send heartbeat telemetry (this is non-critical).");
            }
            0
        }
        _ => invalid_event(console, &event),
    })
}

/// Turn anonymous telemetry on or off (the setting on the admin settings page)
#[command("telemetry:set")]
pub async fn telemetry_set(
    /// `on` or `off`
    state: String,
    console: &mut Console,
) -> laravel::Result<u8> {
    let enabled = match state.as_str() {
        "on" => true,
        "off" => false,
        _ => {
            console.error(format!("Unknown state [{state}]. Use on or off."));
            return Ok(1);
        }
    };
    crate::services::app_settings::set_telemetry_enabled(enabled).await?;
    console.info(if enabled {
        "Telemetry is on."
    } else {
        "Telemetry is off."
    });
    if crate::config::skyport::Skyport::current()
        .telemetry_override()
        .is_some()
    {
        console.warn("SKYPORT_TELEMETRY_ENABLED is set in .env and overrides this setting.");
    }

    Ok(0)
}

/// The errors in the newest log file under the `daily` channel's directory (`storage/logs`).
fn recent_errors() -> Vec<ErrorEntry> {
    let config = laravel::config();
    logs::collect_recent_errors(&config.app.base_path.join(&config.logging.path))
}

fn invalid_event(console: &mut Console, event: &str) -> u8 {
    console.error(format!("Unknown telemetry event: {event}"));
    console.info("Supported events: install, heartbeat");
    1
}

/// The payload with a timestamp, pretty-printed with PHP's four-space indent.
fn pretty_json(mut payload: Map<String, Value>) -> String {
    payload.insert("timestamp".into(), service::timestamp().into());
    let mut out = Vec::new();
    let mut serializer =
        serde_json::Serializer::with_formatter(&mut out, serde_json::ser::PrettyFormatter::with_indent(b"    "));
    Value::Object(payload)
        .serialize(&mut serializer)
        .expect("a JSON value serializes");

    String::from_utf8(out).expect("serde_json writes UTF-8")
}
