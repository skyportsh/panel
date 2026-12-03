//! The Client API's server databases (the PHP panel's `Api\V1\Client\ServerDatabaseController`),
//! over `services::server_databases`. Passwords are only shown when both the key and the user
//! hold `database.view_password`.

use std::collections::HashMap;

use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::{Map, Value, json};

use super::resource;
use super::resources::{database_host_attributes, server_database_attributes};
use super::server_access::{authorize_form_permission, authorize_server_access, has_effective_server_permission};
use super::support::{Listing, collection_response, empty_response, not_found, paginate_query};
use crate::http::handlers::client::databases::NoConsecutiveDots;
use crate::models::{DatabaseHost, Server, ServerDatabase};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::server_databases::{self, NewDatabase};

pub const NOT_FOUND: &str = "The requested database could not be found.";

async fn can_view_password(auth: &ApiAuth, server: &Server) -> laravel::Result<bool> {
    has_effective_server_permission(auth, server, "database.view_password").await
}

/// The `{database}` of the route: a `404` when it doesn't exist.
async fn find(id: i64) -> laravel::Result<ServerDatabase> {
    ServerDatabase::find(id).await?.ok_or_else(|| laravel::abort(404))
}

fn ensure_owned(server: &Server, database: &ServerDatabase) -> laravel::Result<()> {
    if database.server_id == server.id {
        Ok(())
    } else {
        Err(not_found(NOT_FOUND))
    }
}

/// The database with its host loaded, as PHP's service returns it.
async fn with_host(database: &ServerDatabase, can_view_password: bool) -> laravel::Result<Value> {
    let host = DatabaseHost::find(database.database_host_id).await?;

    Ok(server_database_attributes(database, host.as_ref(), can_view_password))
}

fn listing_items<T>(listing: &Listing<T>) -> &[T] {
    match listing {
        Listing::Offset(page) => page.items(),
        Listing::Cursor(page) => page.items(),
        Listing::Plain(items) => items,
    }
}

/// `GET /api/v1/client/servers/{server}/databases`: oldest first, with `database_limit` and
/// `can_view_password` in `meta`.
pub async fn index(auth: ApiAuth, server: Server, request: Request) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "database.read").await?;
    let can_view_password = can_view_password(&auth, &server).await?;

    let query = ServerDatabase::query()
        .filter(ServerDatabase::server_id.eq(server.id))
        .order_by(ServerDatabase::id);
    let page = paginate_query(query, &request).await?;
    let host_ids: Vec<i64> = listing_items(&page)
        .iter()
        .map(|database| database.database_host_id)
        .collect();
    let hosts: HashMap<i64, DatabaseHost> = if host_ids.is_empty() {
        HashMap::new()
    } else {
        DatabaseHost::query()
            .filter(DatabaseHost::id.is_in(host_ids))
            .get()
            .await?
            .into_iter()
            .map(|host| (host.id, host))
            .collect()
    };
    let mut meta = Map::new();
    meta.insert("database_limit".into(), json!(server.database_limit));
    meta.insert("can_view_password".into(), json!(can_view_password));

    Ok(collection_response(
        page,
        "server_database",
        |database| server_database_attributes(database, hosts.get(&database.database_host_id), can_view_password),
        Some(meta),
    ))
}

/// `GET /api/v1/client/servers/{server}/databases/hosts`: the hosts the server may use (global
/// ones and its node's), by name, with their usage.
pub async fn hosts(auth: ApiAuth, server: Server) -> laravel::Result<Response> {
    authorize_server_access(&auth, &server, "database.read").await?;

    let hosts = DatabaseHost::query()
        .filter(DatabaseHost::node_id.is_null() | DatabaseHost::node_id.eq(server.node_id))
        .order_by(DatabaseHost::name)
        .get()
        .await?;
    let mut counts = HashMap::new();
    for host in &hosts {
        let count = ServerDatabase::query()
            .filter(ServerDatabase::database_host_id.eq(host.id))
            .count()
            .await?;
        counts.insert(host.id, count);
    }

    Ok(collection_response(
        hosts,
        "database_host",
        |host| database_host_attributes(host, counts.get(&host.id).copied(), true),
        None,
    ))
}

/// `StoreServerDatabaseRequest`, after its `prepareForValidation` (see [`store`]).
#[laravel::input]
#[validate(anyone)]
pub struct StoreDatabase {
    #[validate(
        required.message("Please enter a database name."),
        min_length(1),
        max_length(48).message("The database name may not exceed 48 characters."),
        regex(r"\A[A-Za-z0-9_]+\z").message("The database name may only contain letters, numbers, and underscores.")
    )]
    database: String,
    #[validate(
        required,
        max_length(255),
        regex(r"\A(?:%|localhost|[A-Za-z0-9._%-]+)\z").message("The allowed connections host contains invalid characters."),
        NoConsecutiveDots
    )]
    remote: String,
    #[validate(
        required.message("Please select a database host."),
        exists(DatabaseHost::id).message("Please select a valid database host.")
    )]
    database_host_id: i64,
}

/// `POST /api/v1/client/servers/{server}/databases`: creates the database on the chosen host.
pub async fn store(auth: ApiAuth, server: Server, mut request: Request) -> laravel::Result<Response> {
    authorize_form_permission(&auth, &server, "database.create").await?;
    // `prepareForValidation`: a blank or missing remote means anywhere (`%`); names are trimmed.
    request.transform_input(|input| {
        let remote = match input.get("remote") {
            Some(Value::String(remote)) if !remote.trim().is_empty() => remote.trim().to_owned(),
            _ => "%".to_owned(),
        };
        input.insert("remote".to_owned(), Value::String(remote));
        if let Some(Value::String(database)) = input.get("database") {
            let trimmed = database.trim().to_owned();
            input.insert("database".to_owned(), Value::String(trimmed));
        }
    });
    let input: StoreDatabase = request.validate().await?;
    authorize_server_access(&auth, &server, "database.create").await?;

    let database = server_databases::create(
        &server,
        NewDatabase {
            database: input.database,
            remote: input.remote,
            host_id: input.database_host_id,
        },
    )
    .await?;
    let can_view_password = can_view_password(&auth, &server).await?;

    Ok(resource(
        "server_database",
        with_host(&database, can_view_password).await?,
        StatusCode::CREATED,
        None,
    ))
}

/// `POST /api/v1/client/servers/{server}/databases/{database}/rotate-password`.
pub async fn rotate_password(
    auth: ApiAuth,
    server: Server,
    Params((_, database)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let database = find(database).await?;
    authorize_server_access(&auth, &server, "database.update").await?;
    ensure_owned(&server, &database)?;

    server_databases::rotate_password(&server, &database).await?;
    let updated = ServerDatabase::find_or_fail(database.id).await?;
    let can_view_password = can_view_password(&auth, &server).await?;

    Ok(resource(
        "server_database",
        with_host(&updated, can_view_password).await?,
        StatusCode::OK,
        None,
    ))
}

/// `DELETE /api/v1/client/servers/{server}/databases/{database}`: drops it from its host.
pub async fn destroy(
    auth: ApiAuth,
    server: Server,
    Params((_, database)): Params<(i64, i64)>,
) -> laravel::Result<Response> {
    let database = find(database).await?;
    authorize_server_access(&auth, &server, "database.delete").await?;
    ensure_owned(&server, &database)?;

    server_databases::delete(&server, &database).await?;

    Ok(empty_response())
}
