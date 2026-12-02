//! Databases a server's users create on the panel's database hosts (PHP's
//! `ServerDatabaseService`).

use laravel::db;
use laravel::model::{create, update};

use crate::http::handlers::invalid;
use crate::models::{DatabaseHost, Server, ServerDatabase};
use crate::services::database_provisioner::{generate_password, provisioner};

pub const FOREIGN_DATABASE: &str = "This database does not belong to this server.";

/// What a user asked for: the short name, who may connect, and the host.
pub struct NewDatabase {
    pub database: String,
    pub remote: String,
    pub host_id: i64,
}

/// Whether the host can take another database (PHP's `DatabaseHost::hasCapacity`).
pub fn has_capacity(host: &DatabaseHost, count: u64) -> bool {
    host.max_databases
        .is_none_or(|max| i64::try_from(count).unwrap_or(i64::MAX) < max)
}

async fn unique_username(server_id: i64, host_id: i64) -> laravel::Result<String> {
    for _ in 0..5 {
        let candidate = format!("u{server_id}_{}", laravel::str::random(10).to_lowercase());
        let taken = ServerDatabase::query()
            .filter(ServerDatabase::database_host_id.eq(host_id) & ServerDatabase::username.eq(candidate.as_str()))
            .exists()
            .await?;
        if !taken {
            return Ok(candidate);
        }
    }

    Ok(format!("u{server_id}_{}", laravel::str::random(12).to_lowercase()))
}

/// Records the database within the server's limit and the host's capacity, then creates it on the
/// host; the record is removed again when that fails.
pub async fn create(server: &Server, input: NewDatabase) -> laravel::Result<ServerDatabase> {
    let password = generate_password();
    let created = db::transaction(async |_tx| {
        let locked = Server::query()
            .filter(Server::id.eq(server.id))
            .lock_for_update()
            .first()
            .await?
            .ok_or_else(|| laravel::abort(404))?;
        if locked.database_limit <= 0 {
            return Ok(Err(("database", "Databases are disabled for this server.".to_owned())));
        }
        let count = ServerDatabase::query()
            .filter(ServerDatabase::server_id.eq(locked.id))
            .count()
            .await?;
        if i64::try_from(count).unwrap_or(i64::MAX) >= locked.database_limit {
            return Ok(Err((
                "database",
                format!("You have reached the database limit of {}.", locked.database_limit),
            )));
        }

        let host = DatabaseHost::query()
            .filter(DatabaseHost::id.eq(input.host_id))
            .lock_for_update()
            .first()
            .await?
            .filter(|host| host.node_id.is_none_or(|node| node == locked.node_id));
        let Some(host) = host else {
            return Ok(Err((
                "database_host_id",
                "The selected database host is not available for this server.".to_owned(),
            )));
        };
        let on_host = ServerDatabase::query()
            .filter(ServerDatabase::database_host_id.eq(host.id))
            .count()
            .await?;
        if !has_capacity(&host, on_host) {
            return Ok(Err((
                "database_host_id",
                "The selected database host has reached its maximum database capacity.".to_owned(),
            )));
        }

        let full_name = format!("s{}_{}", locked.id, input.database);
        if full_name.len() > 64 {
            return Ok(Err((
                "database",
                "The prefixed database name exceeds the 64-character limit.".to_owned(),
            )));
        }
        let exists = ServerDatabase::query()
            .filter(ServerDatabase::database_host_id.eq(host.id) & ServerDatabase::database.eq(full_name.as_str()))
            .exists()
            .await?;
        if exists {
            return Ok(Err((
                "database",
                "A database with that name already exists on the selected host.".to_owned(),
            )));
        }

        let username = unique_username(locked.id, host.id).await?;
        let database = create!(ServerDatabase {
            server_id: locked.id,
            database_host_id: host.id,
            name: input.database.as_str(),
            database: full_name,
            username: username,
            remote: input.remote.as_str(),
            password: password.as_str(),
        })
        .await?;
        Ok(Ok((database, host)))
    })
    .await?;

    let (database, host) = created.map_err(|(field, message)| invalid(field, &message))?;
    if let Err(error) = provisioner().await?.create_database(&host, &database, &password).await {
        tracing::warn!(server_id = server.id, database_host_id = host.id, database = %database.database, %error, "Failed to provision server database on remote host.");
        database.delete().await?;
        return Err(invalid(
            "database",
            "Could not create the database on the host. Please contact an administrator.",
        ));
    }

    Ok(database)
}

async fn host_of(database: &ServerDatabase) -> laravel::Result<Option<DatabaseHost>> {
    DatabaseHost::find(database.database_host_id).await
}

/// Gives the database a new password on its host, then stores it.
pub async fn rotate_password(server: &Server, database: &ServerDatabase) -> laravel::Result<()> {
    if database.server_id != server.id {
        return Err(laravel::abort_with(422, FOREIGN_DATABASE));
    }
    let Some(host) = host_of(database).await? else {
        return Err(invalid(
            "database",
            "The database host for this database could not be found.",
        ));
    };

    let password = generate_password();
    if let Err(error) = provisioner().await?.rotate_password(&host, database, &password).await {
        tracing::warn!(server_id = server.id, server_database_id = database.id, %error, "Failed to rotate server database password on remote host.");
        return Err(invalid(
            "database",
            "Could not rotate the database password. Please contact an administrator.",
        ));
    }

    db::transaction(async |_tx| {
        let mut locked = ServerDatabase::query()
            .filter(ServerDatabase::id.eq(database.id))
            .lock_for_update()
            .first()
            .await?
            .ok_or_else(|| laravel::abort(404))?;
        if locked.server_id != server.id {
            return Err(laravel::abort_with(422, FOREIGN_DATABASE));
        }
        update!(locked {
            password: password.as_str()
        })
        .await?;
        Ok(())
    })
    .await
}

/// Drops the database from its host, then deletes the record. The record stays when the host
/// can't drop it.
pub async fn delete(server: &Server, database: &ServerDatabase) -> laravel::Result<()> {
    if database.server_id != server.id {
        return Err(laravel::abort_with(422, FOREIGN_DATABASE));
    }
    if let Some(host) = host_of(database).await?
        && let Err(error) = provisioner().await?.drop_database(&host, database).await
    {
        tracing::warn!(server_id = server.id, server_database_id = database.id, %error, "Failed to drop server database from remote host.");
        return Err(invalid(
            "database",
            "Could not remove the database from the host. Please contact an administrator.",
        ));
    }

    db::transaction(async |_tx| {
        let locked = ServerDatabase::query()
            .filter(ServerDatabase::id.eq(database.id))
            .lock_for_update()
            .first()
            .await?
            .ok_or_else(|| laravel::abort(404))?;
        if locked.server_id != server.id {
            return Err(laravel::abort_with(422, FOREIGN_DATABASE));
        }
        locked.delete().await?;
        Ok(())
    })
    .await
}
