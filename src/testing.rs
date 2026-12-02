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

/// A verified user with the password `password`.
pub async fn user() -> laravel::Result<crate::models::User> {
    crate::models::User::factory().create().await
}

/// A verified admin with the password `password`.
pub async fn admin() -> laravel::Result<crate::models::User> {
    crate::models::User::factory().admin().create().await
}

/// Stores a password hash as-is, such as one PHP made, bypassing the model's hashing.
pub async fn set_password_hash(user: &crate::models::User, hash: &str) -> laravel::Result<()> {
    let id = user.id;
    laravel::db::query!("update users set password = {hash} where id = {id}")
        .update()
        .await?;
    Ok(())
}

/// Fakes every skyportd daemon: requests that no `.with(..)` pattern matches fail, so a test
/// names each daemon call it expects, for example
/// `fake_daemon().with(&daemon_url(&node, "/api/servers/*"), json!({}))`. Keep the handle alive
/// for the test, and assert on it with `assert_sent`.
pub fn fake_daemon() -> laravel::http::client::HttpFake {
    laravel::http::client::fake().prevent_stray_requests()
}

/// The URL pattern of a node's daemon API, as `Node` builds its URLs (`scheme://fqdn:port/path`),
/// without the scheme so either matches.
pub fn daemon_url(node: &crate::models::Node, path: &str) -> String {
    format!("{}:{}{path}", node.fqdn, node.daemon_port)
}
