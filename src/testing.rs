use laravel::Application;
use laravel::foundation::ApplicationBuilder;

/// The `APP_KEY` every test runs with (32 bytes of `0x01`..`0x20`).
pub const TEST_APP_KEY: &str = "base64:AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA=";

/// Create a fresh application for tests, reading `.env.testing` or `.env` with the overrides below.
pub fn create() -> Application {
    configure().create()
}

/// The test application: on a pinned test database by default (`refresh_database`), or on an
/// unpinned database of its own when `SKYPORT_TEST_DATABASE=unpinned` (see [`configure_unpinned`]).
pub fn configure() -> ApplicationBuilder {
    let unpinned = std::env::var("SKYPORT_TEST_DATABASE").is_ok_and(|value| value == "unpinned");
    if unpinned {
        configure_unpinned()
    } else {
        configure_pinned()
    }
}

/// A test application on the framework's test database (`refresh_database`), whatever
/// `SKYPORT_TEST_DATABASE` says, for a test that needs it to build the database.
pub fn configure_pinned() -> ApplicationBuilder {
    base()
        .with_config(|config, _| unpinned::initialize(config, &["PRAGMA busy_timeout = 30000"]))
        .refresh_database()
}

/// A test application whose database connects the way production does (see [`configure_unpinned`]).
pub fn unpinned() -> Application {
    configure_unpinned().create()
}

/// A test application on a SQLite file of its own, connected the way production connects: a pool
/// of several connections with no test transaction pinning them together, and a short busy
/// timeout.
///
/// `refresh_database` runs each test on one physical connection inside a transaction that never
/// commits, so a query beside a transaction opened with `db::begin` fails there only as "couldn't
/// acquire a connection", and anything that depends on several connections or on commits (another
/// connection's view of the rows, `outside_transaction()`, SQLite's locks) differs from production.
/// Here a query beside an open transaction takes another connection, as in production: on SQLite
/// it waits for the transaction's write lock and fails after the busy timeout. The database is a
/// copy of one migrated once per test process, deleted when the application is dropped. Rows the
/// test writes commit, but no other test sees them.
pub fn configure_unpinned() -> ApplicationBuilder {
    let database = unpinned::fresh_database();
    let path = database.path().to_string_lossy().into_owned();
    base()
        .with_env("DB_DATABASE", path)
        .with_env("DB_MAX_CONNECTIONS", "8")
        .with_config(|config, _| unpinned::initialize(config, &[unpinned::BUSY_TIMEOUT_PRAGMA]))
        .with_services(move |app| {
            app.instance(database);
        })
}

fn base() -> ApplicationBuilder {
    crate::configure().for_testing(env!("CARGO_MANIFEST_DIR")).with_envs([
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
}

/// The unpinned test databases: a template migrated once per process, copied for each test.
mod unpinned {
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering};

    use laravel::testing::MakesConsoleRequests as _;

    /// How long a write waits for another connection's write lock before SQLite fails it.
    /// Fail fast instead of after SQLx's 5 seconds, so a write waiting for its own task's
    /// transaction fails the test quickly.
    pub const BUSY_TIMEOUT_PRAGMA: &str = "PRAGMA busy_timeout = 2000";

    /// Run `statements` on every new connection, after skipping fsync: test databases are thrown
    /// away, and syncing each commit makes migrating one take minutes on a slow disk. Locking is
    /// unchanged.
    pub fn initialize(config: &mut laravel::config::Config, statements: &[&'static str]) {
        for connection in config.database.connections.values_mut() {
            let mut configured = connection.clone().initialize("PRAGMA synchronous = OFF");
            for statement in statements {
                configured = configured.initialize(*statement);
            }
            *connection = configured;
        }
    }

    /// A test's database file, deleted (with its WAL and shared-memory files) on drop.
    #[derive(Debug)]
    pub struct DatabaseFile(PathBuf);

    impl DatabaseFile {
        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for DatabaseFile {
        fn drop(&mut self) {
            remove_database(&self.0);
        }
    }

    fn remove_database(path: &Path) {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut file = path.as_os_str().to_owned();
            file.push(suffix);
            let _ = std::fs::remove_file(file);
        }
    }

    fn directory() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("storage/app/unpinned")
    }

    /// A copy of the migrated template for one test.
    pub fn fresh_database() -> DatabaseFile {
        static TEMPLATE: OnceLock<PathBuf> = OnceLock::new();
        static NEXT: AtomicU64 = AtomicU64::new(1);

        let template = TEMPLATE.get_or_init(migrate_template);
        let path = directory().join(format!(
            "{}-{}.sqlite",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        // The template's write-ahead log, if its pool didn't fold it in when it closed, holds part
        // of the schema, so it's copied too.
        for suffix in ["", "-wal"] {
            let (mut from, mut to) = (template.as_os_str().to_owned(), path.as_os_str().to_owned());
            from.push(suffix);
            to.push(suffix);
            if suffix.is_empty() || Path::new(&from).exists() {
                std::fs::copy(&from, &to).expect("the unpinned test database couldn't be copied");
            }
        }

        DatabaseFile(path)
    }

    /// Migrate this process's template database with the `migrate` command, on a thread of its
    /// own because the caller may already be running a test's runtime.
    fn migrate_template() -> PathBuf {
        let directory = directory();
        std::fs::create_dir_all(&directory).expect("the unpinned test database directory couldn't be created");
        let process = std::process::id();
        remove_stale(&directory, process);
        let template = directory.join(format!("{process}-template.sqlite"));
        remove_database(&template);

        // The schema dump in one transaction without syncing: `sqlite3` loads a dump statement by
        // statement, and syncing each one takes minutes on a busy disk.
        let schema = directory.join(format!("{process}-schema.sql"));
        let dump =
            std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("database/schema/sqlite-schema.sql"))
                .expect("the SQLite schema dump couldn't be read");
        std::fs::write(
            &schema,
            format!("PRAGMA journal_mode = MEMORY;\nPRAGMA synchronous = OFF;\nBEGIN;\n{dump}\nCOMMIT;\n"),
        )
        .expect("the unpinned schema dump couldn't be written");

        let path = template.to_string_lossy().into_owned();
        let schema_path = schema.clone().into_os_string();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("the migration runtime couldn't be created");
            runtime.block_on(async move {
                let app = super::base()
                    .with_env("DB_DATABASE", path)
                    // The template is copied, never shared, so it needn't survive a crash.
                    .with_config(|config, _| initialize(config, &["PRAGMA journal_mode = MEMORY"]))
                    .create();
                app.command_args(["migrate".into(), "--schema-path".into(), schema_path])
                    .await
                    .assert_successful();
            });
        })
        .join()
        .expect("migrating the unpinned test database failed");
        let _ = std::fs::remove_file(schema);
        template
    }

    /// Delete databases that earlier test processes left behind.
    fn remove_stale(directory: &Path, process: u32) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        let own = format!("{process}-");
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        for entry in entries.flatten() {
            let stale = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| modified < hour_ago);
            if stale && !entry.file_name().to_string_lossy().starts_with(&own) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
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

/// The bearer token [`enrolled_node`] gives its daemon.
pub const DAEMON_TOKEN: &str = "daemon-callback-token";

/// A node that has enrolled with skyportd: it has a daemon UUID and a credential whose callback
/// token is [`DAEMON_TOKEN`], so `daemon::DaemonClient::for_node` can call it.
pub async fn enrolled_node() -> laravel::Result<crate::models::Node> {
    use crate::models::{Node, NodeCredential};

    let node = Node::factory()
        .state(|node, _| node.daemon_uuid(Some("11111111-2222-3333-4444-555555555555".to_owned())))
        .create()
        .await?;
    let node_id = node.id;
    NodeCredential::factory()
        .state(move |credential, _| credential.node_id(node_id).daemon_callback_token(Some(DAEMON_TOKEN)))
        .create()
        .await?;

    Ok(node)
}
