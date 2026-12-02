//! The public API's settings (the PHP panel's `config/api.php`).

use laravel::config::Section;
use laravel::config::app::Environment;

#[derive(Debug, Clone, Section)]
pub struct Api {
    #[env("API_EXPOSE_VERSION")]
    pub expose_version_override: Option<String>,
    #[env("SKYPORT_API_EXPOSE_VERSION")]
    pub expose_version_legacy: Option<String>,

    #[env("API_PUBLIC_DOCS_ENABLED")]
    pub public_docs_override: Option<String>,
    #[env("SKYPORT_API_PUBLIC_DOCS")]
    pub public_docs_legacy: Option<String>,

    /// How long a verified key stays cached, in seconds.
    #[env("SKYPORT_API_CACHE_TTL", default = 60)]
    pub cache_ttl_seconds: i64,
    /// How long an unknown identifier stays cached, in seconds.
    #[env("SKYPORT_API_NEGATIVE_CACHE_TTL", default = 5)]
    pub negative_cache_ttl_seconds: i64,
    /// How often `last_used_at` is written at most, in seconds.
    #[env("SKYPORT_API_LAST_USED_DEBOUNCE", default = 60)]
    pub last_used_debounce_seconds: i64,

    #[env("SKYPORT_API_CLIENT_RATE_LIMIT", default = 120)]
    pub client_rate_limit: i64,
    #[env("SKYPORT_API_APP_RATE_LIMIT", default = 300)]
    pub application_rate_limit: i64,
    #[env("SKYPORT_API_UNAUTH_RATE_LIMIT", default = 30)]
    pub unauthenticated_rate_limit: i64,
    #[env("SKYPORT_API_AUTH_FAIL_IP_LIMIT", default = 30)]
    pub auth_failures_per_ip: i64,
    #[env("SKYPORT_API_AUTH_FAIL_ID_LIMIT", default = 15)]
    pub auth_failures_per_identifier: i64,
    #[env("SKYPORT_API_MAX_CUSTOM_RATE_LIMIT", default = 2000)]
    pub max_custom_rate_limit: i64,
    #[env("SKYPORT_API_DOCS_RATE_LIMIT", default = 120)]
    pub docs_rate_limit: i64,
}

/// The API version in URLs and in redacted version fields.
pub const VERSION: &str = "v1";
pub const DEFAULT_PER_PAGE: i64 = 25;
pub const MAX_PER_PAGE: i64 = 100;
pub const MAX_BULK_ITEMS: usize = 100;
pub const MAX_ALLOWED_IPS: usize = 50;
pub const MAX_ALLOWED_SERVERS: usize = 250;
pub const MAX_KEYS_PER_USER: i64 = 50;
pub const MAX_ALLOCATION_RANGE: i64 = 1000;
/// How long the compiled OpenAPI document may be cached, in seconds (`api.docs_cache_ttl_seconds`).
pub const DOCS_CACHE_TTL_SECONDS: u64 = 300;

/// PHP's `filter_var($value, FILTER_VALIDATE_BOOLEAN)`.
fn php_bool(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes")
}

impl Api {
    pub fn current() -> Self {
        laravel::config().section::<Self>().clone()
    }

    /// Whether the panel and protocol versions are shown; by default everywhere but production.
    pub fn expose_version(&self) -> bool {
        match self
            .expose_version_override
            .as_ref()
            .or(self.expose_version_legacy.as_ref())
        {
            Some(value) => php_bool(value),
            None => laravel::config().app.env != Environment::Production,
        }
    }

    /// Whether `/docs/api` and `/api/v1/openapi.json` are served.
    pub fn public_docs_enabled(&self) -> bool {
        self.public_docs_override
            .as_ref()
            .or(self.public_docs_legacy.as_ref())
            .is_none_or(|value| php_bool(value))
    }

    /// `config('api.rate_limits')`, as the docs page shows it.
    pub fn rate_limits(&self) -> serde_json::Value {
        serde_json::json!({
            "client": self.client_rate_limit,
            "application": self.application_rate_limit,
            "unauthenticated": self.unauthenticated_rate_limit,
            "auth_failures_per_ip": self.auth_failures_per_ip,
            "auth_failures_per_identifier": self.auth_failures_per_identifier,
            "max_custom": self.max_custom_rate_limit,
            "docs": self.docs_rate_limit,
        })
    }
}
