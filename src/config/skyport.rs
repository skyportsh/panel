//! Skyport's own settings, mirroring the PHP panel's `config/app.php` (version and protocol),
//! `config/api.php` (trusted proxies), `config/webauthn.php`, `config/telemetry.php` and
//! `config/auth.php` (password confirmation timeout).

use laravel::config::Section;

/// The panel version reported to daemons and the API. `APP_VERSION` overrides it; otherwise it is
/// the crate version, which tracks the PHP panel's `composer.json` version.
pub const PANEL_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The daemon protocol version the panel speaks (`config('app.protocol_version')`).
pub const PROTOCOL_VERSION: u32 = 3;

#[derive(Debug, Clone, Section)]
pub struct Skyport {
    /// Overrides the reported panel version.
    #[env("APP_VERSION")]
    pub version_override: Option<String>,

    /// Proxies whose `X-Forwarded-*` headers are trusted: IPs or CIDRs separated by commas, or
    /// `*`. Empty by default, so per-IP rate limits can't be dodged with a forged header.
    #[env("TRUSTED_PROXIES", separator = ",")]
    pub trusted_proxies: Vec<String>,

    /// The WebAuthn relying party ID; defaults to the host of `APP_URL`.
    #[env("WEBAUTHN_RP_ID")]
    pub webauthn_rp_id: Option<String>,

    /// Origins allowed in passkey ceremonies besides `APP_URL`'s, separated by commas.
    #[env("WEBAUTHN_ALLOWED_ORIGINS", separator = ",")]
    pub webauthn_allowed_origins: Vec<String>,

    /// Overrides the admin telemetry setting when set.
    #[env("SKYPORT_TELEMETRY_ENABLED")]
    pub telemetry_enabled: Option<String>,

    #[env("SKYPORT_TELEMETRY_ENDPOINT", default = "https://telemetry.skyport.dev/v1/report")]
    pub telemetry_endpoint: String,

    /// How long a password confirmation lasts, in seconds (Fortify's `password_timeout`).
    #[env("AUTH_PASSWORD_TIMEOUT", default = 10800)]
    pub password_timeout: u64,
}

impl Skyport {
    pub fn current() -> Self {
        laravel::config().section::<Self>().clone()
    }

    pub fn version(&self) -> &str {
        self.version_override
            .as_deref()
            .filter(|version| !version.is_empty())
            .unwrap_or(PANEL_VERSION)
    }

    /// The trusted proxies, trimmed and without empty entries.
    pub fn trusted_proxies(&self) -> Vec<String> {
        self.trusted_proxies
            .iter()
            .map(|proxy| proxy.trim().to_owned())
            .filter(|proxy| !proxy.is_empty())
            .collect()
    }

    /// The telemetry override, read like PHP's `filter_var(..., FILTER_VALIDATE_BOOLEAN)`.
    pub fn telemetry_override(&self) -> Option<bool> {
        let value = self.telemetry_enabled.as_deref()?.trim().to_ascii_lowercase();
        Some(matches!(value.as_str(), "1" | "true" | "on" | "yes"))
    }

    pub fn webauthn_rp_id(&self) -> String {
        self.webauthn_rp_id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .or_else(|| {
                url::Url::parse(&laravel::config().app.url)
                    .ok()
                    .and_then(|url| url.host_str().map(str::to_owned))
            })
            .unwrap_or_else(|| "localhost".to_owned())
    }

    /// The origins a passkey ceremony may come from: `APP_URL`'s origin and any configured extras.
    pub fn webauthn_origins(&self) -> Vec<String> {
        let mut origins: Vec<String> = url::Url::parse(&laravel::config().app.url)
            .ok()
            .map(|url| url.origin().ascii_serialization())
            .into_iter()
            .collect();
        for origin in &self.webauthn_allowed_origins {
            let origin = origin.trim().trim_end_matches('/');
            if !origin.is_empty() && !origins.iter().any(|existing| existing == origin) {
                origins.push(origin.to_owned());
            }
        }
        origins
    }
}
