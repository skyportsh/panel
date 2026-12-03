//! `/admin/locations` (`LocationsController`).

use laravel::inertia::{self, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{Rule, Rules, ValidatesRequest};
use serde_json::{Value, json};

use super::{counted, search_term, success};
use crate::models::Location;
use crate::support::time::iso8601_opt;

#[laravel::query]
pub struct LocationFilters {
    search: Option<String>,
}

pub async fn index(Query(filters): Query<LocationFilters>) -> laravel::Result<Response> {
    let search = search_term(filters.search.as_ref());

    let locations = Location::query()
        .with_count(Location::nodes)
        .filter(search.map(|term| Location::name.contains(term) | Location::country.contains(term)))
        .order_by(Location::updated_at.desc())
        .order_by(Location::id.desc())
        .paginate(10)
        .await?
        .with_query_string()
        .map(|location: Location| -> Value {
            json!({
                "id": location.id,
                "name": location.name,
                "country": location.country,
                "nodes_count": location.nodes.count(),
                "created_at": iso8601_opt(location.created_at.as_ref()),
                "updated_at": iso8601_opt(location.updated_at.as_ref()),
            })
        });

    Ok(inertia::render(
        "admin/locations",
        props! {
            locations => locations,
            filters => json!({ "search": filters.search.clone().unwrap_or_default() }),
        },
    )
    .into_response())
}

#[laravel::input(fills = Location)]
#[validate(authenticated)]
pub struct StoreLocation {
    #[validate(
        required.message("Please enter a location name."),
        max_length(255),
        unique(Location::name).message("That location name is already in use.")
    )]
    name: String,
    #[validate(required.message("Please choose a country."), max_length(255))]
    country: String,
}

pub async fn store(Valid(input): Valid<StoreLocation>) -> laravel::Result<Redirect> {
    create!(Location { ..input }).await?;

    Ok(success("Location created."))
}

#[laravel::input(fills = Location)]
pub struct UpdateLocation {
    #[validate(required.message("Please enter a location name."), max_length(255))]
    name: String,
    #[validate(required.message("Please choose a country."), max_length(255))]
    country: String,
}

impl ValidatesRequest for UpdateLocation {
    async fn authorize(request: &Request) -> laravel::Result<bool> {
        request.authenticated().await
    }

    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let location: Location = request.model("location").await?;

        Ok(rules.field(
            "name",
            [Rule::unique(Location::name)
                .ignore(location.id)
                .message("That location name is already in use.")],
        ))
    }
}

pub async fn update(mut location: Location, Valid(input): Valid<UpdateLocation>) -> laravel::Result<Redirect> {
    update!(location { ..input }).await?;

    Ok(success("Location updated."))
}

/// Deletes the location; its nodes go with it (the foreign key cascades, as in PHP).
pub async fn destroy(location: Location) -> laravel::Result<Redirect> {
    location.delete().await?;

    Ok(success("Location deleted."))
}

#[laravel::input]
#[validate(authenticated)]
pub struct BulkDestroyLocations {
    #[validate(required, each(exists(Location::id)))]
    ids: Vec<i64>,
}

pub async fn bulk_destroy(Valid(input): Valid<BulkDestroyLocations>) -> laravel::Result<Redirect> {
    let count = input.ids.len();
    Location::query()
        .filter(Location::id.is_in(&input.ids))
        .delete()
        .await?;

    Ok(success(format!("{} deleted.", counted(count, "location", "locations"))))
}
