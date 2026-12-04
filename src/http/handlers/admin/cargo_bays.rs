//! `/admin/cargo-bays`: groups of cargo, Skyport's name for Pterodactyl's nests.

use laravel::inertia::{self, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{Rule, Rules, ValidatesRequest};
use serde_json::{Value, json};

use super::{RecordTab, back_with_error, record_tab, search_term, success, success_leaving};
use crate::models::{Cargo, CargoBay, Server};
use crate::routes::path;
use crate::support::time::iso8601_opt;

const BAY_TABS: [&str; 4] = ["overview", "settings", "cargo", "danger"];

#[laravel::query]
pub struct CargoBayFilters {
    search: Option<String>,
}

fn resource(bay: &CargoBay, cargo_count: usize) -> Value {
    json!({
        "id": bay.id,
        "name": bay.name,
        "description": bay.description,
        "depot_category": bay.depot_category,
        "cargo_count": cargo_count,
        "created_at": iso8601_opt(bay.created_at.as_ref()),
        "updated_at": iso8601_opt(bay.updated_at.as_ref()),
    })
}

pub async fn index(Query(filters): Query<CargoBayFilters>) -> laravel::Result<Response> {
    let search = search_term(filters.search.as_ref());

    let bays = CargoBay::query()
        .with_count(CargoBay::cargos)
        .filter(search.map(|term| CargoBay::name.contains(term) | CargoBay::description.contains(term)))
        .order_by(CargoBay::name.asc())
        .paginate(10)
        .await?
        .with_query_string()
        .map(|bay: CargoBay| -> Value { resource(&bay, usize::try_from(bay.cargos.count()).unwrap_or_default()) });
    let unfiled = Cargo::query().filter(Cargo::cargo_bay_id.is_null()).count().await?;

    Ok(inertia::render(
        "admin/cargo-bays",
        props! {
            bays => bays,
            unfiled => unfiled,
            filters => json!({ "search": filters.search.clone().unwrap_or_default() }),
        },
    )
    .into_response())
}

/// A bay's page: its details, the cargo in it, and the cargo that could be moved into it.
pub async fn show(bay: CargoBay, Query(query): Query<RecordTab>) -> laravel::Result<Response> {
    let cargos = Cargo::query()
        .with(Cargo::cargo_bay)
        .order_by(Cargo::name.asc())
        .get()
        .await?;
    let ids: Vec<i64> = cargos.iter().map(|cargo| cargo.id).collect();
    let servers = Server::query().filter(Server::cargo_id.is_in(ids)).get().await?;
    let row = |cargo: &Cargo| {
        json!({
            "id": cargo.id,
            "name": cargo.name,
            "author": cargo.author,
            "servers_count": servers.iter().filter(|server| server.cargo_id == cargo.id).count(),
            "bay": cargo.cargo_bay.as_ref().map(|bay| bay.name.clone()),
        })
    };
    let (inside, outside): (Vec<&Cargo>, Vec<&Cargo>) =
        cargos.iter().partition(|cargo| cargo.cargo_bay_id == Some(bay.id));

    Ok(inertia::render(
        "admin/cargo-bays/show",
        props! {
            bay => resource(&bay, inside.len()),
            cargo => inside.into_iter().map(row).collect::<Vec<_>>(),
            available => outside.into_iter().map(row).collect::<Vec<_>>(),
            tab => record_tab(query.tab.as_deref(), &BAY_TABS),
        },
    )
    .into_response())
}

#[laravel::input(fills = CargoBay)]
#[validate(authenticated)]
pub struct StoreCargoBay {
    #[validate(
        required.message("Please enter a name for the bay."),
        max_length(255),
        unique(CargoBay::name).message("Another bay already has that name.")
    )]
    name: String,
    #[validate(max_length(1000))]
    description: Option<String>,
}

pub async fn store(Valid(input): Valid<StoreCargoBay>) -> laravel::Result<Redirect> {
    let bay = create!(CargoBay { ..input }).await?;

    Ok(Redirect::to(path("admin.cargo-bays.show", &[&bay.id])).with("success", "Cargo bay created."))
}

#[laravel::input(fills = CargoBay)]
pub struct UpdateCargoBay {
    #[validate(required.message("Please enter a name for the bay."), max_length(255))]
    name: String,
    #[validate(max_length(1000))]
    description: Option<String>,
}

impl ValidatesRequest for UpdateCargoBay {
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        request.authenticated().await
    }

    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let bay: CargoBay = request.model("cargo_bay").await?;

        Ok(rules.field(
            "name",
            [Rule::unique(CargoBay::name)
                .ignore(bay.id)
                .message("Another bay already has that name.")],
        ))
    }
}

pub async fn update(mut bay: CargoBay, Valid(input): Valid<UpdateCargoBay>) -> laravel::Result<Redirect> {
    update!(bay { ..input }).await?;

    Ok(success("Cargo bay updated."))
}

/// Deletes the bay once it's empty.
pub async fn destroy(bay: CargoBay, request: Request) -> laravel::Result<Redirect> {
    let holds = Cargo::query().filter(Cargo::cargo_bay_id.eq(bay.id)).count().await?;
    if holds > 0 {
        return Ok(back_with_error(
            "cargo_bay",
            "This bay still holds cargo. Move it to another bay or remove it first.",
        ));
    }
    CargoBay::query().filter(CargoBay::id.eq(bay.id)).delete().await?;

    Ok(success_leaving(
        &request,
        &path("admin.cargo-bays.show", &[&bay.id]),
        &path("admin.cargo-bays.index", &[]),
        "Cargo bay deleted.",
    ))
}
