//! Creates, re-passwords and drops server databases on a MySQL/MariaDB database host (PHP's
//! `DatabaseProvisioner` contract and `PdoDatabaseProvisioner`).
//!
//! The container holds the provisioner as `dyn DatabaseProvisioner`, so tests can swap in
//! [`FakeDatabaseProvisioner`]. Every identifier is checked against a strict pattern before it
//! reaches SQL, and error messages never carry the host's or the database's password.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use laravel::config::database::ConnectionConfig;
use laravel::db::sqlx::AssertSqlSafe;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;

use crate::daemon::is_valid_fqdn;
use crate::models::{DatabaseHost, ServerDatabase};

/// What a provisioner call returns: `Err` holds a message safe to log.
pub type Provisioned<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;

pub trait DatabaseProvisioner: Send + Sync {
    fn test_connection<'a>(&'a self, host: &'a DatabaseHost) -> Provisioned<'a>;
    fn create_database<'a>(
        &'a self,
        host: &'a DatabaseHost,
        database: &'a ServerDatabase,
        password: &'a str,
    ) -> Provisioned<'a>;
    fn rotate_password<'a>(
        &'a self,
        host: &'a DatabaseHost,
        database: &'a ServerDatabase,
        password: &'a str,
    ) -> Provisioned<'a>;
    fn drop_database<'a>(&'a self, host: &'a DatabaseHost, database: &'a ServerDatabase) -> Provisioned<'a>;
}

/// The application's provisioner.
pub async fn provisioner() -> laravel::Result<laravel::container::Inject<dyn DatabaseProvisioner>> {
    laravel::resolve::<dyn DatabaseProvisioner>().await
}

/// A random database password: 24 letters and digits, with at least one of each.
pub fn generate_password() -> String {
    loop {
        let password = laravel::str::random(24);
        if password.chars().any(|c| c.is_ascii_digit()) && password.chars().any(|c| c.is_ascii_alphabetic()) {
            return password;
        }
    }
}

fn matches(pattern: &str, value: &str) -> bool {
    Regex::new(pattern).is_ok_and(|regex| regex.is_match(value))
}

pub fn valid_database_name(name: &str) -> bool {
    matches(r"\A[A-Za-z0-9_]{1,64}\z", name)
}

pub fn valid_username(username: &str) -> bool {
    matches(r"\A[A-Za-z0-9_]{1,32}\z", username)
}

/// A MySQL account host: `%`, `localhost`, or letters, digits, `.`, `_`, `%` and `-`.
pub fn valid_remote(remote: &str) -> bool {
    !remote.is_empty()
        && remote.len() <= 255
        && !remote.contains("..")
        && matches(r"\A(?:%|localhost|[A-Za-z0-9._%-]+)\z", remote)
}

pub fn valid_password(password: &str) -> bool {
    matches(r"\A[A-Za-z0-9]{12,128}\z", password)
}

fn check(valid: bool, message: &str) -> Result<(), String> {
    if valid { Ok(()) } else { Err(message.to_owned()) }
}

/// Removes the given secrets from a driver message.
fn sanitize(message: &str, secrets: &[&str]) -> String {
    secrets
        .iter()
        .filter(|secret| !secret.is_empty())
        .fold(message.to_owned(), |message, secret| {
            message.replace(secret, "********")
        })
}

/// The SQL string literal of a value the validators above already restricted.
fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "''"))
}

/// The provisioner that talks to the database host over MySQL.
pub struct MysqlProvisioner;

const TIMEOUT: Duration = Duration::from_secs(5);

impl MysqlProvisioner {
    fn connect(host: &DatabaseHost) -> Result<laravel::db::AnyConnection, String> {
        check(is_valid_fqdn(&host.host), "The database host address is invalid.")?;
        check(
            (1..=65535).contains(&host.port),
            "The database host port must be between 1 and 65535.",
        )?;

        let password = host.password.clone().into_inner();
        let url = format!(
            "mysql://{}:{}@{}:{}",
            utf8_percent_encode(&host.username, NON_ALPHANUMERIC),
            utf8_percent_encode(&password, NON_ALPHANUMERIC),
            host.host,
            host.port
        );
        let mut config = ConnectionConfig::new(url);
        config.max_connections = 1;

        laravel::db::manager()
            .connect(config)
            .map_err(|error| sanitize(&error.to_string(), &[&password]))
    }

    /// Runs `statements` in order, stopping at the first failure.
    async fn run(host: &DatabaseHost, statements: &[String], secrets: &[&str]) -> Result<usize, (usize, String)> {
        let connection = Self::connect(host).map_err(|message| (0, message))?;
        let password = host.password.clone().into_inner();
        let mut secrets = secrets.to_vec();
        secrets.push(&password);

        for (index, statement) in statements.iter().enumerate() {
            let result =
                tokio::time::timeout(TIMEOUT, connection.query(AssertSqlSafe(statement.clone())).unprepared()).await;
            match result {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => return Err((index, sanitize(&error.to_string(), &secrets))),
                Err(_) => return Err((index, "The database host did not answer in time.".to_owned())),
            }
        }
        connection.close().await;

        Ok(statements.len())
    }
}

impl DatabaseProvisioner for MysqlProvisioner {
    fn test_connection<'a>(&'a self, host: &'a DatabaseHost) -> Provisioned<'a> {
        Box::pin(async move {
            Self::run(host, &["SELECT 1".to_owned()], &[])
                .await
                .map(drop)
                .map_err(|(_, message)| message)
        })
    }

    fn create_database<'a>(
        &'a self,
        host: &'a DatabaseHost,
        database: &'a ServerDatabase,
        password: &'a str,
    ) -> Provisioned<'a> {
        Box::pin(async move {
            check(
                valid_database_name(&database.database),
                "The database name contains invalid characters.",
            )?;
            check(
                valid_username(&database.username),
                "The database username contains invalid characters.",
            )?;
            check(
                valid_remote(&database.remote),
                "The allowed connection host is invalid.",
            )?;
            check(valid_password(password), "The database password format is invalid.")?;

            let (db, account) = (
                format!("`{}`", database.database),
                format!("{}@{}", quote(&database.username), quote(&database.remote)),
            );
            let statements = [
                format!("CREATE DATABASE {db}"),
                format!("CREATE USER {account} IDENTIFIED BY {}", quote(password)),
                format!("GRANT ALL PRIVILEGES ON {db}.* TO {account}"),
                "FLUSH PRIVILEGES".to_owned(),
            ];
            match Self::run(host, &statements, &[password]).await {
                Ok(_) => Ok(()),
                Err((failed_at, message)) => {
                    // Undo what was made: the user exists after statement 1, the database after 0.
                    let mut cleanup = Vec::new();
                    if failed_at > 1 {
                        cleanup.push(format!("DROP USER IF EXISTS {account}"));
                    }
                    if failed_at > 0 {
                        cleanup.push(format!("DROP DATABASE IF EXISTS {db}"));
                    }
                    if !cleanup.is_empty() {
                        let _ = Self::run(host, &cleanup, &[password]).await;
                    }
                    Err(message)
                }
            }
        })
    }

    fn rotate_password<'a>(
        &'a self,
        host: &'a DatabaseHost,
        database: &'a ServerDatabase,
        password: &'a str,
    ) -> Provisioned<'a> {
        Box::pin(async move {
            check(
                valid_username(&database.username),
                "The database username contains invalid characters.",
            )?;
            check(
                valid_remote(&database.remote),
                "The allowed connection host is invalid.",
            )?;
            check(valid_password(password), "The database password format is invalid.")?;

            let statements = [
                format!(
                    "ALTER USER {}@{} IDENTIFIED BY {}",
                    quote(&database.username),
                    quote(&database.remote),
                    quote(password)
                ),
                "FLUSH PRIVILEGES".to_owned(),
            ];
            Self::run(host, &statements, &[password])
                .await
                .map(drop)
                .map_err(|(_, message)| message)
        })
    }

    fn drop_database<'a>(&'a self, host: &'a DatabaseHost, database: &'a ServerDatabase) -> Provisioned<'a> {
        Box::pin(async move {
            check(
                valid_database_name(&database.database),
                "The database name contains invalid characters.",
            )?;
            check(
                valid_username(&database.username),
                "The database username contains invalid characters.",
            )?;
            check(
                valid_remote(&database.remote),
                "The allowed connection host is invalid.",
            )?;

            let statements = [
                format!(
                    "DROP USER IF EXISTS {}@{}",
                    quote(&database.username),
                    quote(&database.remote)
                ),
                format!("DROP DATABASE IF EXISTS `{}`", database.database),
                "FLUSH PRIVILEGES".to_owned(),
            ];
            Self::run(host, &statements, &[])
                .await
                .map(drop)
                .map_err(|(_, message)| message)
        })
    }
}

/// A call a [`FakeDatabaseProvisioner`] received: the operation, the database host's ID, the
/// server database's `database` name and the password it was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProvisionerCall {
    pub operation: &'static str,
    pub host_id: i64,
    pub database: Option<String>,
    pub username: Option<String>,
    pub remote: Option<String>,
    pub password: Option<String>,
}

/// A provisioner for tests that records its calls and fails the operations it's told to.
#[derive(Default)]
pub struct FakeDatabaseProvisioner {
    calls: Mutex<Vec<ProvisionerCall>>,
    failures: Mutex<Vec<(&'static str, String)>>,
}

impl FakeDatabaseProvisioner {
    /// Registers a new fake as the application's provisioner and returns it.
    pub fn register(app: &mut laravel::container::Registrar) -> Arc<Self> {
        let fake = Arc::new(Self::default());
        app.instance_as::<dyn DatabaseProvisioner>(fake.clone());
        app.instance_as::<Self>(fake.clone());
        fake
    }

    /// Makes every later `operation` (`create`, `rotate`, `drop`, `test`) fail with `message`.
    pub fn fail(&self, operation: &'static str, message: &str) {
        self.failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((operation, message.to_owned()));
    }

    pub fn calls(&self) -> Vec<ProvisionerCall> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn record(
        &self,
        operation: &'static str,
        host: &DatabaseHost,
        database: Option<&ServerDatabase>,
        password: Option<&str>,
    ) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ProvisionerCall {
                operation,
                host_id: host.id,
                database: database.map(|database| database.database.clone()),
                username: database.map(|database| database.username.clone()),
                remote: database.map(|database| database.remote.clone()),
                password: password.map(str::to_owned),
            });
        match self
            .failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(failing, _)| *failing == operation)
        {
            Some((_, message)) => Err(message.clone()),
            None => Ok(()),
        }
    }
}

impl DatabaseProvisioner for FakeDatabaseProvisioner {
    fn test_connection<'a>(&'a self, host: &'a DatabaseHost) -> Provisioned<'a> {
        Box::pin(async move { self.record("test", host, None, None) })
    }

    fn create_database<'a>(
        &'a self,
        host: &'a DatabaseHost,
        database: &'a ServerDatabase,
        password: &'a str,
    ) -> Provisioned<'a> {
        Box::pin(async move { self.record("create", host, Some(database), Some(password)) })
    }

    fn rotate_password<'a>(
        &'a self,
        host: &'a DatabaseHost,
        database: &'a ServerDatabase,
        password: &'a str,
    ) -> Provisioned<'a> {
        Box::pin(async move { self.record("rotate", host, Some(database), Some(password)) })
    }

    fn drop_database<'a>(&'a self, host: &'a DatabaseHost, database: &'a ServerDatabase) -> Provisioned<'a> {
        Box::pin(async move { self.record("drop", host, Some(database), None) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_checked_strictly() {
        assert!(valid_database_name("s1_players"));
        assert!(!valid_database_name("s1-players"));
        assert!(!valid_database_name(&"a".repeat(65)));
        assert!(valid_username("u1_abcdefghij"));
        assert!(!valid_username(&"u".repeat(33)));
        assert!(valid_remote("%"));
        assert!(valid_remote("10.0.0.%"));
        assert!(valid_remote("localhost"));
        assert!(!valid_remote(""));
        assert!(!valid_remote("a..b"));
        assert!(!valid_remote("bad'remote"));
        assert!(!valid_remote(&"a".repeat(256)));
        assert!(valid_password("abcdefghijkl1"));
        assert!(!valid_password("short1"));
        assert!(!valid_password("has symbols!!!!"));
    }

    #[test]
    fn passwords_have_letters_and_digits() {
        for _ in 0..20 {
            let password = generate_password();
            assert_eq!(password.len(), 24);
            assert!(valid_password(&password));
            assert!(password.chars().any(|c| c.is_ascii_digit()));
        }
    }

    #[test]
    fn secrets_are_removed_from_messages() {
        assert_eq!(
            sanitize("denied for root:hunter2", &["hunter2", ""]),
            "denied for root:********"
        );
        assert_eq!(quote("it's"), "'it''s'");
    }
}

/// `ServerDatabaseCleanupService::dropAllForServers`: drops every database of these servers on its
/// host through the application's provisioner, best effort, returning how many couldn't be dropped.
pub async fn drop_all_for_servers(server_ids: &[i64]) -> laravel::Result<usize> {
    if server_ids.is_empty() {
        return Ok(0);
    }

    let databases = ServerDatabase::query()
        .filter(ServerDatabase::server_id.is_in(server_ids))
        .order_by(ServerDatabase::id.asc())
        .get()
        .await?;
    let provisioner = provisioner().await?;
    let mut failures = 0;
    for database in databases {
        let Some(host) = DatabaseHost::find(database.database_host_id).await? else {
            continue;
        };
        if let Err(error) = provisioner.drop_database(&host, &database).await {
            failures += 1;
            tracing::warn!(
                server_id = database.server_id,
                server_database_id = database.id,
                database_host_id = database.database_host_id,
                error = %error,
                "Failed to drop remote server database during cleanup."
            );
        }
    }

    Ok(failures)
}
