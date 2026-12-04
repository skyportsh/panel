//! `/admin/settings` (`SettingsController`): the panel name, announcement, telemetry,
//! allocation, SFTP, two-factor and theme settings.

use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::mail::{self, Mailable};
use laravel::prelude::*;
use laravel::validation::{Rule, Rules, Sometimes, ValidatesRequest};
use serde_json::json;

use super::{back_with_error, success};
use crate::config::Skyport;
use crate::models::{AppSetting, User};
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
                "layout": settings.layout(),
                "allocations_limit": settings.allocations_limit(),
                "sftp_ip_mode": settings.sftp_ip_mode(),
                "theme": settings.theme(),
                "two_factor_requirement": settings.two_factor_requirement(),
            }),
            backups => json!({
                "driver": settings.backup_driver(),
                "s3": settings.s3_summary(),
            }),
            themes => settings.available_themes(),
            mail => crate::config::mail::summary(&laravel::config().mail),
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
    #[validate(one_of("sidebar", "compact", "legacy").message("The selected layout is invalid."))]
    layout: Option<String>,
    #[validate(min_value(0), max_value(100))]
    allocations_limit: Option<i64>,
    #[validate(one_of("node_host", "allocation_ip").message("The selected SFTP IP mode is invalid."))]
    sftp_ip_mode: Option<String>,
    #[validate(max_length(64))]
    theme: Sometimes<Option<String>>,
    #[validate(one_of("none", "admins", "all").message("The selected two-factor requirement is invalid."))]
    two_factor_requirement: Option<String>,
}

impl ValidatesRequest for UpdateSettings {
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        request.authenticated().await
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
    if let Some(layout) = input.layout.as_deref() {
        app_settings::set_layout(layout).await?;
    }
    app_settings::set_allocations_limit(input.allocations_limit.unwrap_or(0)).await?;
    if let Some(mode) = input.sftp_ip_mode.as_deref() {
        app_settings::set_sftp_ip_mode(mode).await?;
    }
    if let Some(requirement) = input.two_factor_requirement.as_deref() {
        app_settings::set_two_factor_requirement(requirement).await?;
    }
    if let Sometimes::Present(theme) = &input.theme {
        app_settings::set_theme(&settings, theme.as_deref().unwrap_or(app_settings::DEFAULT_THEME)).await?;
    }

    Ok(success("Settings updated."))
}

/// The backups tab: where new backups are stored, and the S3 storage.
#[laravel::input]
#[validate(authenticated)]
pub struct UpdateBackupSettings {
    #[validate(required, one_of("local", "s3").message("The selected backup storage is invalid."))]
    driver: String,
    #[validate(max_length(255))]
    endpoint: Option<String>,
    #[validate(max_length(64))]
    region: Option<String>,
    #[validate(max_length(255))]
    bucket: Option<String>,
    #[validate(max_length(255))]
    prefix: Option<String>,
    #[validate(max_length(255))]
    access_key: Option<String>,
    /// Empty keeps the stored secret.
    #[validate(max_length(1024))]
    secret_key: Option<String>,
    #[serde(default)]
    path_style: bool,
}

impl UpdateBackupSettings {
    fn settings(&self) -> app_settings::BackupSettings<'_> {
        app_settings::BackupSettings {
            driver: &self.driver,
            endpoint: self.endpoint.as_deref().unwrap_or_default(),
            region: self.region.as_deref().unwrap_or_default(),
            bucket: self.bucket.as_deref().unwrap_or_default(),
            prefix: self.prefix.as_deref().unwrap_or_default(),
            access_key: self.access_key.as_deref().unwrap_or_default(),
            secret_key: self.secret_key.as_deref(),
            path_style: self.path_style,
        }
    }
}

/// Saves the backups settings. Choosing S3 needs every S3 field filled in, so new backups can't
/// fail on a half-finished setup.
pub async fn update_backups(Valid(input): Valid<UpdateBackupSettings>) -> laravel::Result<Redirect> {
    let current = app_settings::current().await?;
    if input.driver == "s3" {
        let has_secret = input.secret_key.as_deref().is_some_and(|secret| !secret.is_empty())
            || current.s3_summary()["has_secret_key"] == json!(true);
        for (field, value, label) in [
            ("endpoint", &input.endpoint, "endpoint"),
            ("bucket", &input.bucket, "bucket"),
            ("access_key", &input.access_key, "access key ID"),
        ] {
            if value.as_deref().is_none_or(|value| value.trim().is_empty()) {
                return Err(crate::http::handlers::invalid(
                    field,
                    &format!("Enter the S3 {label} to store backups in S3."),
                ));
            }
        }
        if !has_secret {
            return Err(crate::http::handlers::invalid(
                "secret_key",
                "Enter the S3 secret access key.",
            ));
        }
        if let Some(endpoint) = input.endpoint.as_deref()
            && !(endpoint.trim().starts_with("https://") || endpoint.trim().starts_with("http://"))
        {
            return Err(crate::http::handlers::invalid(
                "endpoint",
                "The endpoint must start with https:// or http://.",
            ));
        }
    }
    app_settings::set_backup_settings(&input.settings()).await?;

    Ok(success("Backup settings updated."))
}

/// Checks that the saved S3 settings can reach and list the bucket.
pub async fn test_backups() -> laravel::Result<Redirect> {
    let Some(config) = app_settings::current().await?.s3_config() else {
        return Ok(back_with_error("s3", "Save the S3 settings first."));
    };

    Ok(match config.check().await {
        Ok(()) => success(format!("Connected to the {} bucket.", config.bucket)),
        Err(message) => back_with_error("s3", message),
    })
}

/// The email the settings page sends to check the mail setup.
#[derive(Mailable)]
#[mail(subject = "Test email from {app_name}")]
pub struct TestEmail {
    pub app_name: String,
    pub mailer: String,
}

/// Sends a [`TestEmail`] to the admin asking, through the configured mailer.
pub async fn send_test_mail(user: Authenticated<User>) -> laravel::Result<Redirect> {
    let config = laravel::config();
    let mailer = config.mail.default.clone();
    let email = TestEmail {
        app_name: app_settings::current().await?.app_name(),
        mailer: mailer.clone(),
    };

    if let Err(error) = mail::to(&*user).send(email).await {
        return Ok(back_with_error(
            "mail",
            format!("The test email couldn't be sent: {error}"),
        ));
    }

    Ok(success(if matches!(mailer.as_str(), "log" | "array") {
        format!("The {mailer} mailer wrote the test email to the log instead of sending it.")
    } else {
        format!("Test email sent to {}.", user.email)
    }))
}
