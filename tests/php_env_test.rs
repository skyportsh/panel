//! The PHP panel's `.env.example`, as `environment:setup` copies it and as existing installs have
//! it, boots the Rust panel unchanged (docs/architecture.md: "Keep `.env` as it is").

use std::path::PathBuf;

use app::config::mail::{SMTP_TIMEOUT, SmtpSecurity, SmtpSettings};
use app::config::php_env::PhpEnv;
use app::testing::TEST_APP_KEY;
use laravel::config::Env;
use laravel::config::logging::LogChannel;
use laravel::config::mail::MailerConfig;
use laravel::config::session::Driver;
use laravel::testing::prelude::*;

/// `.env.example`'s variables, as the framework reads `.env` (with `${APP_NAME}` expanded).
fn env_example() -> Vec<(String, String)> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".env.example");
    dotenvy::from_path_iter(path)
        .expect(".env.example exists")
        .collect::<Result<_, _>>()
        .expect(".env.example parses")
}

/// A directory of its own for the install's database and logs.
fn install_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("skyport-php-env-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("storage/logs")).unwrap();
    dir
}

/// The panel built from `.env.example` with only what every install sets after copying it: an
/// `APP_KEY`, and here a database and base path of the test's own instead of the repository's.
fn php_env_example_app() -> Application {
    let dir = install_dir();
    let mut vars = env_example();
    vars.extend([
        ("APP_KEY".to_owned(), TEST_APP_KEY.to_owned()),
        ("APP_BASE_PATH".to_owned(), dir.display().to_string()),
        (
            "DB_DATABASE".to_owned(),
            dir.join("database.sqlite").display().to_string(),
        ),
    ]);

    app::configure_with_env(Env::from_iter(vars)).create()
}

#[laravel::test(app = php_env_example_app)]
async fn the_php_env_example_boots(app: Application) {
    let config = laravel::config();

    // LOG_CHANNEL=stack with LOG_STACK=single writes storage/logs/laravel.<date>.log.
    assert_eq!(config.logging.channels, [LogChannel::daily()]);
    assert_eq!(config.logging.path, PathBuf::from("storage/logs"));
    assert_eq!(config.logging.level.as_str(), "debug");

    // MAIL_MAILER=smtp with the example's relay, port and credentials.
    assert_eq!(config.mail.default, "smtp");
    assert_eq!(config.mail.from.email(), "noreply@altare.gg");
    assert_eq!(config.mail.from.name(), Some("Skyport"));
    let MailerConfig::Custom(smtp) = &config.mail.mailers["smtp"] else {
        panic!("smtp is the panel's own transport");
    };
    let settings = laravel::config::DriverSettings::downcast::<SmtpSettings>(smtp.settings.as_ref(), "smtp")
        .expect("the smtp mailer has its settings");
    assert_eq!(
        *settings,
        SmtpSettings {
            host: "smtp.eu1.unione.io".into(),
            port: 587,
            security: SmtpSecurity::StartTlsWhenOffered,
            username: Some("your-unione-username".into()),
            password: Some("your-unione-password".into()),
            verify_peer: true,
            local_domain: Some("localhost".into()),
            timeout: SMTP_TIMEOUT,
        }
    );

    // The PHP panel's drivers, over its tables.
    assert_eq!(config.cache.default, "database");
    assert_eq!(config.session.driver, Driver::Database);
    assert_eq!(config.queue.default, "database");
    assert_eq!(config.broadcasting.default, "log");
    assert_eq!(config.filesystems.default, "local");

    app.get("/up").await.assert_ok();
}

#[laravel::test]
fn the_php_env_example_needs_only_the_log_channel_translated() {
    let php = PhpEnv::read(&Env::from_iter(env_example()));

    assert_eq!(php.overrides, [("LOG_CHANNEL".to_owned(), "daily".to_owned())]);
    assert_eq!(php.translated, ["LOG_CHANNEL=stack (LOG_STACK=single) is daily"]);
    assert!(php.dropped.is_empty());
}

#[laravel::test]
fn unsupported_php_values_stop_the_panel_with_the_supported_values() {
    let mut vars = env_example();
    vars.extend([
        ("APP_KEY".to_owned(), TEST_APP_KEY.to_owned()),
        ("MAIL_MAILER".to_owned(), "postmark".to_owned()),
    ]);

    let Err(error) = app::configure_with_env(Env::from_iter(vars)).try_create() else {
        panic!("postmark isn't supported");
    };

    let message = error.to_string();
    assert!(message.contains("MAIL_MAILER"), "{message}");
    assert!(message.contains(app::config::mail::SUPPORTED_MAILERS), "{message}");
}
