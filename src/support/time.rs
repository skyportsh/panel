//! Date formatting that matches what the PHP panel sends to the front end.

use laravel::time::Timestamp;

/// Carbon's `toIso8601String()` in UTC, such as `2026-01-02T03:04:05+00:00`.
pub fn iso8601(timestamp: &Timestamp) -> String {
    timestamp.strftime("%Y-%m-%dT%H:%M:%S+00:00").to_string()
}

pub fn iso8601_opt(timestamp: Option<&Timestamp>) -> Option<String> {
    timestamp.map(iso8601)
}

#[cfg(test)]
mod tests {
    #[test]
    fn formats_like_carbon() {
        let timestamp: laravel::time::Timestamp = "2026-01-02T03:04:05Z".parse().unwrap();
        assert_eq!(super::iso8601(&timestamp), "2026-01-02T03:04:05+00:00");
    }
}
