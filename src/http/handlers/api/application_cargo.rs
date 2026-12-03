//! The Application API's cargo and depot (the PHP panel's `Api\V1\Application\CargoController`
//! and `DepotController`), over `services::{cargo_definitions, depot}` and the admin cargo page's
//! uniqueness check.

use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::json;

use super::resource;
use super::resources::cargo_attributes;
use super::support::{collection_response, empty_response, paginate_query, query_filled, query_param};
use crate::http::handlers::admin::cargo::{delete_unused, ensure_unique};
use crate::http::handlers::admin::{counted, php_boolean};
use crate::http::handlers::invalid;
use crate::models::Cargo;
use crate::services::api_key_authentication::ApiAuth;
use crate::services::cargo_definitions::{self, DefinitionError};
use crate::services::depot;

/// `GET /api/v1/application/cargo`: by ID with their server counts, filtered by `?source_type=`
/// and `?search=` (name, author, description or slug); `?include_definition=false` leaves out
/// the definition and cargofile.
pub async fn index(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let include_definition = query_param(&request, "include_definition").is_none_or(|value| php_boolean(Some(&value)));

    let mut query = Cargo::query().with_count(Cargo::servers).order_by(Cargo::id.asc());
    if let Some(source_type) = query_filled(&request, "source_type") {
        query = query.filter(Cargo::source_type.eq(source_type));
    }
    if let Some(search) = query_filled(&request, "search") {
        query = query.filter(
            Cargo::name.contains(&search)
                | Cargo::author.contains(&search)
                | Cargo::description.contains(&search)
                | Cargo::slug.contains(&search),
        );
    }

    let page = paginate_query(query, &request).await?;
    Ok(collection_response(
        page,
        "cargo",
        |cargo| cargo_attributes(cargo, include_definition, Some(cargo.servers.count())),
        None,
    ))
}

fn definition_error(field: &str) -> impl Fn(DefinitionError) -> laravel::Error + '_ {
    move |error| invalid(field, &error.0)
}

/// `StoreCargoRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct StoreCargo {
    #[validate(
        required.message("Please enter a cargo name."),
        max_length(255),
        unique(Cargo::name).message("That cargo name is already in use.")
    )]
    name: String,
    #[validate(required.message("Please enter a cargo author."), max_length(255))]
    author: String,
    description: Option<String>,
    #[validate(required.message("Please enter a startup command."))]
    startup: String,
}

/// `POST /api/v1/application/cargo`: a starter cargo from a name, author and startup command.
pub async fn store(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: StoreCargo = request.validate().await?;
    let compiled = cargo_definitions::starter(&input.name, &input.author, input.description.as_deref(), &input.startup)
        .and_then(|definition| cargo_definitions::compile(&definition))
        .map_err(definition_error("name"))?;
    ensure_unique(&compiled, None).await?;
    let cargo = compiled.create().await?;

    Ok(resource(
        "cargo",
        cargo_attributes(&cargo, true, None),
        StatusCode::CREATED,
        None,
    ))
}

/// `ImportCargoRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct ImportCargo {
    #[validate(required.message("Paste a .cargofile or Pterodactyl egg export to import."))]
    content: String,
}

/// `POST /api/v1/application/cargo/import`: a `.cargofile` or Pterodactyl egg; an unreadable one
/// is a validation error on `content`.
pub async fn import(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: ImportCargo = request.validate().await?;
    let compiled = cargo_definitions::parse_import(&input.content).map_err(definition_error("content"))?;
    ensure_unique(&compiled, None).await?;
    let cargo = compiled.create().await?;

    Ok(resource(
        "cargo",
        cargo_attributes(&cargo, true, None),
        StatusCode::CREATED,
        None,
    ))
}

/// `GET /api/v1/application/cargo/{cargo}`, with its server count.
pub async fn show(_auth: ApiAuth, cargo: Cargo) -> laravel::Result<Response> {
    let servers = crate::models::Server::query()
        .filter(crate::models::Server::cargo_id.eq(cargo.id))
        .count()
        .await?;

    Ok(resource(
        "cargo",
        cargo_attributes(&cargo, true, Some(servers)),
        StatusCode::OK,
        None,
    ))
}

/// `UpdateCargoRequest`.
#[laravel::input]
#[validate(anyone)]
pub struct UpdateCargo {
    #[validate(required.message("Please provide a cargofile definition."))]
    cargofile: String,
    requires_privileged: Option<bool>,
}

/// `PATCH /api/v1/application/cargo/{cargo}`: replaces the cargo from its cargofile; leaving out
/// `requires_privileged` keeps the stored flag.
pub async fn update(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let mut cargo: Cargo = request.model("cargo").await?;
    let input: UpdateCargo = request.validate().await?;
    let compiled = cargo_definitions::parse_cargofile(&input.cargofile).map_err(definition_error("cargofile"))?;
    ensure_unique(&compiled, Some(cargo.id)).await?;
    let requires_privileged = input.requires_privileged.unwrap_or(cargo.requires_privileged);
    compiled.update(&mut cargo, requires_privileged).await?;
    let fresh = Cargo::find_or_fail(cargo.id).await?;

    Ok(resource(
        "cargo",
        cargo_attributes(&fresh, true, None),
        StatusCode::OK,
        None,
    ))
}

/// `DELETE /api/v1/application/cargo/{cargo}`.
pub async fn destroy(_auth: ApiAuth, cargo: Cargo) -> laravel::Result<Response> {
    if !delete_unused(&[cargo.id]).await? {
        return Err(invalid(
            "cargo",
            "Cannot delete cargo that is still used by active servers.",
        ));
    }

    Ok(empty_response())
}

/// `ids` of `bulkDestroy`.
#[laravel::input]
#[validate(anyone)]
pub struct BulkDestroyCargo {
    #[validate(required, min_items(1), max_items(100), each(required, exists(Cargo::id)))]
    ids: Vec<i64>,
}

/// `DELETE /api/v1/application/cargo/bulk`.
pub async fn bulk_destroy(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: BulkDestroyCargo = request.validate().await?;
    let mut ids = input.ids;
    ids.sort_unstable();
    ids.dedup();
    if !delete_unused(&ids).await? {
        return Err(invalid(
            "cargo",
            "Cannot delete cargo that is still used by active servers.",
        ));
    }

    Ok(resource(
        "bulk_cargo_deletion",
        json!({ "deleted_count": ids.len() }),
        StatusCode::OK,
        None,
    ))
}

// ---------------------------------------------------------------- depot

/// `GET /api/v1/application/depot`: the catalog and the installed entries.
pub async fn depot_index(_auth: ApiAuth) -> laravel::Result<Response> {
    Ok(resource("depot_catalog", depot::payload().await?, StatusCode::OK, None))
}

/// `resolve`: the depot entry, or a validation error on `key`.
fn resolve(key: &str) -> laravel::Result<&'static serde_json::Value> {
    depot::find_or_fail(key).map_err(|message| invalid("key", &message))
}

/// `POST /api/v1/application/depot/{key}/install`: installs the entry as a cargo (`201`), or
/// returns the cargo that has its slug already (`200`), with `meta.already_installed`.
pub async fn depot_install(_auth: ApiAuth, Params(key): Params<String>) -> laravel::Result<Response> {
    let item = resolve(&key)?;
    let compiled = cargo_definitions::compile(&depot::build_definition(item)).map_err(definition_error("key"))?;

    if let Some(existing) = Cargo::query()
        .filter(Cargo::slug.eq(compiled.slug.clone()))
        .first()
        .await?
    {
        return Ok(resource(
            "cargo",
            cargo_attributes(&existing, true, None),
            StatusCode::OK,
            Some(json!({ "already_installed": true })),
        ));
    }
    let cargo = compiled.create().await?;

    Ok(resource(
        "cargo",
        cargo_attributes(&cargo, true, None),
        StatusCode::CREATED,
        Some(json!({ "already_installed": false })),
    ))
}

/// `DELETE /api/v1/application/depot/{key}`: removes the entry's cargo unless servers use it; a
/// cargo that isn't installed is a no-op.
pub async fn depot_destroy(_auth: ApiAuth, Params(key): Params<String>) -> laravel::Result<Response> {
    let item = resolve(&key)?;
    let name = item["name"].as_str().unwrap_or_default();

    let Some(cargo) = Cargo::query()
        .with_count(Cargo::servers)
        .filter(Cargo::slug.eq(depot::slug(item)))
        .first()
        .await?
    else {
        return Ok(empty_response());
    };

    let servers = usize::try_from(cargo.servers.count()).unwrap_or(usize::MAX);
    if servers > 0 {
        return Err(invalid(
            "key",
            &format!(
                "{name} is used by {}. Remove them first.",
                counted(servers, "server", "servers")
            ),
        ));
    }
    cargo.delete().await?;

    Ok(empty_response())
}
