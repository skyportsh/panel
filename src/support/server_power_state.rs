//! Which power actions a server's status allows (PHP's `App\Support\ServerPowerState`).

use serde_json::{Value, json};

pub const START: &str = "start";
pub const STOP: &str = "stop";
pub const RESTART: &str = "restart";
pub const KILL: &str = "kill";
pub const REINSTALL: &str = "reinstall";

/// Every power action, in PHP's order.
pub const ACTIONS: [&str; 5] = [START, STOP, RESTART, KILL, REINSTALL];

/// The actions a server with `status` allows.
pub fn allowed_actions_for(status: &str) -> &'static [&'static str] {
    match status {
        "offline" | "install_failed" => &[START, REINSTALL],
        "running" => &[STOP, RESTART, REINSTALL],
        "starting" => &[KILL, REINSTALL],
        "pending" | "installing" => &[REINSTALL],
        _ => &[],
    }
}

/// The `allowed_actions` object pages receive: each action and whether it's allowed.
pub fn map_for(status: &str) -> Value {
    let allowed = allowed_actions_for(status);

    json!({
        START: allowed.contains(&START),
        STOP: allowed.contains(&STOP),
        RESTART: allowed.contains(&RESTART),
        KILL: allowed.contains(&KILL),
        REINSTALL: allowed.contains(&REINSTALL),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_each_status() {
        assert_eq!(allowed_actions_for("offline"), [START, REINSTALL]);
        assert_eq!(allowed_actions_for("install_failed"), [START, REINSTALL]);
        assert_eq!(allowed_actions_for("running"), [STOP, RESTART, REINSTALL]);
        assert_eq!(allowed_actions_for("starting"), [KILL, REINSTALL]);
        assert_eq!(allowed_actions_for("pending"), [REINSTALL]);
        assert_eq!(allowed_actions_for("installing"), [REINSTALL]);
        assert!(allowed_actions_for("transferring").is_empty());
        assert_eq!(
            map_for("running"),
            json!({ "start": false, "stop": true, "restart": true, "kill": false, "reinstall": true })
        );
    }
}
