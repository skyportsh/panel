//! The admin area under `/admin` (the PHP panel's `Admin` controllers). Every route here runs
//! behind `ensure_admin` (see `src/routes/admin.rs`), which is what the PHP form requests'
//! `authorize` checked too.

pub mod activity;
pub mod api_keys;
pub mod cargo;
pub mod dashboard;
pub mod database_hosts;
pub mod locations;
pub mod nodes;
pub mod server_transfers;
pub mod servers;
pub mod settings;
pub mod users;

use laravel::prelude::*;
use laravel::validation::{Field, InvalidInput, RuleError, ValidationRule};

/// `Redirect::back()->with('success', ..)`.
pub fn success(message: impl Into<String>) -> Redirect {
    Redirect::back().with("success", message.into())
}

/// `Redirect::back()->withErrors([field => message])`, which PHP uses for refusals that aren't
/// validation failures (and so keep no old input).
pub fn back_with_error(field: &str, message: impl Into<String>) -> Redirect {
    let mut errors = InvalidInput::new();
    errors.add(field, message.into());
    Redirect::back().with_errors(errors)
}

/// `"{count} " . Str::plural($noun, $count)`, such as `2 users`.
pub fn counted(count: usize, singular: &str, plural: &str) -> String {
    format!("{count} {}", if count == 1 { singular } else { plural })
}

/// `$request->boolean($key)`: `1`, `true`, `on` and `yes` are true.
pub fn php_boolean(value: Option<&str>) -> bool {
    value.is_some_and(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes"))
}

/// The search term of a list page, trimmed, or `None` when blank.
pub fn search_term(search: Option<&String>) -> Option<&str> {
    search.map(|search| search.as_str()).filter(|search| !search.is_empty())
}

/// `ValidNodeFqdn`: a bare hostname or IPv4 address, with no scheme, port or path, and never a
/// cloud metadata or unspecified address (see [`crate::daemon::is_valid_fqdn`]).
pub struct ValidNodeFqdn;

impl ValidationRule for ValidNodeFqdn {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match field.value.and_then(|value| value.as_str()) {
            Some(host) if crate::daemon::is_valid_fqdn(host) => Ok(()),
            _ => {
                Err(field
                    .reject("The :attribute must be a valid hostname or IPv4 address without scheme, port, or path."))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_and_booleans_read_like_php() {
        assert_eq!(super::counted(1, "user", "users"), "1 user");
        assert_eq!(super::counted(0, "user", "users"), "0 users");
        assert!(super::php_boolean(Some("on")));
        assert!(super::php_boolean(Some("1")));
        assert!(!super::php_boolean(Some("0")));
        assert!(!super::php_boolean(None));
    }
}
