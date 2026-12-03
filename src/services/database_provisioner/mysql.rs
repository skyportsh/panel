//! The provisioner that runs [`super`]'s statements on a MySQL/MariaDB database host.
//!
//! Everything here needs a reachable database server, so the tests swap in
//! [`FakeDatabaseProvisioner`](super::FakeDatabaseProvisioner) and test the statements themselves
//! (`create_statements` and the rest) instead. This file is left out of the coverage and mutation
//! runs for that reason (see `docs/architecture.md`).

use std::time::Duration;

use laravel::config::database::ConnectionConfig;
use laravel::db::sqlx::AssertSqlSafe;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

use super::{
    DatabaseProvisioner, Provisioned, check, create_cleanup_statements, create_statements, drop_statements,
    rotate_statements, sanitize,
};
use crate::daemon::is_valid_fqdn;
use crate::models::{DatabaseHost, ServerDatabase};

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
            let statements = create_statements(database.into(), password)?;
            match Self::run(host, &statements, &[password]).await {
                Ok(_) => Ok(()),
                Err((failed_at, message)) => {
                    let cleanup = create_cleanup_statements(database.into(), failed_at);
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
            let statements = rotate_statements(database.into(), password)?;
            Self::run(host, &statements, &[password])
                .await
                .map(drop)
                .map_err(|(_, message)| message)
        })
    }

    fn drop_database<'a>(&'a self, host: &'a DatabaseHost, database: &'a ServerDatabase) -> Provisioned<'a> {
        Box::pin(async move {
            let statements = drop_statements(database.into())?;
            Self::run(host, &statements, &[])
                .await
                .map(drop)
                .map_err(|(_, message)| message)
        })
    }
}
