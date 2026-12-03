//! The panel version and daemon protocol version (the PHP panel's `PanelVersionService`).

use crate::config::Skyport;
use crate::config::skyport::PROTOCOL_VERSION;

/// The panel version reported to daemons and the API.
pub fn current() -> String {
    Skyport::current().version().to_owned()
}

/// The daemon protocol version the panel speaks.
pub const fn protocol() -> u32 {
    PROTOCOL_VERSION
}

/// The short commit hash of the checkout the panel runs from (`git rev-parse --short HEAD` in
/// the working directory), or `unknown`. Read once per process.
pub fn commit() -> String {
    static COMMIT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    COMMIT
        .get_or_init(|| {
            std::process::Command::new("git")
                .args(["rev-parse", "--short", "HEAD"])
                .stderr(std::process::Stdio::null())
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
                .filter(|commit| !commit.is_empty())
                .unwrap_or_else(|| "unknown".to_owned())
        })
        .clone()
}

/// Why a daemon speaking another protocol version is refused. skyportd treats a message containing
/// "isn't compatible with Skyport panel" as fatal, so keep the wording.
pub fn incompatible_message() -> String {
    format!(
        "This version of skyportd isn't compatible with Skyport panel protocol v{}.",
        protocol()
    )
}

/// Accepts only daemons speaking exactly the panel's protocol version; the app versions may differ.
pub fn ensure_compatible(daemon_protocol_version: i64) -> Result<(), String> {
    if daemon_protocol_version == i64::from(protocol()) {
        return Ok(());
    }

    Err(incompatible_message())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_protocol_version_is_compatible() {
        assert!(ensure_compatible(3).is_ok());
        assert_eq!(ensure_compatible(2), Err(incompatible_message()));
        assert_eq!(ensure_compatible(4), Err(incompatible_message()));
        assert_eq!(
            incompatible_message(),
            "This version of skyportd isn't compatible with Skyport panel protocol v3."
        );
    }
}
