//! Database connections, read from the same `DB_*` variables as the PHP panel's
//! `config/database.php`, so an existing `.env` works unchanged.
//!
//! `DATABASE_URL` (the framework's variable) or `DB_URL` (Laravel PHP's) wins when set.
//! Otherwise the URL is built from `DB_CONNECTION` (`sqlite`, `mysql`, `mariadb`, `pgsql`),
//! `DB_HOST`, `DB_PORT`, `DB_DATABASE`, `DB_USERNAME` and `DB_PASSWORD`, with the PHP defaults.
//! `sqlsrv` is not supported by the framework.

use laravel::config::database::{ConnectionConfig, Database};
use laravel::config::{self, Env};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

#[config::section]
fn database(env: &Env) -> Database {
    let settings = DatabaseEnv::read(env);
    let mut database = Database {
        default: settings.connection.clone(),
        ..Database::default()
    };

    let mut connection = ConnectionConfig::new(settings.url());
    // The PHP schema stores whole seconds, so keep timestamps at second precision.
    connection.time_precision = 0;
    if settings.is_sqlite() {
        for pragma in SQLITE_PRAGMAS {
            connection = connection.initialize(*pragma);
        }
    }
    database.add_connection(settings.connection.clone(), connection);

    // DATABASE_URL, DB_MAX_CONNECTIONS, DB_TIME_PRECISION, DB_READ_HOSTS, ... still apply.
    database.apply_env(env);

    database
}

/// Run on every new SQLite connection. WAL lets readers work while a write is in progress, and
/// the busy timeout makes a writer wait for the lock instead of failing at once with
/// "database is locked". `synchronous = NORMAL` is the durable setting for WAL.
pub const SQLITE_PRAGMAS: &[&str] = &[
    "PRAGMA foreign_keys = ON",
    "PRAGMA journal_mode = WAL",
    "PRAGMA synchronous = NORMAL",
    "PRAGMA busy_timeout = 5000",
];

/// The PHP-style database variables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DatabaseEnv {
    pub connection: String,
    pub url: Option<String>,
    pub host: Option<String>,
    pub port: Option<String>,
    pub database: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl DatabaseEnv {
    pub fn read(env: &Env) -> Self {
        let get = |key: &str| {
            env.get::<String>(key)
                .filter(|value| !value.is_empty() && value != "null")
        };

        Self {
            connection: get("DB_CONNECTION").unwrap_or_else(|| "sqlite".into()),
            url: get("DB_URL"),
            host: get("DB_HOST"),
            port: get("DB_PORT"),
            database: get("DB_DATABASE"),
            username: get("DB_USERNAME"),
            password: get("DB_PASSWORD"),
        }
    }

    pub fn is_sqlite(&self) -> bool {
        self.connection == "sqlite" || self.url.as_deref().is_some_and(|url| url.starts_with("sqlite"))
    }

    /// The connection URL these variables describe.
    pub fn url(&self) -> String {
        if let Some(url) = &self.url {
            return url.clone();
        }

        let (scheme, default_port, default_user) = match self.connection.as_str() {
            "sqlite" => {
                let path = self
                    .database
                    .clone()
                    .unwrap_or_else(|| "database/database.sqlite".into());
                if path == ":memory:" {
                    return "sqlite::memory:".into();
                }
                return format!("sqlite://{path}?mode=rwc");
            }
            "mysql" => ("mysql", "3306", "root"),
            "mariadb" => ("mariadb", "3306", "root"),
            "pgsql" | "postgres" | "postgresql" => ("postgres", "5432", "root"),
            other => panic!("unsupported DB_CONNECTION `{other}`: use sqlite, mysql, mariadb or pgsql"),
        };

        let encode = |value: &str| utf8_percent_encode(value, NON_ALPHANUMERIC).to_string();
        let user = encode(self.username.as_deref().unwrap_or(default_user));
        let credentials = match self.password.as_deref() {
            Some(password) => format!("{user}:{}", encode(password)),
            None => user,
        };
        let host = self.host.as_deref().unwrap_or("127.0.0.1");
        let port = self.port.as_deref().unwrap_or(default_port);
        let database = encode(self.database.as_deref().unwrap_or("laravel"));

        format!("{scheme}://{credentials}@{host}:{port}/{database}")
    }
}

#[cfg(test)]
mod tests {
    use super::{DatabaseEnv, SQLITE_PRAGMAS};

    #[test]
    fn sqlite_connections_use_wal_with_a_busy_timeout() {
        assert_eq!(
            SQLITE_PRAGMAS,
            [
                "PRAGMA foreign_keys = ON",
                "PRAGMA journal_mode = WAL",
                "PRAGMA synchronous = NORMAL",
                "PRAGMA busy_timeout = 5000",
            ]
        );
    }

    fn env(connection: &str) -> DatabaseEnv {
        DatabaseEnv {
            connection: connection.into(),
            ..Default::default()
        }
    }

    #[test]
    fn sqlite_defaults_to_the_php_database_file() {
        assert_eq!(env("sqlite").url(), "sqlite://database/database.sqlite?mode=rwc");
        assert!(env("sqlite").is_sqlite());
        assert!(!env("pgsql").is_sqlite());
    }

    #[test]
    fn sqlite_memory() {
        let settings = DatabaseEnv {
            database: Some(":memory:".into()),
            ..env("sqlite")
        };
        assert_eq!(settings.url(), "sqlite::memory:");
    }

    #[test]
    fn server_connections_use_php_defaults() {
        assert_eq!(env("mysql").url(), "mysql://root@127.0.0.1:3306/laravel");
        assert_eq!(env("mariadb").url(), "mariadb://root@127.0.0.1:3306/laravel");
        assert_eq!(env("pgsql").url(), "postgres://root@127.0.0.1:5432/laravel");
    }

    #[test]
    fn credentials_are_percent_encoded() {
        let settings = DatabaseEnv {
            host: Some("db".into()),
            port: Some("6432".into()),
            database: Some("sky port".into()),
            username: Some("panel".into()),
            password: Some("p@ss/word".into()),
            ..env("pgsql")
        };
        assert_eq!(settings.url(), "postgres://panel:p%40ss%2Fword@db:6432/sky%20port");
    }

    #[test]
    fn db_url_wins() {
        let settings = DatabaseEnv {
            url: Some("mysql://a@b/c".into()),
            ..env("pgsql")
        };
        assert_eq!(settings.url(), "mysql://a@b/c");
    }

    #[test]
    #[should_panic(expected = "unsupported DB_CONNECTION")]
    fn sqlsrv_is_rejected() {
        let _ = env("sqlsrv").url();
    }
}
