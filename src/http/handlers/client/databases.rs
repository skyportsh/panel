//! The databases page and its databases (`ServerDatabasesController`). Passwords are only sent
//! to users holding `database.view_password`.

use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::{Field, RuleError, ValidationRule};
use serde_json::{Value, json};

use crate::authorize_server_request;
use crate::models::{DatabaseHost, Server, ServerDatabase, User};
use crate::services::server_access;
use crate::services::server_databases::{self, NewDatabase, has_capacity};
use crate::support::time::iso8601;

pub async fn index(user: Authenticated<User>, server: Server) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("database.read")).await?;
    let can_view_password = server_access::has_permission(&user, &server, "database.view_password").await?;

    let hosts = DatabaseHost::query()
        .filter(DatabaseHost::node_id.is_null() | DatabaseHost::node_id.eq(server.node_id))
        .order_by(DatabaseHost::name)
        .order_by(DatabaseHost::id)
        .get()
        .await?;
    let host_entry =
        |host: &DatabaseHost| json!({ "id": host.id, "name": host.name, "host": host.host, "port": host.port });

    let mut databases = ServerDatabase::query()
        .filter(ServerDatabase::server_id.eq(server.id))
        .order_by(ServerDatabase::database)
        .order_by(ServerDatabase::id)
        .get()
        .await?;
    let mut database_entries = Vec::with_capacity(databases.len());
    for database in databases.drain(..) {
        let host = match hosts.iter().find(|host| host.id == database.database_host_id) {
            Some(host) => Some(host.clone()),
            None => DatabaseHost::find(database.database_host_id).await?,
        };
        database_entries.push(json!({
            "id": database.id,
            "name": database.name,
            "database": database.database,
            "username": database.username,
            "remote": database.remote,
            "password": if can_view_password { Some(database.password.clone().into_inner()) } else { None },
            "host": host.as_ref().map(host_entry),
            "created_at": database.created_at.as_ref().map(iso8601),
        }));
    }

    let mut host_entries: Vec<Value> = Vec::with_capacity(hosts.len());
    for host in &hosts {
        let count = ServerDatabase::query()
            .filter(ServerDatabase::database_host_id.eq(host.id))
            .count()
            .await?;
        host_entries.push(json!({
            "id": host.id,
            "name": host.name,
            "host": host.host,
            "port": host.port,
            "max_databases": host.max_databases,
            "databases_count": count,
            "has_capacity": has_capacity(host, count),
        }));
    }

    Ok(inertia::render(
        "server/databases",
        props! {
            canViewPassword => can_view_password,
            databases => database_entries,
            hosts => host_entries,
            server => json!({
                "id": server.id,
                "name": server.name,
                "status": server.status,
                "node_id": server.node_id,
                "database_limit": server.database_limit,
            }),
        },
    )
    .into_response())
}

/// The allowed-connections host may not contain `..`.
pub struct NoConsecutiveDots;

impl ValidationRule for NoConsecutiveDots {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match field.value.and_then(|value| value.as_str()) {
            Some(value) if value.contains("..") => Err(RuleError::invalid(
                "The allowed connections host cannot contain consecutive dots.",
            )),
            _ => Ok(()),
        }
    }
}

#[laravel::input]
pub struct StoreDatabase {
    #[validate(
        required.message("Please enter a database name."),
        max_length(48).message("The database name may not exceed 48 characters."),
        regex(r"\A[A-Za-z0-9_]+\z").message("The database name may only contain letters, numbers, and underscores.")
    )]
    database: String,
    #[validate(
        max_length(255),
        regex(r"\A(?:%|localhost|[A-Za-z0-9._%-]+)\z").message("The allowed connections host contains invalid characters."),
        NoConsecutiveDots
    )]
    remote: Option<String>,
    #[validate(
        required.message("Please select a database host."),
        exists(DatabaseHost::id).message("Please select a valid database host.")
    )]
    database_host_id: i64,
}
authorize_server_request!(StoreDatabase, permission = "database.create");

pub async fn store(
    user: Authenticated<User>,
    server: Server,
    Valid(input): Valid<StoreDatabase>,
) -> laravel::Result<Response> {
    server_access::authorize(&user, &server, Some("database.create")).await?;

    // PHP's `prepareForValidation`: a blank remote means anywhere (`%`).
    let remote = input
        .remote
        .map(|remote| remote.trim().to_owned())
        .filter(|remote| !remote.is_empty());
    server_databases::create(
        &server,
        NewDatabase {
            database: input.database.trim().to_owned(),
            remote: remote.unwrap_or_else(|| "%".to_owned()),
            host_id: input.database_host_id,
        },
    )
    .await?;

    Ok(Redirect::back().with("success", "Database created.").into_response())
}

async fn find(id: i64) -> laravel::Result<ServerDatabase> {
    ServerDatabase::find(id).await?.ok_or_else(|| laravel::abort(404))
}

pub async fn rotate_password(
    user: Authenticated<User>,
    server: Server,
    Params((_, database)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let database = find(database).await?;
    server_access::authorize(&user, &server, Some("database.update")).await?;
    server_databases::rotate_password(&server, &database).await?;

    Ok(Redirect::back()
        .with("success", "Database password rotated.")
        .into_response())
}

pub async fn destroy(
    user: Authenticated<User>,
    server: Server,
    Params((_, database)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let database = find(database).await?;
    server_access::authorize(&user, &server, Some("database.delete")).await?;
    server_databases::delete(&server, &database).await?;

    Ok(Redirect::back().with("success", "Database deleted.").into_response())
}
