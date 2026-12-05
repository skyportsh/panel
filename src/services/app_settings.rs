//! The panel-wide settings in the `app_settings` key/value table, and the selectable themes in
//! `storage/themes/*.json`. Mirrors the PHP panel's `AppSettingsService`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};

use laravel::model::create;
use regex::Regex;
use serde::Serialize;

use crate::models::AppSetting;

pub const DEFAULT_THEME: &str = "magma";
pub const APP_NAME_KEY: &str = "app_name";
pub const ANNOUNCEMENT_KEY: &str = "announcement";
pub const ANNOUNCEMENT_ENABLED_KEY: &str = "announcement_enabled";
pub const ANNOUNCEMENT_TYPE_KEY: &str = "announcement_type";
pub const ANNOUNCEMENT_DISMISSABLE_KEY: &str = "announcement_dismissable";
pub const ANNOUNCEMENT_ICON_KEY: &str = "announcement_icon";
pub const TELEMETRY_ENABLED_KEY: &str = "telemetry_enabled";
pub const DEPOT_INDEX_URL_KEY: &str = "depot_index_url";
pub const DEPOT_CHECKED_AT_KEY: &str = "depot_checked_at";
pub const DEPOT_CHECK_ERROR_KEY: &str = "depot_check_error";
pub const ALLOCATIONS_ENABLED_KEY: &str = "allocations_enabled";
pub const ALLOCATIONS_LIMIT_KEY: &str = "allocations_limit";
pub const SFTP_IP_MODE_KEY: &str = "sftp_ip_mode";
pub const SFTP_IP_MODE_NODE_HOST: &str = "node_host";
pub const SFTP_IP_MODE_ALLOCATION_IP: &str = "allocation_ip";
pub const THEME_KEY: &str = "theme";
pub const TWO_FACTOR_REQUIREMENT_KEY: &str = "two_factor_requirement";
/// The panel layout: the inset sidebar, the compact icon rail, or the Pterodactyl-style layout.
pub const LAYOUT_KEY: &str = "layout";
pub const LAYOUT_SIDEBAR: &str = "sidebar";
pub const LAYOUT_COMPACT: &str = "compact";
pub const LAYOUT_LEGACY: &str = "legacy";
pub const LAYOUTS: [&str; 3] = [LAYOUT_SIDEBAR, LAYOUT_COMPACT, LAYOUT_LEGACY];
/// Who must use two-factor authentication: nobody, administrators, or everyone.
pub const TWO_FACTOR_REQUIREMENTS: [&str; 3] = ["none", "admins", "all"];

/// Where new backups are stored: on the node (`local`) or in S3-compatible storage (`s3`).
pub const BACKUP_DRIVER_KEY: &str = "backup_driver";
pub const BACKUP_DRIVERS: [&str; 2] = ["local", "s3"];
pub const S3_ENDPOINT_KEY: &str = "backup_s3_endpoint";
pub const S3_REGION_KEY: &str = "backup_s3_region";
pub const S3_BUCKET_KEY: &str = "backup_s3_bucket";
pub const S3_PREFIX_KEY: &str = "backup_s3_prefix";
pub const S3_ACCESS_KEY_KEY: &str = "backup_s3_access_key";
/// Stored encrypted with the app key.
pub const S3_SECRET_KEY_KEY: &str = "backup_s3_secret_key";
pub const S3_PATH_STYLE_KEY: &str = "backup_s3_path_style";

pub const ANNOUNCEMENT_ICONS: [&str; 5] = ["megaphone", "bell", "info", "triangle-alert", "sparkles"];
pub const SFTP_IP_MODES: [&str; 2] = [SFTP_IP_MODE_NODE_HOST, SFTP_IP_MODE_ALLOCATION_IP];

static THEME_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[a-zA-Z0-9_-]{1,64}\z").unwrap());
static VARIABLE_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[a-z0-9-]+\z").unwrap());
static HEX_COLOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A#[0-9a-fA-F]{3,8}\z").unwrap());
static COLOR_FUNCTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\A(?:rgb|rgba|hsl|hsla|oklch|oklab|lab|lch)\( *[0-9.%deg, /+-]+ *\)\z").unwrap());
static KEYWORD_OR_LENGTH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\A(?:transparent|currentcolor|inherit|initial|unset|none|0|[0-9]+(?:\.[0-9]+)?(?:px|rem|em|%|vh|vw))\z",
    )
    .unwrap()
});
static CSS_LENGTH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A(?:0|[0-9]+(?:\.[0-9]+)?(?:px|rem|em|%))\z").unwrap());
static QUOTED_FONT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A'[A-Za-z0-9 _-]+'\z").unwrap());
static BARE_FONT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A-?[A-Za-z][A-Za-z0-9-]*\z").unwrap());
/// Keys PHP's `json_decode` turns into integers, which the PHP panel then skips.
static INTEGER_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A(?:0|-?[1-9][0-9]*)\z").unwrap());

const FONT_LINKS: [(&str, &str); 8] = [
    (
        "IBM Plex Sans",
        "https://fonts.googleapis.com/css2?family=IBM+Plex+Sans:wght@400;500;600;700&display=swap",
    ),
    (
        "IBM Plex Mono",
        "https://fonts.googleapis.com/css2?family=IBM+Plex+Mono:wght@400;500;600&display=swap",
    ),
    (
        "JetBrains Mono",
        "https://fonts.googleapis.com/css2?family=JetBrains+Mono:wght@400;500;600&display=swap",
    ),
    (
        "Lora",
        "https://fonts.googleapis.com/css2?family=Lora:wght@400;500;600;700&display=swap",
    ),
    (
        "Playfair Display",
        "https://fonts.googleapis.com/css2?family=Playfair+Display:wght@400;500;600;700&display=swap",
    ),
    (
        "Ubuntu",
        "https://fonts.googleapis.com/css2?family=Ubuntu:wght@400;500;700&display=swap",
    ),
    (
        "Ubuntu Mono",
        "https://fonts.googleapis.com/css2?family=Ubuntu+Mono:wght@400;700&display=swap",
    ),
    (
        "Plus Jakarta Sans",
        "https://fonts.googleapis.com/css2?family=Plus+Jakarta+Sans:wght@400;500;600;700&display=swap",
    ),
];

/// The most recent settings any request loaded, for code that can't wait on the database, such
/// as the error page responder.
static LATEST: LazyLock<RwLock<Option<AppSettings>>> = LazyLock::new(|| RwLock::new(None));

/// All stored settings, read in one query.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppSettings {
    values: HashMap<String, Option<String>>,
    themes_path: PathBuf,
    fallback_name: String,
}

/// A theme someone can choose, as the admin settings page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThemeSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub swatches: Vec<String>,
}

impl AppSettings {
    /// Reads every setting, with themes from `storage/themes` and the configured `APP_NAME` as the
    /// fallback name.
    pub async fn load() -> laravel::Result<Self> {
        let rows = AppSetting::query().get().await?;
        let config = laravel::config();
        let settings = Self::from_values(
            rows.into_iter().map(|row| (row.key, row.value)),
            config.app.storage_path("themes"),
            config.app.name.clone(),
        );
        if let Ok(mut latest) = LATEST.write() {
            *latest = Some(settings.clone());
        }

        Ok(settings)
    }

    /// The settings the last request loaded, if any did.
    pub fn latest() -> Option<Self> {
        LATEST.read().ok().and_then(|latest| latest.clone())
    }

    pub fn from_values(
        values: impl IntoIterator<Item = (String, Option<String>)>,
        themes_path: impl Into<PathBuf>,
        fallback_name: impl Into<String>,
    ) -> Self {
        Self {
            values: values.into_iter().collect(),
            themes_path: themes_path.into(),
            fallback_name: fallback_name.into(),
        }
    }

    fn value(&self, key: &str) -> Option<&str> {
        self.values.get(key).and_then(Option::as_deref)
    }

    fn flag(&self, key: &str) -> bool {
        self.value(key) == Some("1")
    }

    pub fn app_name(&self) -> String {
        self.value(APP_NAME_KEY)
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.fallback_name)
            .to_owned()
    }

    pub fn announcement_enabled(&self) -> bool {
        self.flag(ANNOUNCEMENT_ENABLED_KEY)
    }

    pub fn announcement(&self) -> Option<String> {
        if !self.announcement_enabled() {
            return None;
        }

        self.value(ANNOUNCEMENT_KEY).map(str::to_owned)
    }

    pub fn announcement_type(&self) -> String {
        self.value(ANNOUNCEMENT_TYPE_KEY).unwrap_or("information").to_owned()
    }

    pub fn announcement_dismissable(&self) -> bool {
        self.flag(ANNOUNCEMENT_DISMISSABLE_KEY)
    }

    pub fn announcement_icon(&self) -> String {
        normalize_announcement_icon(self.value(ANNOUNCEMENT_ICON_KEY)).to_owned()
    }

    /// Whether telemetry is on: `SKYPORT_TELEMETRY_ENABLED` wins when set, then the stored
    /// setting. Telemetry is opt-in, so it is off until an administrator turns it on.
    pub fn telemetry_enabled(&self, env_override: Option<bool>) -> bool {
        env_override.unwrap_or_else(|| self.value(TELEMETRY_ENABLED_KEY) == Some("1"))
    }

    /// The URL the depot index is fetched from.
    pub fn depot_index_url(&self) -> String {
        self.value(DEPOT_INDEX_URL_KEY)
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .unwrap_or(crate::services::depot::DEFAULT_INDEX_URL)
            .to_owned()
    }

    /// When the panel last checked the depot index (ISO 8601).
    pub fn depot_checked_at(&self) -> Option<&str> {
        self.value(DEPOT_CHECKED_AT_KEY).filter(|at| !at.is_empty())
    }

    /// Why the last check of the depot index failed, if it did.
    pub fn depot_check_error(&self) -> Option<&str> {
        self.value(DEPOT_CHECK_ERROR_KEY).filter(|error| !error.is_empty())
    }

    pub fn allocations_enabled(&self) -> bool {
        self.flag(ALLOCATIONS_ENABLED_KEY)
    }

    /// The panel layout; the sidebar unless an admin picks another.
    pub fn layout(&self) -> &'static str {
        self.value(LAYOUT_KEY)
            .and_then(|layout| LAYOUTS.into_iter().find(|known| *known == layout))
            .unwrap_or(LAYOUT_SIDEBAR)
    }

    pub fn allocations_limit(&self) -> i64 {
        self.value(ALLOCATIONS_LIMIT_KEY)
            .map_or(0, |value| php_int(value).max(0))
    }

    pub fn sftp_ip_mode(&self) -> &'static str {
        match self.value(SFTP_IP_MODE_KEY) {
            Some(SFTP_IP_MODE_ALLOCATION_IP) => SFTP_IP_MODE_ALLOCATION_IP,
            _ => SFTP_IP_MODE_NODE_HOST,
        }
    }

    /// One of [`BACKUP_DRIVERS`]; `local` unless S3 is chosen.
    pub fn backup_driver(&self) -> &'static str {
        if self.value(BACKUP_DRIVER_KEY) == Some("s3") {
            "s3"
        } else {
            "local"
        }
    }

    /// What the backups settings form shows; the secret only as whether one is stored.
    pub fn s3_summary(&self) -> serde_json::Value {
        serde_json::json!({
            "endpoint": self.value(S3_ENDPOINT_KEY).unwrap_or_default(),
            "region": self.value(S3_REGION_KEY).unwrap_or("us-east-1"),
            "bucket": self.value(S3_BUCKET_KEY).unwrap_or_default(),
            "prefix": self.value(S3_PREFIX_KEY).unwrap_or_default(),
            "access_key": self.value(S3_ACCESS_KEY_KEY).unwrap_or_default(),
            "has_secret_key": self.value(S3_SECRET_KEY_KEY).is_some_and(|secret| !secret.is_empty()),
            "path_style": self.flag(S3_PATH_STYLE_KEY),
        })
    }

    /// The S3 storage, when every setting it needs is filled in and the secret decrypts.
    pub fn s3_config(&self) -> Option<crate::services::s3::S3Config> {
        let filled = |key| {
            self.value(key)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        let secret = laravel::crypt::decrypt_string(&filled(S3_SECRET_KEY_KEY)?).ok()?;

        Some(crate::services::s3::S3Config {
            endpoint: filled(S3_ENDPOINT_KEY)?,
            region: filled(S3_REGION_KEY).unwrap_or_else(|| "us-east-1".to_owned()),
            bucket: filled(S3_BUCKET_KEY)?,
            access_key: filled(S3_ACCESS_KEY_KEY)?,
            secret_key: secret,
            path_style: self.flag(S3_PATH_STYLE_KEY),
        })
    }

    /// Where a backup's archive is kept in the bucket.
    pub fn s3_object_key(&self, server_id: i64, backup_uuid: &str) -> String {
        let prefix = self.value(S3_PREFIX_KEY).unwrap_or_default().trim().trim_matches('/');
        if prefix.is_empty() {
            format!("servers/{server_id}/{backup_uuid}.tar.gz")
        } else {
            format!("{prefix}/servers/{server_id}/{backup_uuid}.tar.gz")
        }
    }

    pub fn uses_allocation_ip_for_sftp(&self) -> bool {
        self.sftp_ip_mode() == SFTP_IP_MODE_ALLOCATION_IP
    }

    /// One of [`TWO_FACTOR_REQUIREMENTS`]; `none` unless a valid value is stored.
    pub fn two_factor_requirement(&self) -> &'static str {
        match self.value(TWO_FACTOR_REQUIREMENT_KEY) {
            Some("admins") => "admins",
            Some("all") => "all",
            _ => "none",
        }
    }

    /// Whether an account (an administrator's or not) must have two-factor authentication.
    pub fn requires_two_factor(&self, is_admin: bool) -> bool {
        match self.two_factor_requirement() {
            "all" => true,
            "admins" => is_admin,
            _ => false,
        }
    }

    pub fn theme(&self) -> String {
        self.value(THEME_KEY)
            .filter(|theme| is_valid_theme_id(theme))
            .unwrap_or(DEFAULT_THEME)
            .to_owned()
    }

    pub fn available_themes(&self) -> Vec<ThemeSummary> {
        available_themes(&self.themes_path)
    }

    pub fn available_theme_ids(&self) -> Vec<String> {
        self.available_themes().into_iter().map(|theme| theme.id).collect()
    }

    /// The active theme's CSS, or `theme_id`'s, with every value checked against an allowlist.
    pub fn theme_css(&self, theme_id: Option<&str>) -> Option<String> {
        let theme = theme_id.map_or_else(|| self.theme(), str::to_owned);
        build_theme_css(&load_theme_data(&self.themes_path, &theme)?)
    }

    pub fn theme_variables(&self, theme_id: Option<&str>) -> Option<Vec<(String, String)>> {
        let theme = theme_id.map_or_else(|| self.theme(), str::to_owned);
        let data = load_theme_data(&self.themes_path, &theme)?;
        let variables = sanitize_css_variables(data.get("variables")?);
        (!variables.is_empty()).then_some(variables)
    }

    pub fn theme_font_links(&self, theme_id: Option<&str>) -> Vec<&'static str> {
        let theme = theme_id.map_or_else(|| self.theme(), str::to_owned);
        load_theme_data(&self.themes_path, &theme).map_or_else(Vec::new, |data| theme_font_links(&data))
    }
}

/// The request's settings, read once per request (once per call outside a request).
#[laravel::once]
pub async fn current() -> laravel::Result<std::sync::Arc<AppSettings>> {
    Ok(std::sync::Arc::new(AppSettings::load().await?))
}

/// Stores a setting, creating its row when it doesn't exist yet.
pub async fn put(key: &str, value: impl Into<String>) -> laravel::Result<()> {
    let value = value.into();
    match AppSetting::first_where(AppSetting::key.eq(key)).await? {
        Some(mut setting) => {
            laravel::model::update!(setting { value: Some(value) }).await?;
        }
        None => {
            create!(AppSetting { key: key, value: value }).await?;
        }
    }

    Ok(())
}

/// The backups settings form. An empty secret keeps the stored one.
pub struct BackupSettings<'a> {
    pub driver: &'a str,
    pub endpoint: &'a str,
    pub region: &'a str,
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub access_key: &'a str,
    pub secret_key: Option<&'a str>,
    pub path_style: bool,
}

pub async fn set_backup_settings(settings: &BackupSettings<'_>) -> laravel::Result<()> {
    put(BACKUP_DRIVER_KEY, settings.driver).await?;
    put(S3_ENDPOINT_KEY, settings.endpoint.trim()).await?;
    put(S3_REGION_KEY, settings.region.trim()).await?;
    put(S3_BUCKET_KEY, settings.bucket.trim()).await?;
    put(S3_PREFIX_KEY, settings.prefix.trim()).await?;
    put(S3_ACCESS_KEY_KEY, settings.access_key.trim()).await?;
    if let Some(secret) = settings.secret_key.filter(|secret| !secret.is_empty()) {
        put(S3_SECRET_KEY_KEY, laravel::crypt::encrypt_string(secret)?).await?;
    }
    put(S3_PATH_STYLE_KEY, if settings.path_style { "1" } else { "0" }).await
}

pub async fn set_app_name(name: &str) -> laravel::Result<()> {
    put(APP_NAME_KEY, name).await
}

pub async fn set_announcement(announcement: Option<&str>) -> laravel::Result<()> {
    put(ANNOUNCEMENT_KEY, announcement.unwrap_or_default()).await
}

pub async fn set_announcement_type(kind: &str) -> laravel::Result<()> {
    put(ANNOUNCEMENT_TYPE_KEY, kind).await
}

pub async fn set_announcement_enabled(enabled: bool) -> laravel::Result<()> {
    put(ANNOUNCEMENT_ENABLED_KEY, flag(enabled)).await
}

pub async fn set_announcement_dismissable(dismissable: bool) -> laravel::Result<()> {
    put(ANNOUNCEMENT_DISMISSABLE_KEY, flag(dismissable)).await
}

pub async fn set_announcement_icon(icon: &str) -> laravel::Result<()> {
    put(ANNOUNCEMENT_ICON_KEY, normalize_announcement_icon(Some(icon))).await
}

pub async fn set_telemetry_enabled(enabled: bool) -> laravel::Result<()> {
    put(TELEMETRY_ENABLED_KEY, flag(enabled)).await
}

pub async fn set_allocations_enabled(enabled: bool) -> laravel::Result<()> {
    put(ALLOCATIONS_ENABLED_KEY, flag(enabled)).await
}

pub async fn set_layout(layout: &str) -> laravel::Result<()> {
    if !LAYOUTS.contains(&layout) {
        return Err(laravel::Error::msg(format!("Invalid layout [{layout}].")));
    }

    put(LAYOUT_KEY, layout).await
}

pub async fn set_allocations_limit(limit: i64) -> laravel::Result<()> {
    put(ALLOCATIONS_LIMIT_KEY, limit.max(0).to_string()).await
}

pub async fn set_two_factor_requirement(requirement: &str) -> laravel::Result<()> {
    if !TWO_FACTOR_REQUIREMENTS.contains(&requirement) {
        return Err(laravel::Error::msg(format!(
            "Invalid two-factor requirement [{requirement}]."
        )));
    }

    put(TWO_FACTOR_REQUIREMENT_KEY, requirement).await
}

pub async fn set_sftp_ip_mode(mode: &str) -> laravel::Result<()> {
    if !SFTP_IP_MODES.contains(&mode) {
        return Err(laravel::Error::msg(format!("Invalid SFTP IP mode [{mode}].")));
    }

    put(SFTP_IP_MODE_KEY, mode).await
}

pub async fn set_theme(settings: &AppSettings, theme: &str) -> laravel::Result<()> {
    if !settings.available_theme_ids().iter().any(|id| id == theme) {
        return Err(laravel::Error::msg(format!("Invalid theme [{theme}].")));
    }

    put(THEME_KEY, theme).await
}

fn flag(value: bool) -> &'static str {
    if value { "1" } else { "0" }
}

/// PHP's `(int) $string`: the leading integer, or 0.
fn php_int(value: &str) -> i64 {
    let trimmed = value.trim_start();
    let end = trimmed
        .char_indices()
        .take_while(|(index, c)| c.is_ascii_digit() || (*index == 0 && (*c == '-' || *c == '+')))
        .last()
        .map_or(0, |(index, c)| index + c.len_utf8());

    trimmed[..end].parse().unwrap_or(0)
}

fn normalize_announcement_icon(icon: Option<&str>) -> &str {
    icon.filter(|icon| ANNOUNCEMENT_ICONS.contains(icon))
        .unwrap_or("megaphone")
}

pub fn is_valid_theme_id(theme_id: &str) -> bool {
    THEME_ID.is_match(theme_id)
}

/// The theme's file, only when the ID is valid and the file resolves inside the themes directory.
fn resolve_theme_file(themes_path: &Path, theme_id: &str) -> Option<PathBuf> {
    if !is_valid_theme_id(theme_id) {
        return None;
    }

    let directory = themes_path.canonicalize().ok().filter(|path| path.is_dir())?;
    let resolved = directory.join(format!("{theme_id}.json")).canonicalize().ok()?;
    let confined = resolved.is_file()
        && resolved.parent() == Some(directory.as_path())
        && resolved.file_stem().and_then(|stem| stem.to_str()) == Some(theme_id);

    confined.then_some(resolved)
}

fn load_theme_data(themes_path: &Path, theme_id: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
    let file = resolve_theme_file(themes_path, theme_id)?;
    let contents = std::fs::read_to_string(file).ok()?;

    match serde_json::from_str(&contents).ok()? {
        serde_json::Value::Object(data) => Some(data),
        _ => None,
    }
}

fn available_themes(themes_path: &Path) -> Vec<ThemeSummary> {
    let Some(directory) = themes_path.canonicalize().ok().filter(|path| path.is_dir()) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return Vec::new();
    };

    let mut themes: Vec<ThemeSummary> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                return None;
            }
            let id = path.file_stem()?.to_str()?.to_owned();
            let data = load_theme_data(&directory, &id)?;
            let name = data
                .get("name")?
                .as_str()
                .filter(|name| !name.trim().is_empty())?
                .to_owned();
            let description = data
                .get("description")
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_owned();
            let swatches = data
                .get("swatches")
                .and_then(|swatches| swatches.as_array())
                .map(|swatches| {
                    swatches
                        .iter()
                        .filter_map(|swatch| swatch.as_str())
                        .filter(|swatch| is_valid_css_variable_value(swatch))
                        .map(|swatch| swatch.trim().to_owned())
                        .collect()
                })
                .unwrap_or_default();

            Some(ThemeSummary {
                id,
                name,
                description,
                swatches,
            })
        })
        .collect();

    let priority = |id: &str| match id {
        "magma" => 0,
        "classic" => 1,
        _ => 99,
    };
    themes.sort_by(|a, b| priority(&a.id).cmp(&priority(&b.id)).then_with(|| a.name.cmp(&b.name)));

    themes
}

fn sanitize_css_variables(variables: &serde_json::Value) -> Vec<(String, String)> {
    let Some(variables) = variables.as_object() else {
        return Vec::new();
    };

    let mut sanitized: Vec<(String, String)> = Vec::new();
    for (key, value) in variables {
        let Some(value) = value.as_str() else { continue };
        if INTEGER_KEY.is_match(key) {
            continue;
        }
        let (key, value) = (key.trim(), value.trim());
        if !VARIABLE_KEY.is_match(key) || !is_valid_css_variable_value(value) {
            continue;
        }
        // A trimmed key can repeat another; PHP keeps the later value in the earlier position.
        match sanitized.iter_mut().find(|(existing, _)| existing == key) {
            Some(entry) => entry.1 = value.to_owned(),
            None => sanitized.push((key.to_owned(), value.to_owned())),
        }
    }

    sanitized
}

pub fn is_valid_css_variable_value(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() || value.len() > 128 {
        return false;
    }

    HEX_COLOR.is_match(value) || COLOR_FUNCTION.is_match(value) || KEYWORD_OR_LENGTH.is_match(value)
}

fn is_valid_css_length(value: &str) -> bool {
    CSS_LENGTH.is_match(value.trim())
}

pub fn sanitize_css_font_family(font_family: &str) -> Option<String> {
    let mut valid = Vec::new();
    for token in font_family.split(',') {
        let token = token.trim();
        if token.is_empty() || !(QUOTED_FONT.is_match(token) || BARE_FONT.is_match(token)) {
            return None;
        }
        valid.push(token);
    }

    (!valid.is_empty()).then(|| valid.join(", "))
}

fn theme_font_links(data: &serde_json::Map<String, serde_json::Value>) -> Vec<&'static str> {
    let fonts: Vec<String> = data
        .get("fonts")
        .and_then(|fonts| fonts.as_object())
        .map(|fonts| {
            fonts
                .values()
                .filter_map(|font| font.as_str())
                .filter_map(sanitize_css_font_family)
                .collect()
        })
        .unwrap_or_default();
    if fonts.is_empty() {
        return Vec::new();
    }

    let joined = fonts.join(" ");
    FONT_LINKS
        .iter()
        .filter(|(name, _)| joined.contains(name))
        .map(|(_, url)| *url)
        .collect()
}

fn build_theme_css(data: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    let variables = data.get("variables").map(sanitize_css_variables).unwrap_or_default();
    let light_variables = data
        .get("light_variables")
        .map(sanitize_css_variables)
        .unwrap_or_default();
    let fonts = data.get("fonts").and_then(|fonts| fonts.as_object());
    let radius = data
        .get("radius")
        .and_then(|radius| radius.as_str())
        .filter(|radius| is_valid_css_length(radius))
        .map(str::trim);

    let declarations = |variables: &[(String, String)]| {
        let mut lines: Vec<String> = variables
            .iter()
            .map(|(key, value)| format!("--{key}: {value};"))
            .collect();
        if let Some(radius) = radius {
            lines.push(format!("--radius: {radius};"));
        }
        lines
    };

    let mut parts = Vec::new();
    let dark = declarations(&variables);
    if !dark.is_empty() && !(variables.is_empty() && radius.is_none()) {
        parts.push(format!(".dark {{ {} }}", dark.join(" ")));
    }
    if !light_variables.is_empty() {
        parts.push(format!(":root {{ {} }}", declarations(&light_variables).join(" ")));
    }

    let font = |key: &str| {
        fonts
            .and_then(|fonts| fonts.get(key))
            .and_then(|font| font.as_str())
            .and_then(sanitize_css_font_family)
    };
    if let Some(sans) = font("sans") {
        parts.push(format!(
            "body, button, input, select, textarea {{ font-family: {sans}; }}"
        ));
    }
    if let Some(heading) = font("heading") {
        parts.push(format!("h1,h2,h3,h4,h5,h6 {{ font-family: {heading}; }}"));
    }
    if let Some(mono) = font("mono") {
        parts.push(format!("code,pre,kbd,.font-mono {{ font-family: {mono} !important; }}"));
    }

    (!parts.is_empty()).then(|| parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(values: &[(&str, &str)]) -> AppSettings {
        AppSettings::from_values(
            values
                .iter()
                .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned()))),
            concat!(env!("CARGO_MANIFEST_DIR"), "/storage/themes"),
            "Skyport",
        )
    }

    #[test]
    fn defaults_match_the_php_panel() {
        let defaults = settings(&[]);
        assert_eq!(defaults.app_name(), "Skyport");
        assert_eq!(defaults.announcement(), None);
        assert!(!defaults.announcement_enabled());
        assert_eq!(defaults.announcement_type(), "information");
        assert!(!defaults.announcement_dismissable());
        assert_eq!(defaults.announcement_icon(), "megaphone");
        assert!(!defaults.telemetry_enabled(None));
        assert!(!defaults.allocations_enabled());
        assert_eq!(defaults.layout(), LAYOUT_SIDEBAR);
        assert_eq!(defaults.allocations_limit(), 0);
        assert_eq!(defaults.sftp_ip_mode(), SFTP_IP_MODE_NODE_HOST);
        assert!(!defaults.uses_allocation_ip_for_sftp());
        assert_eq!(defaults.theme(), DEFAULT_THEME);
    }

    #[test]
    fn the_two_factor_requirement_covers_admins_or_everyone() {
        let none = settings(&[]);
        assert_eq!(none.two_factor_requirement(), "none");
        assert!(!none.requires_two_factor(true));
        assert!(!none.requires_two_factor(false));

        let admins = settings(&[(TWO_FACTOR_REQUIREMENT_KEY, "admins")]);
        assert_eq!(admins.two_factor_requirement(), "admins");
        assert!(admins.requires_two_factor(true));
        assert!(!admins.requires_two_factor(false));

        let all = settings(&[(TWO_FACTOR_REQUIREMENT_KEY, "all")]);
        assert_eq!(all.two_factor_requirement(), "all");
        assert!(all.requires_two_factor(true));
        assert!(all.requires_two_factor(false));

        let unknown = settings(&[(TWO_FACTOR_REQUIREMENT_KEY, "everyone")]);
        assert_eq!(unknown.two_factor_requirement(), "none");
    }

    #[test]
    fn stored_values_are_read_and_normalized() {
        let stored = settings(&[
            (APP_NAME_KEY, "My Panel"),
            (ANNOUNCEMENT_KEY, "Maintenance tonight"),
            (ANNOUNCEMENT_ENABLED_KEY, "1"),
            (ANNOUNCEMENT_TYPE_KEY, "warning"),
            (ANNOUNCEMENT_DISMISSABLE_KEY, "1"),
            (ANNOUNCEMENT_ICON_KEY, "bell"),
            (TELEMETRY_ENABLED_KEY, "0"),
            (ALLOCATIONS_ENABLED_KEY, "1"),
            (LAYOUT_KEY, LAYOUT_LEGACY),
            (ALLOCATIONS_LIMIT_KEY, "12abc"),
            (SFTP_IP_MODE_KEY, SFTP_IP_MODE_ALLOCATION_IP),
            (THEME_KEY, "dracula"),
        ]);
        assert_eq!(stored.app_name(), "My Panel");
        assert_eq!(stored.announcement().as_deref(), Some("Maintenance tonight"));
        assert_eq!(stored.announcement_type(), "warning");
        assert!(stored.announcement_dismissable());
        assert_eq!(stored.announcement_icon(), "bell");
        assert!(!stored.telemetry_enabled(None));
        assert!(stored.telemetry_enabled(Some(true)));
        assert!(stored.allocations_enabled());
        assert_eq!(stored.layout(), LAYOUT_LEGACY);
        assert_eq!(stored.allocations_limit(), 12);
        assert!(stored.uses_allocation_ip_for_sftp());
        assert_eq!(stored.theme(), "dracula");
    }

    #[test]
    fn invalid_values_fall_back() {
        let stored = settings(&[
            (APP_NAME_KEY, ""),
            (ANNOUNCEMENT_ICON_KEY, "skull"),
            (ALLOCATIONS_LIMIT_KEY, "-5"),
            (SFTP_IP_MODE_KEY, "other"),
            (LAYOUT_KEY, "fancy"),
            (THEME_KEY, "../etc/passwd"),
            (ANNOUNCEMENT_KEY, "hidden"),
        ]);
        assert_eq!(stored.app_name(), "Skyport");
        assert_eq!(stored.announcement_icon(), "megaphone");
        assert_eq!(stored.allocations_limit(), 0);
        assert_eq!(stored.sftp_ip_mode(), SFTP_IP_MODE_NODE_HOST);
        assert_eq!(stored.layout(), LAYOUT_SIDEBAR);
        assert_eq!(stored.theme(), DEFAULT_THEME);
        assert_eq!(stored.announcement(), None);
    }

    #[test]
    fn php_int_reads_leading_digits() {
        assert_eq!(php_int("42"), 42);
        assert_eq!(php_int(" 7 apples"), 7);
        assert_eq!(php_int("-3"), -3);
        assert_eq!(php_int("abc"), 0);
        assert_eq!(php_int(""), 0);
    }

    #[test]
    fn lists_the_bundled_themes_with_magma_first() {
        let themes = settings(&[]).available_themes();
        assert!(themes.len() > 2);
        assert_eq!(themes[0].id, "magma");
        assert_eq!(themes[1].id, "classic");
        assert!(themes.iter().all(|theme| is_valid_theme_id(&theme.id)));
    }

    #[test]
    fn builds_the_default_theme_css() {
        let css = settings(&[]).theme_css(None).expect("magma has css");
        assert!(css.starts_with(".dark { --background: oklch(0.145 0 0);"), "{css}");
        assert!(settings(&[]).theme_variables(None).is_some());
        assert_eq!(settings(&[]).theme_css(Some("missing")), None);
        assert_eq!(settings(&[]).theme_css(Some("../magma")), None);
    }

    #[test]
    fn css_values_are_allowlisted() {
        for valid in [
            "#fff",
            "#d92400",
            "oklch(0.145 0 0)",
            "rgba(217, 36, 0, 0.1)",
            "0",
            "1.5rem",
            "none",
            "HSL(10deg, 5%, 5%)",
        ] {
            assert!(is_valid_css_variable_value(valid), "{valid}");
        }
        for invalid in [
            "",
            "red; } body { x",
            "url(evil)",
            "#ggg",
            "expression(alert(1))",
            &"1".repeat(129),
            "1.5 rem",
        ] {
            assert!(!is_valid_css_variable_value(invalid), "{invalid:?}");
        }
    }

    #[test]
    fn font_families_are_allowlisted() {
        assert_eq!(
            sanitize_css_font_family("'IBM Plex Sans', sans-serif").as_deref(),
            Some("'IBM Plex Sans', sans-serif")
        );
        assert_eq!(
            sanitize_css_font_family("Inter,  system-ui").as_deref(),
            Some("Inter, system-ui")
        );
        assert_eq!(sanitize_css_font_family("Inter;}body{color:red"), None);
        assert_eq!(sanitize_css_font_family("Inter,,Arial"), None);
        assert_eq!(sanitize_css_font_family("\"Inter\""), None);
    }

    #[test]
    fn theme_css_from_data() {
        let data = serde_json::json!({
            "variables": { "background": "#000", "bad": "url(x)", "0": "#fff", "Upper": "#fff" },
            "light_variables": { "background": "#fff" },
            "radius": "0.5rem",
            "fonts": { "sans": "'IBM Plex Sans', sans-serif", "heading": "Lora", "mono": "bad;font" }
        });
        let data = data.as_object().unwrap();

        assert_eq!(
            build_theme_css(data).as_deref(),
            Some(
                ".dark { --background: #000; --radius: 0.5rem; } :root { --background: #fff; --radius: 0.5rem; } \
                 body, button, input, select, textarea { font-family: 'IBM Plex Sans', sans-serif; } \
                 h1,h2,h3,h4,h5,h6 { font-family: Lora; }"
            )
        );
        assert_eq!(
            theme_font_links(data),
            vec![
                "https://fonts.googleapis.com/css2?family=IBM+Plex+Sans:wght@400;500;600;700&display=swap",
                "https://fonts.googleapis.com/css2?family=Lora:wght@400;500;600;700&display=swap",
            ]
        );
        assert_eq!(build_theme_css(serde_json::json!({}).as_object().unwrap()), None);
        assert_eq!(
            build_theme_css(serde_json::json!({ "radius": "1rem" }).as_object().unwrap()).as_deref(),
            Some(".dark { --radius: 1rem; }")
        );
    }

    /// Every bundled theme renders exactly as the PHP panel renders it (fixture made with
    /// `AppSettingsService` at ce91af7).
    #[test]
    fn bundled_themes_match_the_php_panel() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/php_themes.json")).unwrap();
        let settings = settings(&[]);

        assert_eq!(
            serde_json::to_value(settings.available_themes()).unwrap(),
            fixture["themes"]
        );
        for (id, css) in fixture["css"].as_object().unwrap() {
            assert_eq!(settings.theme_css(Some(id)).as_deref(), css.as_str(), "{id}");
            let links: Vec<&str> = fixture["fonts"][id]
                .as_array()
                .unwrap()
                .iter()
                .map(|link| link.as_str().unwrap())
                .collect();
            assert_eq!(settings.theme_font_links(Some(id)), links, "{id}");
        }
    }

    /// A themes directory of its own, removed when dropped.
    struct ThemesDir(PathBuf);

    impl ThemesDir {
        fn new(files: &[(&str, &str)]) -> Self {
            let dir = std::env::temp_dir().join(format!("skyport-themes-{}", crate::support::random::alphanumeric(16)));
            std::fs::create_dir_all(&dir).unwrap();
            for (name, contents) in files {
                std::fs::write(dir.join(name), contents).unwrap();
            }
            Self(dir)
        }

        fn settings(&self) -> AppSettings {
            AppSettings::from_values([], &self.0, "Skyport")
        }
    }

    impl Drop for ThemesDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn theme_readers_reject_traversal_and_case_mismatches() {
        let settings = settings(&[]);
        for id in [
            "../../composer",
            "..\\..\\composer",
            "MAGMA",
            "magma\0",
            "magma\n",
            "does-not-exist",
        ] {
            assert_eq!(settings.theme_css(Some(id)), None, "{id:?}");
            assert_eq!(settings.theme_variables(Some(id)), None, "{id:?}");
            assert!(settings.theme_font_links(Some(id)).is_empty(), "{id:?}");
            assert!(
                !settings.available_theme_ids().iter().any(|theme| theme == id),
                "{id:?}"
            );
        }
    }

    #[test]
    fn malformed_and_unnamed_theme_files_are_not_listed() {
        let dir = ThemesDir::new(&[
            ("broken.json", "{not valid json"),
            ("unnamed.json", r##"{"variables":{"brand":"#112233"}}"##),
            ("good.json", r#"{"name":"Good"}"#),
        ]);

        assert_eq!(dir.settings().available_theme_ids(), vec!["good".to_owned()]);
    }

    #[test]
    fn css_injection_payloads_are_dropped() {
        let payload = serde_json::json!({
            "name": "Malicious Theme",
            "description": "Test theme for CSS injection hardening.",
            "variables": {
                "brand": "#ff00aa",
                "background": "red; } </style><script>alert(1)</script><style>.x{--a:1",
                "accent": "url(https://evil.example/leak)",
                "foo: red; } body { display: none } .x { --bar": "#112233",
            },
            "light_variables": {
                "background": "@import url(https://evil.example/x.css)",
                "foreground": "#111111",
            },
            "radius": "0; } body { background: url(https://evil.example) }",
            "fonts": {
                "sans": "'Inter'; } </style><script>alert(1)</script>",
                "heading": "'Playfair Display', 'Georgia', serif",
                "mono": "'JetBrains Mono', url(https://evil.example)",
            },
            "swatches": ["#ff00aa", "url(https://evil.example)"],
        });
        let dir = ThemesDir::new(&[("malicious-theme.json", &payload.to_string())]);
        let settings = dir.settings();
        let css = settings.theme_css(Some("malicious-theme")).unwrap();

        assert!(css.contains("--brand: #ff00aa;"));
        assert!(css.contains("--foreground: #111111;"));
        assert!(css.contains("h1,h2,h3,h4,h5,h6 { font-family: 'Playfair Display', 'Georgia', serif; }"));
        for forbidden in [
            "</style>",
            "<script>",
            "url(",
            "@import",
            "evil.example",
            "display: none",
            "--radius:",
        ] {
            assert!(!css.contains(forbidden), "{forbidden}");
        }
        assert_eq!(
            settings.theme_variables(Some("malicious-theme")),
            Some(vec![("brand".to_owned(), "#ff00aa".to_owned())])
        );
        assert_eq!(
            settings.theme_font_links(Some("malicious-theme")),
            vec!["https://fonts.googleapis.com/css2?family=Playfair+Display:wght@400;500;600;700&display=swap"]
        );
        assert_eq!(settings.available_themes()[0].swatches, vec!["#ff00aa".to_owned()]);
    }

    #[test]
    fn vendor_prefixed_fonts_are_kept() {
        let dir = ThemesDir::new(&[(
            "apple.json",
            r#"{"name":"Apple","fonts":{"sans":"-apple-system, BlinkMacSystemFont, 'Inter', sans-serif"}}"#,
        )]);

        assert_eq!(
            dir.settings().theme_css(Some("apple")).as_deref(),
            Some(
                "body, button, input, select, textarea { font-family: -apple-system, BlinkMacSystemFont, 'Inter', sans-serif; }"
            )
        );
    }

    #[test]
    fn malformed_or_type_confused_theme_files_are_ignored() {
        let type_confused = serde_json::json!({
            "name": ["not", "a", "string"],
            "description": ["nested"],
            "variables": "not-an-array",
            "light_variables": 123,
            "radius": ["0.5rem"],
            "fonts": { "sans": ["array"], "heading": 42, "mono": { "nested": true } },
            "swatches": "not-an-array",
        })
        .to_string();
        let nested = serde_json::json!({
            "name": "Nested Vars",
            "variables": { "brand": ["nested"] },
            "light_variables": { "background": ["nested"] },
        })
        .to_string();

        for contents in ["{broken json", "\"just a string\"", &type_confused, &nested] {
            let dir = ThemesDir::new(&[("malformed-theme.json", contents)]);
            let settings = AppSettings::from_values(
                [(THEME_KEY.to_owned(), Some("malformed-theme".to_owned()))],
                &dir.0,
                "Skyport",
            );
            assert_eq!(settings.theme_css(None), None, "{contents}");
            assert_eq!(settings.theme_variables(None), None, "{contents}");
            assert!(settings.theme_font_links(None).is_empty(), "{contents}");
            let _ = settings.available_themes();
        }
    }
}
