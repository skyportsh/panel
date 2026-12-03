//! The Application API's database hosts (the PHP panel's
//! `Api\V1\Application\DatabaseHostController` over `DatabaseHostService`). The password is
//! never shown.

use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{Rule, Rules, ValidatesRequest};
use serde_json::json;

use super::resource;
use super::resources::application_database_host_attributes;
use super::support::{Listing, collection_response, empty_response, paginate_query, query_filled, requested_includes};
use crate::http::handlers::admin::ValidNodeFqdn;
use crate::http::handlers::admin::database_hosts::delete_unused;
use crate::http::handlers::invalid;
use crate::models::{DatabaseHost, Node, ServerDatabase};
use crate::services::api_key_authentication::ApiAuth;
use crate::services::database_provisioner;

const INCLUDES: [&str; 2] = ["node", "databases"];

/// A host with its node and database count loaded, and its databases when `with_databases`.
async fn load(id: i64, with_databases: bool) -> laravel::Result<DatabaseHost> {
    let mut query = DatabaseHost::query()
        .filter(DatabaseHost::id.eq(id))
        .with(DatabaseHost::node)
        .with_count(DatabaseHost::databases);
    if with_databases {
        query = query.with(DatabaseHost::databases.query(|query| query.order_by(ServerDatabase::id.asc())));
    }
    query.first().await?.ok_or_else(|| laravel::abort(404))
}

/// The attributes of a host [`load`]ed with its node, count and (`with_databases`) databases.
fn loaded_attributes(host: &DatabaseHost, with_databases: bool) -> serde_json::Value {
    application_database_host_attributes(
        host,
        Some(host.databases.count()),
        Some(host.node.as_ref()),
        with_databases.then(|| &host.databases[..]),
    )
}

/// `GET /api/v1/application/database-hosts`: by ID with their database counts, filtered by
/// `?node_id=` and `?search=` (name, host or username); `?include=node,databases`.
pub async fn index(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let includes = requested_includes(&request, &INCLUDES);
    let with_node = includes.contains(&"node");
    let with_databases = includes.contains(&"databases");

    let mut query = DatabaseHost::query()
        .with_count(DatabaseHost::databases)
        .order_by(DatabaseHost::id.asc());
    if with_node {
        query = query.with(DatabaseHost::node);
    }
    if with_databases {
        query = query.with(DatabaseHost::databases.query(|query| query.order_by(ServerDatabase::id.asc())));
    }
    if let Some(node_id) = query_filled(&request, "node_id") {
        query = query.filter(DatabaseHost::node_id.eq(node_id.trim().parse::<i64>().unwrap_or(0)));
    }
    if let Some(search) = query_filled(&request, "search") {
        query = query.filter(
            DatabaseHost::name.contains(&search)
                | DatabaseHost::host.contains(&search)
                | DatabaseHost::username.contains(&search),
        );
    }

    let page: Listing<DatabaseHost> = paginate_query(query, &request).await?;
    Ok(collection_response(
        page,
        "database_host",
        |host| {
            application_database_host_attributes(
                host,
                Some(host.databases.count()),
                with_node.then(|| host.node.as_ref()),
                with_databases.then(|| &host.databases[..]),
            )
        },
        None,
    ))
}

/// `StoreDatabaseHostRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct StoreDatabaseHost {
    #[validate(
        required.message("Please enter a database host name."),
        max_length(255),
        unique(DatabaseHost::name).message("That database host name is already in use.")
    )]
    name: String,
    #[validate(required.message("Please enter a host address or IP."), max_length(253), ValidNodeFqdn)]
    host: String,
    #[validate(
        required,
        min_value(1).message("The port must be between 1 and 65535."),
        max_value(65535).message("The port must be between 1 and 65535.")
    )]
    port: i64,
    #[validate(required.message("Please enter a database username."), max_length(255))]
    username: String,
    #[validate(required.message("Please enter a database password."), max_length(1024))]
    password: String,
    #[validate(min_value(0).message("The maximum database limit must be 0 or greater."))]
    max_databases: Option<i64>,
    #[validate(exists(Node::id).message("Please choose a valid node."))]
    node_id: Option<i64>,
}

/// `POST /api/v1/application/database-hosts`.
pub async fn store(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: StoreDatabaseHost = request.validate().await?;
    let host = create!(DatabaseHost {
        name: input.name,
        host: input.host,
        port: input.port,
        username: input.username,
        password: input.password,
        max_databases: input.max_databases,
        node_id: input.node_id,
    })
    .await?;
    let host = load(host.id, false).await?;

    Ok(resource(
        "database_host",
        loaded_attributes(&host, false),
        StatusCode::CREATED,
        None,
    ))
}

/// `GET /api/v1/application/database-hosts/{databaseHost}`: with its node and databases.
pub async fn show(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let host: DatabaseHost = request.model("databaseHost").await?;
    let host = load(host.id, true).await?;

    Ok(resource(
        "database_host",
        loaded_attributes(&host, true),
        StatusCode::OK,
        None,
    ))
}

/// `UpdateDatabaseHostRequest`: a blank password keeps the stored one.
#[laravel::input]
pub struct UpdateDatabaseHost {
    #[validate(required.message("Please enter a database host name."), max_length(255))]
    name: String,
    #[validate(required.message("Please enter a host address or IP."), max_length(253), ValidNodeFqdn)]
    host: String,
    #[validate(
        required,
        min_value(1).message("The port must be between 1 and 65535."),
        max_value(65535).message("The port must be between 1 and 65535.")
    )]
    port: i64,
    #[validate(required.message("Please enter a database username."), max_length(255))]
    username: String,
    #[validate(max_length(1024))]
    password: Option<String>,
    #[validate(min_value(0).message("The maximum database limit must be 0 or greater."))]
    max_databases: Option<i64>,
    #[validate(exists(Node::id).message("Please choose a valid node."))]
    node_id: Option<i64>,
}

impl ValidatesRequest for UpdateDatabaseHost {
    async fn authorize(_request: &Request) -> laravel::Result<bool> {
        Ok(true)
    }

    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let host: DatabaseHost = request.model("databaseHost").await?;
        Ok(rules.field(
            "name",
            [Rule::unique(DatabaseHost::name)
                .ignore(host.id)
                .message("That database host name is already in use.")],
        ))
    }
}

/// `PATCH /api/v1/application/database-hosts/{databaseHost}`.
pub async fn update(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let mut host: DatabaseHost = request.model("databaseHost").await?;
    let input: UpdateDatabaseHost = request.validate().await?;
    update!(host {
        name: input.name,
        host: input.host,
        port: input.port,
        username: input.username,
        max_databases: input.max_databases,
        node_id: input.node_id,
    })
    .await?;
    if let Some(password) = input.password.filter(|password| !password.is_empty()) {
        update!(host { password: password }).await?;
    }
    let host = load(host.id, false).await?;

    Ok(resource(
        "database_host",
        loaded_attributes(&host, false),
        StatusCode::OK,
        None,
    ))
}

/// `POST /api/v1/application/database-hosts/{databaseHost}/test`: connects with the stored
/// credentials; a failure is a validation error on `host`.
pub async fn test_connection(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let host: DatabaseHost = request.model("databaseHost").await?;
    database_provisioner::provisioner()
        .await?
        .test_connection(&host)
        .await
        .map_err(|error| invalid("host", &error))?;

    Ok(resource(
        "database_host_connection",
        json!({ "database_host_id": host.id, "connected": true }),
        StatusCode::OK,
        None,
    ))
}

/// `DELETE /api/v1/application/database-hosts/{databaseHost}`: refused while it has databases.
pub async fn destroy(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let host: DatabaseHost = request.model("databaseHost").await?;
    if !delete_unused(&[host.id]).await? {
        return Err(invalid(
            "host",
            "Cannot delete a database host that still has active server databases.",
        ));
    }

    Ok(empty_response())
}

/// `ids` of `bulkDestroy`.
#[laravel::input]
#[validate(anyone)]
pub struct BulkDestroyDatabaseHosts {
    #[validate(required, min_items(1), max_items(100), each(required, exists(DatabaseHost::id)))]
    ids: Vec<i64>,
}

/// `DELETE /api/v1/application/database-hosts/bulk`: all of them, or none when one still has
/// databases.
pub async fn bulk_destroy(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: BulkDestroyDatabaseHosts = request.validate().await?;
    let mut ids = input.ids;
    ids.sort_unstable();
    ids.dedup();
    if !delete_unused(&ids).await? {
        return Err(invalid(
            "host",
            "Cannot delete database hosts that still have active server databases.",
        ));
    }

    Ok(resource(
        "bulk_database_host_deletion",
        json!({ "deleted_count": ids.len() }),
        StatusCode::OK,
        None,
    ))
}
