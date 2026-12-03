//! `user:create`, `environment:setup`, `.env.example` and the schedule.

use std::path::{Path, PathBuf};

use app::console::environment::format_env_value;
use app::models::{Server, ServerUser, User};
use laravel::config::database::Source;
use laravel::testing::prelude::*;
use serde_json::json;

async fn user_by_email(email: &str) -> laravel::Result<Option<User>> {
    User::query().filter(User::email.eq(email)).first().await
}

// --- user:create -------------------------------------------------------------------------------

#[laravel::test]
async fn user_create_prompts_for_the_password_with_hidden_input_by_default(app: Application) -> laravel::Result<()> {
    app.command_args(["user:create", "--name", "Ops", "--email", "ops@example.com", "--admin"])
        .expects_password("Password (input hidden)", "StrongPass123!")
        .await
        .assert_successful()
        .assert_error_output_missing("shell history")
        .assert_error_output_contains("User Ops <ops@example.com> created successfully.")
        .assert_error_output_contains("Administrator privileges granted.");

    let user = user_by_email("ops@example.com").await?.expect("the user exists");
    assert!(app::support::hashing::verify_password("StrongPass123!", user.password.as_str()).await);
    assert!(user.is_admin);
    assert!(user.email_verified_at.is_some());

    Ok(())
}

#[laravel::test]
async fn user_create_reads_the_password_from_a_file(app: Application) -> laravel::Result<()> {
    let dir = std::env::temp_dir().join(format!("skyport-password-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("password");
    std::fs::write(&file, "FilePass123!\nignored second line\n")?;

    app.command_args([
        "user:create",
        "--name",
        "Installer",
        "--email",
        "installer@example.com",
        "--password-file",
        file.to_str().expect("utf-8 path"),
        "--admin",
        "--no-interaction",
    ])
    .await
    .assert_successful()
    .assert_error_output_missing("shell history");
    std::fs::remove_dir_all(&dir)?;

    let user = user_by_email("installer@example.com").await?.expect("the user exists");
    assert!(app::support::hashing::verify_password("FilePass123!", user.password.as_str()).await);
    assert!(user.is_admin);

    Ok(())
}

#[laravel::test]
async fn user_create_fails_when_the_password_file_is_missing(app: Application) -> laravel::Result<()> {
    app.command_args([
        "user:create",
        "--name",
        "Missing",
        "--email",
        "missing@example.com",
        "--password-file",
        "/nonexistent/skyport-password",
        "--no-interaction",
    ])
    .await
    .assert_exit_code(1)
    .assert_error_output_contains("Couldn't read the password file");

    assert!(user_by_email("missing@example.com").await?.is_none());

    Ok(())
}

#[laravel::test]
async fn user_create_warns_when_the_password_is_passed_on_the_command_line(app: Application) -> laravel::Result<()> {
    app.command_args([
        "user:create",
        "--name",
        "Automation",
        "--email",
        "automation@example.com",
        "--password",
        "StrongPass123!",
        "--no-interaction",
    ])
    .await
    .assert_successful()
    .assert_error_output_contains("shell history");

    let user = user_by_email("automation@example.com").await?.expect("the user exists");
    assert!(
        !user.is_admin,
        "without interaction the admin question takes its default"
    );

    Ok(())
}

#[laravel::test]
async fn user_create_asks_for_everything_it_was_not_given(app: Application) -> laravel::Result<()> {
    app.command("user:create")
        .expects_question("Name", "Asked")
        .expects_question("Email address", "asked@example.com")
        .expects_password("Password (input hidden)", "StrongPass123!")
        .expects_confirmation("Should this user be an administrator?", true)
        .await
        .assert_successful()
        .assert_error_output_contains("Administrator privileges granted.");

    let user = user_by_email("asked@example.com").await?.expect("the user exists");
    assert_eq!(user.name, "Asked");
    assert!(user.is_admin);

    Ok(())
}

#[laravel::test]
async fn user_create_refuses_invalid_input_without_creating_anyone(app: Application) -> laravel::Result<()> {
    User::factory()
        .state(|user, _| user.email("taken@example.com"))
        .create()
        .await?;

    app.command_args(["user:create", "--name", "Taken", "--email", "taken@example.com"])
        .expects_password("Password (input hidden)", "short")
        .expects_confirmation("Should this user be an administrator?", false)
        .await
        .assert_failed()
        .assert_error_output_contains("email has already been taken")
        .assert_error_output_contains("at least 8 characters");
    app.command_args([
        "user:create",
        "--email",
        "not-an-email",
        "--password",
        "StrongPass123!",
        "-n",
    ])
    .await
    .assert_failed()
    .assert_error_output_contains("name field is required")
    .assert_error_output_contains("valid email address");

    assert_eq!(User::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn user_create_links_invitations_waiting_for_the_email(app: Application) -> laravel::Result<()> {
    let server = Server::factory().create().await?;
    let server_id = server.id;
    let invitation = ServerUser::factory()
        .state(move |subuser, _| {
            subuser
                .server_id(server_id)
                .user_id(None::<i64>)
                .email("invitee@example.com")
                .permissions(json!(["control.console"]))
        })
        .create()
        .await?;

    app.command_args(["user:create", "--name", "Invitee", "--email", "invitee@example.com"])
        .expects_password("Password (input hidden)", "StrongPass123!")
        .expects_confirmation("Should this user be an administrator?", false)
        .await
        .assert_successful();

    let user = user_by_email("invitee@example.com").await?.expect("the user exists");
    assert_eq!(ServerUser::find_or_fail(invitation.id).await?.user_id, Some(user.id));

    Ok(())
}

// --- environment:setup --------------------------------------------------------------------------

/// A scratch base path holding a copy of `.env.example`, like PHP's `withIsolatedEnvDir`.
fn scratch_dir(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("skyport-env-test-{}-{name}", std::process::id()))
}

fn app_in(name: &str) -> Application {
    let dir = scratch_dir(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("storage/app")).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(".env.example"),
        dir.join(".env.example"),
    )
    .unwrap();

    app::testing::configure()
        .with_env("APP_BASE_PATH", dir.to_string_lossy().as_ref())
        .create()
}

fn env_escaping() -> Application {
    app_in("escaping")
}

fn env_appending() -> Application {
    app_in("appending")
}

fn env_injection() -> Application {
    app_in("injection")
}

fn env_untouched() -> Application {
    app_in("untouched")
}

/// What the Rust panel reads from the `.env` the command wrote: an application booted from the
/// directory, as `cargo run` in it would be. `.env.example`'s `LOG_CHANNEL=stack` and
/// `MAIL_MAILER=smtp` are PHP's and the framework refuses them, so they're replaced here.
fn loaded_from(dir: &Path) -> Application {
    app::configure()
        .for_testing(dir)
        .with_envs([("LOG_CHANNEL", "stderr"), ("MAIL_MAILER", "log")])
        .create()
}

/// How the panel's database config puts a value into the connection URL.
fn encoded(value: &str) -> String {
    percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC).to_string()
}

fn assignment<'a>(contents: &'a str, key: &str) -> Option<&'a str> {
    contents
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
}

#[laravel::test(app = env_escaping)]
async fn environment_setup_safely_escapes_special_characters_and_sets_0600_permissions(
    app: Application,
) -> laravel::Result<()> {
    let dir = scratch_dir("escaping");
    let password = r#"p$0s$1\0\1# "quoted" 'single'\end"#;
    let database = "sky port #1";

    app.command_args([
        "environment:setup",
        "--url",
        "https://panel.example.com",
        "--db-connection",
        "mysql",
        "--db-host",
        "10.0.0.5",
        "--db-port",
        "3307",
        "--db-database",
        database,
        "--db-username",
        "sky$user",
        "--db-password",
        password,
    ])
    .await
    .assert_successful()
    .assert_error_output_contains("Created .env from .env.example.")
    .assert_error_output_contains("Environment configured for production.");

    let contents = std::fs::read_to_string(dir.join(".env"))?;
    assert_eq!(assignment(&contents, "APP_ENV"), Some("production"));
    assert_eq!(assignment(&contents, "APP_DEBUG"), Some("false"));
    assert_eq!(
        assignment(&contents, "DB_PASSWORD"),
        Some(format_env_value("DB_PASSWORD", password).unwrap().as_str())
    );

    let loaded = loaded_from(&dir);
    let config = loaded.config();
    assert_eq!(config.app.url, "https://panel.example.com");
    assert!(!config.app.debug);
    assert_eq!(config.database.default, "mysql");
    let expected = format!(
        "mysql://{}:{}@10.0.0.5:3307/{}",
        encoded("sky$user"),
        encoded(password),
        encoded(database)
    );
    match &config.database.connections["mysql"].source {
        Source::Url(url) => assert_eq!(url, &expected),
        _ => panic!("the connection is configured by URL"),
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.join(".env"))?.permissions().mode() & 0o777, 0o600);
    }
    std::fs::remove_dir_all(&dir)?;

    Ok(())
}

#[laravel::test(app = env_appending)]
async fn environment_setup_safely_quotes_appended_keys_missing_from_an_existing_env(
    app: Application,
) -> laravel::Result<()> {
    let dir = scratch_dir("appending");
    std::fs::write(dir.join(".env"), "APP_ENV=local\nAPP_KEY=base64:existingkey\n")?;
    let password = r#"append$0\1 # "val""#;

    app.command_args([
        "environment:setup",
        "--url",
        "https://panel.example.com",
        "--db-connection",
        "mysql",
        "--db-password",
        password,
    ])
    .await
    .assert_successful()
    .assert_error_output_missing("Created .env");

    let contents = std::fs::read_to_string(dir.join(".env"))?;
    assert!(
        contents.starts_with("APP_ENV=production\nAPP_KEY=base64:existingkey\n"),
        "{contents}"
    );
    assert_eq!(assignment(&contents, "DB_DATABASE"), Some("skyport"));
    assert_eq!(assignment(&contents, "DB_USERNAME"), Some("skyport"));
    let loaded = loaded_from(&dir);
    match &loaded.config().database.connections["mysql"].source {
        Source::Url(url) => assert!(
            url.starts_with(&format!("mysql://skyport:{}@127.0.0.1:3306/skyport", encoded(password))),
            "{url}"
        ),
        _ => panic!("the connection is configured by URL"),
    }
    std::fs::remove_dir_all(&dir)?;

    Ok(())
}

#[laravel::test(app = env_injection)]
async fn environment_setup_rejects_newline_carriage_return_and_null_byte_injection(
    app: Application,
) -> laravel::Result<()> {
    let dir = scratch_dir("injection");
    let original = "APP_ENV=local\nAPP_KEY=base64:originalkey\n";
    std::fs::write(dir.join(".env"), original)?;

    for (option, value) in [
        ("--url", "https://example.com\nAPP_KEY=base64:injected"),
        ("--url", "https://example.com\rAPP_KEY=base64:injected"),
        ("--url", "https://example.com\0APP_KEY=base64:injected"),
        ("--db-password", "secret\nAPP_KEY=base64:injected"),
        ("--db-password", "secret\rAPP_KEY=base64:injected"),
        ("--db-password", "secret\0APP_KEY=base64:injected"),
    ] {
        app.command_args(["environment:setup", "--db-connection", "mysql", option, value])
            .await
            .assert_failed()
            .assert_error_output_contains(&format!("Invalid control character in environment value for {option}."));

        assert_eq!(
            std::fs::read_to_string(dir.join(".env"))?,
            original,
            "{option} {value:?}"
        );
    }
    std::fs::remove_dir_all(&dir)?;

    Ok(())
}

#[laravel::test(app = env_untouched)]
async fn environment_setup_fails_without_creating_env_when_an_option_contains_control_characters(
    app: Application,
) -> laravel::Result<()> {
    let dir = scratch_dir("untouched");

    app.command_args([
        "environment:setup",
        "--url",
        "https://example.com\nAPP_KEY=base64:injected",
    ])
    .await
    .assert_failed();

    assert!(!dir.join(".env").exists());
    std::fs::remove_dir_all(&dir)?;

    Ok(())
}

// --- .env.example ----------------------------------------------------------------------------

fn env_example() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(".env.example")).unwrap()
}

#[test]
fn env_example_ships_production_safe_defaults() {
    let contents = env_example();
    let value = |key: &str| {
        contents.lines().find_map(|line| {
            let (name, value) = line.trim().split_once('=')?;
            (name == key).then(|| value.trim_matches('"').to_owned())
        })
    };

    assert_eq!(value("APP_ENV").as_deref(), Some("production"));
    assert_eq!(value("APP_DEBUG").as_deref(), Some("false"));
    assert_eq!(value("SESSION_SECURE_COOKIE").as_deref(), Some("true"));
}

#[test]
fn env_example_documents_trusted_proxies_and_the_proxy_rate_limit_pitfall() {
    let contents = env_example();

    assert!(contents.contains("TRUSTED_PROXIES="));
    assert!(contents.contains("passkeys.login"));
}

// --- schedule ----------------------------------------------------------------------------------

#[laravel::test]
async fn the_telemetry_heartbeat_is_scheduled_daily(app: Application) {
    let result = app.command("schedule:list --json").await;
    result.assert_successful();
    let tasks: serde_json::Value = serde_json::from_str(result.output().trim()).expect("the listing is JSON");
    let listing = tasks.to_string();

    assert!(listing.contains("telemetry:report '--event=heartbeat'"), "{listing}");
    assert!(listing.contains("0 0 * * *"), "{listing}");
}
