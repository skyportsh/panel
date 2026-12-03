//! The Application API's locations (the PHP panel's `Api\V1\Application\LocationController`).

use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{Rule, Rules, ValidatesRequest};
use serde_json::json;

use super::resource;
use super::resources::location_attributes;
use super::support::{collection_response, empty_response, paginate_query, query_filled};
use crate::http::handlers::admin::locations::delete_unused;
use crate::http::handlers::invalid;
use crate::models::{Location, Node};
use crate::services::api_key_authentication::ApiAuth;

/// `GET /api/v1/application/locations`: by ID with their node counts, filtered by `?search=`
/// (name or country).
pub async fn index(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let mut query = Location::query()
        .with_count(Location::nodes)
        .order_by(Location::id.asc());
    if let Some(search) = query_filled(&request, "search") {
        query = query.filter(Location::name.contains(&search) | Location::country.contains(&search));
    }

    let page = paginate_query(query, &request).await?;
    Ok(collection_response(
        page,
        "location",
        |location| location_attributes(location, Some(location.nodes.count())),
        None,
    ))
}

/// `StoreLocationRequest`.
#[laravel::input]
#[validate(anyone)]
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

/// `POST /api/v1/application/locations`.
pub async fn store(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: StoreLocation = request.validate().await?;
    let location = create!(Location {
        name: input.name,
        country: input.country,
    })
    .await?;

    Ok(resource(
        "location",
        location_attributes(&location, None),
        StatusCode::CREATED,
        None,
    ))
}

/// `GET /api/v1/application/locations/{location}`, with its node count.
pub async fn show(_auth: ApiAuth, location: Location) -> laravel::Result<Response> {
    let nodes = Node::query().filter(Node::location_id.eq(location.id)).count().await?;

    Ok(resource(
        "location",
        location_attributes(&location, Some(nodes)),
        StatusCode::OK,
        None,
    ))
}

/// `UpdateLocationRequest`: the location's own name isn't a clash.
#[laravel::input]
pub struct UpdateLocation {
    #[validate(required.message("Please enter a location name."), max_length(255))]
    name: String,
    #[validate(required.message("Please choose a country."), max_length(255))]
    country: String,
}

impl ValidatesRequest for UpdateLocation {
    async fn authorize(_request: &Request) -> laravel::Result<bool> {
        Ok(true)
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

/// `PATCH /api/v1/application/locations/{location}`.
pub async fn update(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let mut location: Location = request.model("location").await?;
    let input: UpdateLocation = request.validate().await?;
    update!(location {
        name: input.name,
        country: input.country
    })
    .await?;
    let fresh = Location::find_or_fail(location.id).await?;

    Ok(resource(
        "location",
        location_attributes(&fresh, None),
        StatusCode::OK,
        None,
    ))
}

/// `DELETE /api/v1/application/locations/{location}`: refused while any of its nodes has
/// active servers or transfers.
pub async fn destroy(_auth: ApiAuth, location: Location) -> laravel::Result<Response> {
    if !delete_unused(&[location.id]).await? {
        return Err(invalid(
            "location",
            "Cannot delete a location that still has nodes with active servers or transfers.",
        ));
    }

    Ok(empty_response())
}

/// `ids` of `bulkDestroy`.
#[laravel::input]
#[validate(anyone)]
pub struct BulkDestroyLocations {
    #[validate(required, min_items(1), max_items(100), each(required, exists(Location::id)))]
    ids: Vec<i64>,
}

/// `DELETE /api/v1/application/locations/bulk`.
pub async fn bulk_destroy(_auth: ApiAuth, request: Request) -> laravel::Result<Response> {
    let input: BulkDestroyLocations = request.validate().await?;
    let mut ids = input.ids;
    ids.sort_unstable();
    ids.dedup();
    if !delete_unused(&ids).await? {
        return Err(invalid(
            "location",
            "Cannot delete locations that still have nodes with active servers or transfers.",
        ));
    }

    Ok(resource(
        "bulk_location_deletion",
        json!({ "deleted_count": ids.len() }),
        StatusCode::OK,
        None,
    ))
}
