//! Talking to the MySQL/MariaDB servers in `database_hosts`, as the PHP panel's
//! `PdoDatabaseProvisioner` (`testConnection`, `dropDatabase`) and `ServerDatabaseCleanupService`.
//!
//! Identifiers can't be bound as parameters in `DROP USER`/`DROP DATABASE`, so every name is
//! checked against PHP's strict patterns before it is quoted into SQL, and errors never carry the
//! host's password.

use laravel::db::sqlx::AssertSqlSafe;
use laravel::db::{self, AnyConnection};
use laravel::time::ToSpan;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

use crate::daemon::is_valid_fqdn;
use crate::models::{DatabaseHost, ServerDatabase};

const FALLBACK_MESSAGE: &str = "Unable to communicate with the database host.";

/// Why a database host call failed. The message is safe to show: secrets are redacted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ProvisionerError(pub String);

/// `assertValidHost`: a hostname or address a node could use, and a valid port.
pub fn assert_valid_host(host: &DatabaseHost) -> Result<(), ProvisionerError> {
    if !is_valid_fqdn(&host.host) {
        return Err(ProvisionerError("The database host address is invalid.".into()));
    }
    if !(1..=65535).contains(&host.port) {
        return Err(ProvisionerError(
            "The database host port must be between 1 and 65535.".into(),
        ));
    }
    Ok(())
}

fn word_characters(value: &str, max: usize) -> bool {
    (1..=max).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// `assertValidDatabaseName`: `[A-Za-z0-9_]{1,64}`.
pub fn assert_valid_database_name(name: &str) -> Result<(), ProvisionerError> {
    if word_characters(name, 64) {
        Ok(())
    } else {
        Err(ProvisionerError("The database name contains invalid characters.".into()))
    }
}

/// `assertValidUsername`: `[A-Za-z0-9_]{1,32}`.
pub fn assert_valid_username(username: &str) -> Result<(), ProvisionerError> {
    if word_characters(username, 32) {
        Ok(())
    } else {
        Err(ProvisionerError("The database username contains invalid characters.".into()))
    }
}

/// `assertValidRemote`: `%`, `localhost` or `[A-Za-z0-9._%-]+`, at most 255 bytes, without `..`.
pub fn assert_valid_remote(remote: &str) -> Result<(), ProvisionerError> {
    let valid = !remote.is_empty()
        && remote.len() <= 255
        && !remote.contains("..")
        && remote
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'%' | b'-'));
    if valid {
        Ok(())
    } else {
        Err(ProvisionerError("The allowed connection host is invalid.".into()))
    }
}

/// `$message` with each non-empty secret replaced by `[redacted]`, or a generic message when blank.
fn sanitize(message: &str, secrets: &[&str]) -> String {
    let mut sanitized = message.to_owned();
    for secret in secrets.iter().filter(|secret| !secret.is_empty()) {
        sanitized = sanitized.replace(secret, "[redacted]");
    }
    if sanitized.trim().is_empty() {
        FALLBACK_MESSAGE.to_owned()
    } else {
        sanitized
    }
}

/// A one-connection pool to `host` that gives up after 5 seconds, as PHP's `PDO::ATTR_TIMEOUT`.
fn connect(host: &DatabaseHost) -> Result<AnyConnection, ProvisionerError> {
    assert_valid_host(host)?;
    let password = host.password.as_str();
    let url = format!(
        "mysql://{}:{}@{}:{}/?charset=utf8mb4",
        utf8_percent_encode(&host.username, NON_ALPHANUMERIC),
        utf8_percent_encode(password, NON_ALPHANUMERIC),
        host.host,
        host.port,
    );
    let mut config = laravel::config::database::ConnectionConfig::new(url).acquire_timeout(5.seconds());
    config.max_connections = 1;

    db::manager()
        .connect(config)
        .map_err(|error| ProvisionerError(sanitize(&error.to_string(), &[password])))
}

/// `testConnection`: connects and runs `SELECT 1`.
pub async fn test_connection(host: &DatabaseHost) -> Result<(), ProvisionerError> {
    let connection = connect(host)?;
    connection
        .query("SELECT 1")
        .statement()
        .await
        .map_err(|error| ProvisionerError(sanitize(&error.to_string(), &[host.password.as_str()])))?;

    Ok(())
}

/// `dropDatabase`: drops the database's user and the database itself, if they exist.
pub async fn drop_database(host: &DatabaseHost, database: &ServerDatabase) -> Result<(), ProvisionerError> {
    assert_valid_database_name(&database.database)?;
    assert_valid_username(&database.username)?;
    assert_valid_remote(&database.remote)?;

    let connection = connect(host)?;
    let statements = [
        format!("DROP USER IF EXISTS '{}'@'{}'", database.username, database.remote),
        format!("DROP DATABASE IF EXISTS `{}`", database.database),
        "FLUSH PRIVILEGES".to_owned(),
    ];
    for statement in statements {
        connection
            .query(AssertSqlSafe(statement))
            .unprepared()
            .await
            .map_err(|error| ProvisionerError(sanitize(&error.to_string(), &[host.password.as_str()])))?;
    }

    Ok(())
}

/// `ServerDatabaseCleanupService::dropAllForServers`: drops every database of these servers on its
/// host, best effort, returning how many couldn't be dropped.
pub async fn drop_all_for_servers(server_ids: &[i64]) -> laravel::Result<usize> {
    if server_ids.is_empty() {
        return Ok(0);
    }

    let databases = ServerDatabase::query()
        .filter(ServerDatabase::server_id.is_in(server_ids))
        .order_by(ServerDatabase::id.asc())
        .get()
        .await?;
    let mut failures = 0;
    for database in databases {
        let Some(host) = DatabaseHost::find(database.database_host_id).await? else {
            continue;
        };
        if let Err(error) = drop_database(&host, &database).await {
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
    fn names_follow_the_php_patterns() {
        assert!(assert_valid_database_name("s1_abc").is_ok());
        assert!(assert_valid_database_name("bad-name").is_err());
        assert!(assert_valid_database_name(&"a".repeat(65)).is_err());
        assert!(assert_valid_username(&"u".repeat(32)).is_ok());
        assert!(assert_valid_username(&"u".repeat(33)).is_err());
        assert!(assert_valid_username("").is_err());
        assert!(assert_valid_remote("%").is_ok());
        assert!(assert_valid_remote("10.0.%").is_ok());
        assert!(assert_valid_remote("a..b").is_err());
        assert!(assert_valid_remote("x'y").is_err());
        assert!(assert_valid_remote("").is_err());
    }

    #[test]
    fn secrets_are_redacted() {
        assert_eq!(sanitize("bad hunter2 here", &["hunter2"]), "bad [redacted] here");
        assert_eq!(sanitize("  ", &["x"]), FALLBACK_MESSAGE);
        assert_eq!(sanitize("plain", &[""]), "plain");
    }
}
