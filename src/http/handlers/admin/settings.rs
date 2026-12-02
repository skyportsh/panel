//! `/admin/settings` (`SettingsController`): the panel name, announcement, telemetry,
//! allocation, SFTP and theme settings.

use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::validation::{Rule, Rules, Sometimes, ValidatesRequest};
use serde_json::json;

use super::success;
use crate::config::Skyport;
use crate::models::AppSetting;
use crate::services::app_settings::{self, ANNOUNCEMENT_KEY};

pub async fn index() -> laravel::Result<Response> {
    let settings = app_settings::current().await?;
    let announcement = AppSetting::query()
        .filter(AppSetting::key.eq(ANNOUNCEMENT_KEY))
        .value(AppSetting::value)
        .await?
        .flatten()
        .unwrap_or_default();

    Ok(inertia::render(
        "admin/settings",
        props! {
            settings => json!({
                "app_name": settings.app_name(),
                "announcement": announcement,
                "announcement_enabled": settings.announcement_enabled(),
                "announcement_type": settings.announcement_type(),
                "announcement_dismissable": settings.announcement_dismissable(),
                "announcement_icon": settings.announcement_icon(),
                "telemetry_enabled": settings.telemetry_enabled(Skyport::current().telemetry_override()),
                "allocations_enabled": settings.allocations_enabled(),
                "allocations_limit": settings.allocations_limit(),
                "sftp_ip_mode": settings.sftp_ip_mode(),
                "theme": settings.theme(),
            }),
            themes => settings.available_themes(),
        },
    )
    .into_response())
}

/// The PHP panel's `UpdateAppSettingsRequest`. Checkboxes the form leaves out are off.
#[laravel::input]
pub struct UpdateSettings {
    #[validate(required.message("Please enter an application name."), max_length(255))]
    app_name: String,
    #[validate(max_length(1000))]
    announcement: Option<String>,
    #[serde(default)]
    announcement_enabled: bool,
    #[validate(one_of("success", "warning", "alert", "update", "information"))]
    announcement_type: Option<String>,
    #[serde(default)]
    announcement_dismissable: bool,
    #[validate(one_of("megaphone", "bell", "info", "triangle-alert", "sparkles"))]
    announcement_icon: Option<String>,
    #[serde(default)]
    telemetry_enabled: bool,
    #[serde(default)]
    allocations_enabled: bool,
    #[validate(min_value(0), max_value(100))]
    allocations_limit: Option<i64>,
    #[validate(one_of("node_host", "allocation_ip").message("The selected SFTP IP mode is invalid."))]
    sftp_ip_mode: Option<String>,
    #[validate(max_length(64))]
    theme: Sometimes<Option<String>>,
}

impl ValidatesRequest for UpdateSettings {
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        Ok(request.authenticated().await?)
    }

    /// Only a theme the themes directory offers may be chosen, so a crafted ID can't reach the
    /// filesystem.
    async fn rules(&self, _request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let themes = app_settings::current().await?.available_theme_ids();

        Ok(rules.field(
            "theme",
            [Rule::one_of(themes).message("The selected theme is invalid.")],
        ))
    }
}

pub async fn update(Valid(input): Valid<UpdateSettings>) -> laravel::Result<Redirect> {
    let settings = app_settings::current().await?;

    app_settings::set_app_name(&input.app_name).await?;
    app_settings::set_announcement(input.announcement.as_deref()).await?;
    app_settings::set_announcement_enabled(input.announcement_enabled).await?;
    app_settings::set_announcement_type(input.announcement_type.as_deref().unwrap_or("information")).await?;
    app_settings::set_announcement_dismissable(input.announcement_dismissable).await?;
    app_settings::set_announcement_icon(
        input
            .announcement_icon
            .as_deref()
            .unwrap_or(&settings.announcement_icon()),
    )
    .await?;
    app_settings::set_telemetry_enabled(input.telemetry_enabled).await?;
    app_settings::set_allocations_enabled(input.allocations_enabled).await?;
    app_settings::set_allocations_limit(input.allocations_limit.unwrap_or(0)).await?;
    if let Some(mode) = input.sftp_ip_mode.as_deref() {
        app_settings::set_sftp_ip_mode(mode).await?;
    }
    if let Sometimes::Present(theme) = &input.theme {
        app_settings::set_theme(&settings, theme.as_deref().unwrap_or(app_settings::DEFAULT_THEME)).await?;
    }

    Ok(success("Settings updated."))
}
