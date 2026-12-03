//! `/admin/cargo` and `/admin/depot` (`CargoController` and `DepotController`).

use laravel::db::{self, col};
use laravel::inertia::{self, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::routing::Params;
use laravel::validation::InvalidInput;
use serde_json::{Value, json};

use super::{RecordTab, back_with_error, counted, record_tab, search_term, success, success_leaving};
use crate::models::{Cargo, CargoBay, Node, Server};
use crate::routes::path;
use crate::services::cargo_definitions::{self, CompiledCargo, DefinitionError};
use crate::services::{cargo_bays, depot};
use crate::support::time::iso8601_opt;

#[laravel::query]
pub struct CargoFilters {
    search: Option<String>,
}

pub async fn index(Query(filters): Query<CargoFilters>) -> laravel::Result<Response> {
    let search = search_term(filters.search.as_ref());

    let cargo = Cargo::query()
        .filter(search.map(|term| {
            Cargo::name.contains(term)
                | Cargo::author.contains(term)
                | Cargo::description.contains(term)
                | Cargo::slug.contains(term)
        }))
        .order_by(Cargo::updated_at.desc())
        .order_by(Cargo::id.desc())
        .paginate(10)
        .await?
        .with_query_string()
        .map(|cargo: Cargo| -> Value { resource(&cargo) });

    Ok(inertia::render(
        "admin/cargo",
        props! {
            cargo => cargo,
            filters => json!({ "search": filters.search.clone().unwrap_or_default() }),
            depot => depot::payload().await?,
            bays => bay_options().await?,
        },
    )
    .into_response())
}

const CARGO_TABS: [&str; 7] = [
    "overview",
    "configuration",
    "variables",
    "install",
    "cargofile",
    "servers",
    "danger",
];

/// A cargo's page: its definition, laid out for editing, and the servers built from it.
pub async fn show(cargo: Cargo, Query(query): Query<RecordTab>) -> laravel::Result<Response> {
    let servers = Server::query()
        .with(Server::user)
        .filter(Server::cargo_id.eq(cargo.id))
        .order_by(Server::id.asc())
        .get()
        .await?;
    let node_ids: Vec<i64> = servers.iter().map(|server| server.node_id).collect();
    let nodes = Node::query().filter(Node::id.is_in(node_ids)).get().await?;
    let servers: Vec<Value> = servers
        .iter()
        .map(|server| {
            json!({
                "id": server.id,
                "name": server.name,
                "status": server.status,
                "docker_image": server.docker_image,
                "owner": { "id": server.user.id, "name": server.user.name },
                "node": nodes.iter().find(|node| node.id == server.node_id).map(|node| node.name.clone()),
            })
        })
        .collect();

    Ok(inertia::render(
        "admin/cargo/show",
        props! {
            cargo => resource(&cargo),
            servers => servers,
            bays => bay_options().await?,
            tab => record_tab(query.tab.as_deref(), &CARGO_TABS),
        },
    )
    .into_response())
}

fn resource(cargo: &Cargo) -> Value {
    let count = |key: &str| match cargo.definition.get(key) {
        Some(Value::Array(items)) => items.len(),
        Some(Value::Object(map)) => map.len(),
        _ => 0,
    };

    json!({
        "author": cargo.author,
        "cargo_bay_id": cargo.cargo_bay_id,
        "cargofile": cargo.cargofile,
        "created_at": iso8601_opt(cargo.created_at.as_ref()),
        "definition": cargo.definition,
        "description": cargo.description,
        "docker_images_count": count("docker_images"),
        "id": cargo.id,
        "name": cargo.name,
        "requires_privileged": cargo.requires_privileged,
        "slug": cargo.slug,
        "source_type": cargo.source_type,
        "updated_at": iso8601_opt(cargo.updated_at.as_ref()),
        "variables_count": count("variables"),
    })
}

/// A definition error as a validation error on `field`.
fn definition_error(field: &str, error: DefinitionError) -> laravel::Error {
    crate::http::handlers::invalid(field, &error.0)
}

/// `validateUniqueness`: the compiled name and slug must be free, apart from `ignore`'s own.
pub async fn ensure_unique(cargo: &CompiledCargo, ignore: Option<i64>) -> laravel::Result<()> {
    let taken = |column: laravel::model::Column<Cargo, String>, value: &str| {
        Cargo::query()
            .filter(column.eq(value.to_owned()))
            .filter(ignore.map(|id| Cargo::id.ne(id)))
            .exists()
    };

    let mut errors = InvalidInput::new();
    if taken(Cargo::name, &cargo.name).await? {
        errors.add("name", "That cargo name is already in use.");
    }
    if taken(Cargo::slug, &cargo.slug).await? {
        errors.add("slug", "A cargo with that slug already exists.");
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.into()) }
}

/// `StoreCargoRequest`.
#[laravel::input]
#[validate(authenticated)]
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

pub async fn store(Valid(input): Valid<StoreCargo>) -> laravel::Result<Redirect> {
    let compiled = cargo_definitions::starter(&input.name, &input.author, input.description.as_deref(), &input.startup)
        .and_then(|definition| cargo_definitions::compile(&definition))
        .map_err(|error| definition_error("name", error))?;
    ensure_unique(&compiled, None).await?;
    compiled.create().await?;

    Ok(success("Cargo created."))
}

/// `ImportCargoRequest`.
#[laravel::input]
#[validate(authenticated)]
pub struct ImportCargo {
    #[validate(required.message("Paste a .cargofile or Pterodactyl egg export to import."))]
    content: String,
}

/// Imports a `.cargofile` or Pterodactyl egg; whatever it says, the cargo isn't privileged.
pub async fn import(Valid(input): Valid<ImportCargo>) -> laravel::Result<Redirect> {
    let compiled =
        cargo_definitions::parse_import(&input.content).map_err(|error| definition_error("content", error))?;
    ensure_unique(&compiled, None).await?;
    compiled.create().await?;

    Ok(success("Cargo imported."))
}

/// `UpdateCargoRequest`.
#[laravel::input]
#[validate(authenticated)]
pub struct UpdateCargo {
    #[validate(required.message("Please provide a cargofile definition."))]
    cargofile: String,
    requires_privileged: Option<bool>,
}

/// Replaces the cargo from its edited cargofile. Only the explicit `requires_privileged` control
/// changes the privileged flag; leaving it out keeps the stored value (25ad9e1).
pub async fn update(mut cargo: Cargo, Valid(input): Valid<UpdateCargo>) -> laravel::Result<Redirect> {
    let compiled =
        cargo_definitions::parse_cargofile(&input.cargofile).map_err(|error| definition_error("cargofile", error))?;
    ensure_unique(&compiled, Some(cargo.id)).await?;
    let requires_privileged = input.requires_privileged.unwrap_or(cargo.requires_privileged);
    compiled.update(&mut cargo, requires_privileged).await?;

    Ok(success("Cargo updated."))
}

pub async fn destroy(cargo: Cargo, request: Request) -> laravel::Result<Redirect> {
    if !delete_unused(&[cargo.id]).await? {
        return Ok(back_with_error(
            "cargo",
            "Cannot delete cargo that is still used by active servers.",
        ));
    }

    Ok(success_leaving(
        &request,
        &path("admin.cargo.show", &[&cargo.id]),
        &path("admin.cargo.index", &[]),
        "Cargo deleted.",
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct BulkDestroyCargo {
    #[validate(required, each(exists(Cargo::id)))]
    ids: Vec<i64>,
}

pub async fn bulk_destroy(Valid(input): Valid<BulkDestroyCargo>) -> laravel::Result<Redirect> {
    let mut ids = input.ids;
    ids.sort_unstable();
    ids.dedup();

    if !delete_unused(&ids).await? {
        return Ok(back_with_error(
            "cargo",
            "Cannot delete cargo that is still used by active servers.",
        ));
    }

    Ok(success(format!("{} deleted.", counted(ids.len(), "cargo", "cargos"))))
}

/// Deletes the cargos in one transaction that locks them, or none of them when one is still
/// used by servers. Returns whether they were deleted.
pub async fn delete_unused(ids: &[i64]) -> laravel::Result<bool> {
    if ids.is_empty() {
        return Ok(true);
    }

    db::transaction(async |_tx| {
        db::default_connection()?
            .table("cargos")
            .filter(col("id").is_in(ids))
            .order_by(col("id").asc())
            .select(["id"])
            .lock_for_update()
            .get::<(i64,)>()
            .await?;

        let in_use = Server::query().filter(Server::cargo_id.is_in(ids)).exists().await?;
        if in_use {
            return Ok(false);
        }

        Cargo::query().filter(Cargo::id.is_in(ids)).delete().await?;

        Ok(true)
    })
    .await
}

/// Installs a depot entry as a cargo, unless a cargo with its slug exists.
pub async fn install_from_depot(Params(key): Params<String>) -> laravel::Result<Redirect> {
    let item = depot::find_or_fail(&key).map_err(|message| crate::http::handlers::invalid("key", &message))?;
    let name = item["name"].as_str().unwrap_or_default();
    let compiled =
        cargo_definitions::compile(&depot::build_definition(item)).map_err(|error| definition_error("key", error))?;

    if Cargo::query()
        .filter(Cargo::slug.eq(compiled.slug.clone()))
        .exists()
        .await?
    {
        return Ok(success(format!("{name} is already installed.")));
    }
    let mut cargo = compiled.create().await?;
    if let Some(bay) = cargo_bays::for_depot_category(&text_of(item, "category")).await? {
        update!(cargo {
            cargo_bay_id: Some(bay.id)
        })
        .await?;
    }

    Ok(success(format!("{name} installed from depot.")))
}

/// Removes a depot entry's cargo, unless servers still use it.
pub async fn remove_from_depot(Params(key): Params<String>) -> laravel::Result<Redirect> {
    let item = depot::find_or_fail(&key).map_err(|message| crate::http::handlers::invalid("key", &message))?;
    let name = item["name"].as_str().unwrap_or_default();

    let Some(cargo) = Cargo::query()
        .with_count(Cargo::servers)
        .filter(Cargo::slug.eq(depot::slug(item)))
        .first()
        .await?
    else {
        return Ok(success(format!("{name} is not installed.")));
    };

    let servers = usize::try_from(cargo.servers.count()).unwrap_or(usize::MAX);
    if servers > 0 {
        return Ok(back_with_error(
            "key",
            format!(
                "{name} is used by {}. Remove them first.",
                counted(servers, "server", "servers")
            ),
        ));
    }
    cargo.delete().await?;

    Ok(success(format!("{name} removed.")))
}

fn text_of(item: &Value, key: &str) -> String {
    item[key].as_str().unwrap_or_default().to_owned()
}

#[laravel::input]
#[validate(authenticated)]
pub struct AssignCargoBay {
    #[validate(exists(CargoBay::id).message("That cargo bay doesn't exist."))]
    cargo_bay_id: Option<i64>,
}

/// Files the cargo under a bay, or takes it out of its bay when `cargo_bay_id` is empty.
pub async fn assign_bay(mut cargo: Cargo, Valid(input): Valid<AssignCargoBay>) -> laravel::Result<Redirect> {
    update!(cargo {
        cargo_bay_id: input.cargo_bay_id
    })
    .await?;

    Ok(success(match input.cargo_bay_id {
        Some(_) => format!("{} moved to its new bay.", cargo.name),
        None => format!("{} removed from its bay.", cargo.name),
    }))
}

/// Every bay, for choosing one.
async fn bay_options() -> laravel::Result<Vec<Value>> {
    Ok(CargoBay::query()
        .order_by(CargoBay::name.asc())
        .get()
        .await?
        .iter()
        .map(|bay| json!({ "id": bay.id, "name": bay.name }))
        .collect())
}
