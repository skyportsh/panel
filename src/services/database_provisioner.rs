//! Creates, re-passwords and drops server databases on a MySQL/MariaDB database host (PHP's
//! `DatabaseProvisioner` contract and `PdoDatabaseProvisioner`).
//!
//! The container holds the provisioner as `dyn DatabaseProvisioner`, so tests can swap in
//! [`FakeDatabaseProvisioner`]. Every identifier is checked against a strict pattern before it
//! reaches SQL, and error messages never carry the host's or the database's password.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use regex::Regex;

use crate::models::{DatabaseHost, ServerDatabase};

mod mysql;

pub use mysql::MysqlProvisioner;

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

/// The names of a server database on its host: the database, its account's user and the host
/// the account may connect from.
#[derive(Debug, Clone, Copy)]
pub struct DatabaseNames<'a> {
    pub database: &'a str,
    pub username: &'a str,
    pub remote: &'a str,
}

impl<'a> From<&'a ServerDatabase> for DatabaseNames<'a> {
    fn from(database: &'a ServerDatabase) -> Self {
        Self {
            database: &database.database,
            username: &database.username,
            remote: &database.remote,
        }
    }
}

/// The statements that make a server database and its account, or why the names can't be used.
pub fn create_statements(database: DatabaseNames<'_>, password: &str) -> Result<Vec<String>, String> {
    check(
        valid_database_name(database.database),
        "The database name contains invalid characters.",
    )?;
    check(
        valid_username(database.username),
        "The database username contains invalid characters.",
    )?;
    check(valid_remote(database.remote), "The allowed connection host is invalid.")?;
    check(valid_password(password), "The database password format is invalid.")?;

    let (db, account) = (quote_identifier(database.database), account(database));
    Ok(vec![
        format!("CREATE DATABASE {db}"),
        format!("CREATE USER {account} IDENTIFIED BY {}", quote(password)),
        format!("GRANT ALL PRIVILEGES ON {db}.* TO {account}"),
        "FLUSH PRIVILEGES".to_owned(),
    ])
}

/// What undoes a create that failed at statement `failed_at` of [`create_statements`]: the
/// account exists once statement 1 ran, the database once statement 0 ran.
pub fn create_cleanup_statements(database: DatabaseNames<'_>, failed_at: usize) -> Vec<String> {
    let mut cleanup = Vec::new();
    if failed_at > 1 {
        cleanup.push(format!("DROP USER IF EXISTS {}", account(database)));
    }
    if failed_at > 0 {
        cleanup.push(format!(
            "DROP DATABASE IF EXISTS {}",
            quote_identifier(database.database)
        ));
    }
    cleanup
}

/// The statements that give a database's account a new password.
pub fn rotate_statements(database: DatabaseNames<'_>, password: &str) -> Result<Vec<String>, String> {
    check(
        valid_username(database.username),
        "The database username contains invalid characters.",
    )?;
    check(valid_remote(database.remote), "The allowed connection host is invalid.")?;
    check(valid_password(password), "The database password format is invalid.")?;

    Ok(vec![
        format!("ALTER USER {} IDENTIFIED BY {}", account(database), quote(password)),
        "FLUSH PRIVILEGES".to_owned(),
    ])
}

/// The statements that drop a database and its account.
pub fn drop_statements(database: DatabaseNames<'_>) -> Result<Vec<String>, String> {
    check(
        valid_database_name(database.database),
        "The database name contains invalid characters.",
    )?;
    check(
        valid_username(database.username),
        "The database username contains invalid characters.",
    )?;
    check(valid_remote(database.remote), "The allowed connection host is invalid.")?;

    Ok(vec![
        format!("DROP USER IF EXISTS {}", account(database)),
        format!("DROP DATABASE IF EXISTS {}", quote_identifier(database.database)),
        "FLUSH PRIVILEGES".to_owned(),
    ])
}

/// The database's account, `'user'@'remote'`.
fn account(database: DatabaseNames<'_>) -> String {
    format!("{}@{}", quote(database.username), quote(database.remote))
}

/// A database name the validators above already restricted, as a MySQL identifier.
fn quote_identifier(name: &str) -> String {
    format!("`{name}`")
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

    const NAMES: DatabaseNames<'static> = DatabaseNames {
        database: "s1_players",
        username: "u1_abcdefghij",
        remote: "10.0.0.%",
    };
    const PASSWORD: &str = "abcdefghijkl1";

    #[test]
    fn databases_are_created_with_a_scoped_account() {
        assert_eq!(
            create_statements(NAMES, PASSWORD).unwrap(),
            [
                "CREATE DATABASE `s1_players`",
                "CREATE USER 'u1_abcdefghij'@'10.0.0.%' IDENTIFIED BY 'abcdefghijkl1'",
                "GRANT ALL PRIVILEGES ON `s1_players`.* TO 'u1_abcdefghij'@'10.0.0.%'",
                "FLUSH PRIVILEGES",
            ]
        );
    }

    #[test]
    fn a_failed_create_undoes_only_what_it_made() {
        assert!(create_cleanup_statements(NAMES, 0).is_empty());
        assert_eq!(
            create_cleanup_statements(NAMES, 1),
            ["DROP DATABASE IF EXISTS `s1_players`"]
        );
        let all = [
            "DROP USER IF EXISTS 'u1_abcdefghij'@'10.0.0.%'",
            "DROP DATABASE IF EXISTS `s1_players`",
        ];
        assert_eq!(create_cleanup_statements(NAMES, 2), all);
        assert_eq!(create_cleanup_statements(NAMES, 3), all);
    }

    #[test]
    fn passwords_are_rotated_and_databases_dropped() {
        assert_eq!(
            rotate_statements(NAMES, PASSWORD).unwrap(),
            [
                "ALTER USER 'u1_abcdefghij'@'10.0.0.%' IDENTIFIED BY 'abcdefghijkl1'",
                "FLUSH PRIVILEGES",
            ]
        );
        assert_eq!(
            drop_statements(NAMES).unwrap(),
            [
                "DROP USER IF EXISTS 'u1_abcdefghij'@'10.0.0.%'",
                "DROP DATABASE IF EXISTS `s1_players`",
                "FLUSH PRIVILEGES",
            ]
        );
    }

    #[test]
    fn unsafe_names_never_reach_sql() {
        let injected = |database: &'static str, username: &'static str, remote: &'static str| DatabaseNames {
            database,
            username,
            remote,
        };
        let bad_database = injected("x`; DROP DATABASE panel; --", "u1", "%");
        let bad_user = injected("s1", "u1' OR '1", "%");
        let bad_remote = injected("s1", "u1", "%' IDENTIFIED BY 'x");

        assert_eq!(
            create_statements(bad_database, PASSWORD).unwrap_err(),
            "The database name contains invalid characters."
        );
        assert_eq!(
            drop_statements(bad_database).unwrap_err(),
            "The database name contains invalid characters."
        );
        for result in [
            create_statements(bad_user, PASSWORD),
            rotate_statements(bad_user, PASSWORD),
            drop_statements(bad_user),
        ] {
            assert_eq!(
                result.unwrap_err(),
                "The database username contains invalid characters."
            );
        }
        for result in [
            create_statements(bad_remote, PASSWORD),
            rotate_statements(bad_remote, PASSWORD),
            drop_statements(bad_remote),
        ] {
            assert_eq!(result.unwrap_err(), "The allowed connection host is invalid.");
        }
        for result in [
            create_statements(NAMES, "short1"),
            rotate_statements(NAMES, "x' OR '1'='1aaaa"),
        ] {
            assert_eq!(result.unwrap_err(), "The database password format is invalid.");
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
