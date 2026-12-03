//! `/admin/databases` (`DatabaseHostsController` and `DatabaseHostService`): the MySQL hosts that
//! server databases are provisioned on.

use laravel::db::{self, col};
use laravel::inertia::{self, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::{Rule, Rules, ValidatesRequest};
use serde_json::{Value, json};

use super::{ValidNodeFqdn, back_with_error, counted, search_term, success};
use crate::models::{DatabaseHost, Node, ServerDatabase};
use crate::services::database_provisioner;
use crate::support::time::iso8601_opt;

#[laravel::query]
pub struct DatabaseHostFilters {
    search: Option<String>,
}

pub async fn index(Query(filters): Query<DatabaseHostFilters>) -> laravel::Result<Response> {
    let search = search_term(filters.search.as_ref());

    let hosts = DatabaseHost::query()
        .with(DatabaseHost::node)
        .with(
            DatabaseHost::databases
                .query(|query| query.order_by(ServerDatabase::database.asc()))
                .with(ServerDatabase::server),
        )
        .filter(search.map(|term| {
            DatabaseHost::name.contains(term)
                | DatabaseHost::host.contains(term)
                | DatabaseHost::username.contains(term)
                | DatabaseHost::node.exists_where(Node::name.contains(term))
        }))
        .order_by(DatabaseHost::updated_at.desc())
        .order_by(DatabaseHost::id.desc())
        .paginate(10)
        .await?
        .with_query_string()
        .map(|host: DatabaseHost| -> Value { resource(&host) });

    let nodes: Vec<Value> = Node::query()
        .order_by(Node::name.asc())
        .get()
        .await?
        .iter()
        .map(|node| json!({ "id": node.id, "name": node.name }))
        .collect();

    Ok(inertia::render(
        "admin/databases",
        props! {
            databaseHosts => hosts,
            nodes => nodes,
            filters => json!({ "search": filters.search.clone().unwrap_or_default() }),
        },
    )
    .into_response())
}

/// A host row of the list, without its password.
fn resource(host: &DatabaseHost) -> Value {
    let databases: Vec<Value> = host
        .databases
        .iter()
        .map(|database| {
            json!({
                "id": database.id,
                "name": database.name,
                "database": database.database,
                "username": database.username,
                "remote": database.remote,
                "server": database.server.try_loaded().map(|server| json!({ "id": server.id, "name": server.name })),
                "created_at": iso8601_opt(database.created_at.as_ref()),
            })
        })
        .collect();

    json!({
        "id": host.id,
        "name": host.name,
        "host": host.host,
        "port": host.port,
        "username": host.username,
        "max_databases": host.max_databases,
        "node_id": host.node_id,
        "node": host.node.as_ref().map(|node| json!({ "id": node.id, "name": node.name })),
        "databases_count": databases.len(),
        "databases": databases,
        "created_at": iso8601_opt(host.created_at.as_ref()),
        "updated_at": iso8601_opt(host.updated_at.as_ref()),
    })
}

/// `StoreDatabaseHostRequest`. Blank `max_databases` and `node_id` arrive as null
/// (`ConvertEmptyStringsToNull`), which is what its `prepareForValidation` did.
#[laravel::input]
#[validate(authenticated)]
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

pub async fn store(Valid(input): Valid<StoreDatabaseHost>) -> laravel::Result<Redirect> {
    create!(DatabaseHost {
        name: input.name,
        host: input.host,
        port: input.port,
        username: input.username,
        password: input.password,
        max_databases: input.max_databases,
        node_id: input.node_id,
    })
    .await?;

    Ok(success("Database host created."))
}

/// `UpdateDatabaseHostRequest`: like the store request, except that a blank password keeps the
/// stored one.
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
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        request.authenticated().await
    }

    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let id: i64 = request
            .route("databaseHost")
            .and_then(|value| value.parse().ok())
            .unwrap_or_default();

        Ok(rules.field(
            "name",
            [Rule::unique(DatabaseHost::name)
                .ignore(id)
                .message("That database host name is already in use.")],
        ))
    }
}

pub async fn update(Params(id): Params<i64>, Valid(input): Valid<UpdateDatabaseHost>) -> laravel::Result<Redirect> {
    let mut host = DatabaseHost::find_or_fail(id).await?;
    update!(host {
        name: input.name,
        host: input.host,
        port: input.port,
        username: input.username,
        max_databases: input.max_databases,
        node_id: input.node_id,
    })
    .await?;
    if let Some(password) = input.password {
        update!(host { password: password }).await?;
    }

    Ok(success("Database host updated."))
}

/// Connects to the host with its stored credentials; a failure comes back as an error on `host`.
pub async fn test_connection(Params(id): Params<i64>) -> laravel::Result<Redirect> {
    let host = DatabaseHost::find_or_fail(id).await?;

    Ok(
        match database_provisioner::provisioner().await?.test_connection(&host).await {
            Ok(()) => success("Connection to database host succeeded."),
            Err(error) => back_with_error("host", error),
        },
    )
}

/// Deletes the host unless it still has server databases. The host row is locked first, as in
/// PHP, so a database can't be provisioned on it in between.
pub async fn destroy(Params(id): Params<i64>) -> laravel::Result<Redirect> {
    let host = DatabaseHost::find_or_fail(id).await?;
    if !delete_unused(&[host.id]).await? {
        return Ok(back_with_error(
            "host",
            "Cannot delete a database host that still has active server databases.",
        ));
    }

    Ok(success("Database host deleted."))
}

#[laravel::input]
#[validate(authenticated)]
pub struct BulkDestroyDatabaseHosts {
    #[validate(required, each(exists(DatabaseHost::id)))]
    ids: Vec<i64>,
}

pub async fn bulk_destroy(Valid(input): Valid<BulkDestroyDatabaseHosts>) -> laravel::Result<Redirect> {
    let mut ids = input.ids;
    ids.sort_unstable();
    ids.dedup();

    if !delete_unused(&ids).await? {
        return Ok(back_with_error(
            "host",
            "Cannot delete database hosts that still have active server databases.",
        ));
    }

    Ok(success(format!(
        "{} deleted.",
        counted(ids.len(), "database host", "database hosts")
    )))
}

/// Deletes the hosts in one transaction that locks them, or none of them when one still has
/// server databases. Returns whether they were deleted.
pub async fn delete_unused(ids: &[i64]) -> laravel::Result<bool> {
    db::transaction(async |_tx| {
        db::default_connection()?
            .table("database_hosts")
            .filter(col("id").is_in(ids))
            .order_by(col("id").asc())
            .select(["id"])
            .lock_for_update()
            .get::<(i64,)>()
            .await?;

        let in_use = ServerDatabase::query()
            .filter(ServerDatabase::database_host_id.is_in(ids))
            .exists()
            .await?;
        if in_use {
            return Ok(false);
        }

        DatabaseHost::query()
            .filter(DatabaseHost::id.is_in(ids))
            .delete()
            .await?;

        Ok(true)
    })
    .await
}
