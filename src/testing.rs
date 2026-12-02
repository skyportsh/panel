use laravel::Application;
use laravel::foundation::ApplicationBuilder;

/// The `APP_KEY` every test runs with (32 bytes of `0x01`..`0x20`).
pub const TEST_APP_KEY: &str = "base64:AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA=";

/// Create a fresh application for tests, reading `.env.testing` or `.env` with the overrides below.
pub fn create() -> Application {
    configure().create()
}

pub fn configure() -> ApplicationBuilder {
    crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_DEBUG", "true"),
            // A fixed key, so tests can decrypt fixtures that PHP encrypted with it.
            ("APP_KEY", TEST_APP_KEY),
            ("APP_PREVIOUS_KEYS", ""),
            ("APP_URL", "http://localhost"),
            ("DATABASE_URL", ""),
            ("DB_URL", ""),
            ("DB_CONNECTION", "sqlite"),
            ("DB_DATABASE", "storage/app/testing.sqlite"),
            ("BCRYPT_ROUNDS", "4"),
            ("BROADCAST_CONNECTION", "discard"),
            ("CACHE_STORE", "memory"),
            ("FEATURE_STORE", "memory"),
            ("INERTIA_SSR", "false"),
            ("MAIL_MAILER", "log"),
            ("OTEL_SDK_DISABLED", "true"),
            ("QUEUE_CONNECTION", "sync"),
            ("SESSION_DRIVER", "memory"),
            ("SMS_SENDER", "log"),
            ("WORKFLOW_STORE", "memory"),
        ])
        .refresh_database()
}
