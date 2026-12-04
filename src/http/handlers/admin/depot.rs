//! `/admin/depot` (`DepotController`): the depot catalog, updates for cargo installed from it, the
//! images' build history, and the history of installs and updates.

use laravel::auth::Authenticated;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::{Value, json};

use super::{RecordTab, back_with_error, counted, record_tab, success};
use crate::http::handlers::invalid;
use crate::models::{Cargo, DepotUpdate, User};
use crate::services::app_settings;
use crate::services::depot::{self, Catalog, Install, Refresh, Update};
use crate::support::time::iso8601_opt;

/// The tabs of the depot page.
const DEPOT_TABS: [&str; 4] = ["catalog", "updates", "images", "history"];
/// History rows the page shows.
const HISTORY_LIMIT: u64 = 100;

/// `GET /admin/depot`.
pub async fn index(Query(query): Query<RecordTab>) -> laravel::Result<Response> {
    let catalog = Catalog::current().await?;
    let entries = depot::entries(&catalog).await?;
    let images = images(&catalog, &entries);
    let history = history().await?;

    Ok(inertia::render(
        "admin/depot",
        props! {
            source => depot::source_payload(&catalog).await?,
            categories => catalog.categories(),
            items => entries,
            images => images,
            history => history,
            tab => record_tab(query.tab.as_deref(), &DEPOT_TABS),
        },
    )
    .into_response())
}

/// The images with their build history, and the entries that use each.
fn images(catalog: &Catalog, entries: &[Value]) -> Vec<Value> {
    catalog
        .images()
        .iter()
        .map(|image| {
            let reference = image["image"].as_str().unwrap_or_default();
            let used_by: Vec<Value> = entries
                .iter()
                .filter(|entry| {
                    entry["docker_images"]
                        .as_object()
                        .is_some_and(|images| images.values().any(|value| value == reference))
                })
                .map(|entry| json!({ "key": entry["key"], "name": entry["name"] }))
                .collect();
            json!({
                "id": image["id"],
                "image": reference,
                "platforms": image["platforms"],
                "builds": image["builds"],
                "used_by": used_by,
            })
        })
        .collect()
}

async fn history() -> laravel::Result<Vec<Value>> {
    let updates = DepotUpdate::query()
        .with(DepotUpdate::user)
        .order_by(DepotUpdate::id.desc())
        .limit(HISTORY_LIMIT)
        .get()
        .await?;

    Ok(updates
        .iter()
        .map(|update| {
            json!({
                "id": update.id,
                "cargo_id": update.cargo_id,
                "cargo_name": update.cargo_name,
                "depot_key": update.depot_key,
                "action": update.action,
                "from_version": update.from_version,
                "to_version": update.to_version,
                "changes": update.changes,
                "user": update.user.as_ref().map(|user: &User| json!({ "id": user.id, "name": user.name })),
                "created_at": iso8601_opt(update.created_at.as_ref()),
            })
        })
        .collect())
}

/// `POST /admin/depot/refresh`: fetches the index now.
pub async fn refresh() -> laravel::Result<Redirect> {
    Ok(match depot::refresh().await? {
        Ok(Refresh::Updated) => success("Fetched the latest depot index."),
        Ok(Refresh::Unchanged) => success("The depot index has not changed."),
        Err(message) => back_with_error("index_url", message),
    })
}

#[laravel::input]
#[validate(authenticated)]
pub struct DepotSettings {
    #[validate(
        url.message("Enter the full https:// URL of the depot index."),
        max_length(2048)
    )]
    index_url: Option<String>,
}

/// `PATCH /admin/depot/settings`: where the index is fetched from (empty for the default).
pub async fn update_settings(Valid(input): Valid<DepotSettings>) -> laravel::Result<Redirect> {
    let url = input.index_url.unwrap_or_default().trim().to_owned();
    if !url.is_empty() && !url.starts_with("https://") {
        return Err(invalid("index_url", "The depot index must be served over https://."));
    }
    app_settings::put(app_settings::DEPOT_INDEX_URL_KEY, url).await?;

    Ok(success("Depot settings updated."))
}

/// `POST /admin/depot/{key}/install`: installs an entry as a cargo, unless a cargo with its slug
/// exists.
pub async fn install(user: Authenticated<User>, Params(key): Params<String>) -> laravel::Result<Redirect> {
    let catalog = Catalog::current().await?;
    let item = catalog.find_or_fail(&key).map_err(|message| invalid("key", &message))?;
    let name = item["name"].as_str().unwrap_or_default().to_owned();

    match depot::install(&catalog, item, Some(user.id)).await? {
        Ok(Install::Installed(_)) => Ok(success(format!("{name} installed from depot."))),
        Ok(Install::AlreadyInstalled(_)) => Ok(success(format!("{name} is already installed."))),
        Err(error) => Err(invalid("key", &error.0)),
    }
}

/// `DELETE /admin/depot/{key}`: removes an entry's cargo, unless servers still use it.
pub async fn destroy(Params(key): Params<String>) -> laravel::Result<Redirect> {
    let catalog = Catalog::current().await?;
    let item = catalog.find_or_fail(&key).map_err(|message| invalid("key", &message))?;
    let name = item["name"].as_str().unwrap_or_default();

    let Some(cargo) = Cargo::query()
        .with_count(Cargo::servers)
        .filter(Cargo::depot_key.eq(key.clone()) | Cargo::slug.eq(depot::slug(item)))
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

/// `POST /admin/depot/cargo/{cargo}/update`: brings one cargo up to its entry's latest version.
pub async fn update(user: Authenticated<User>, mut cargo: Cargo) -> laravel::Result<Redirect> {
    let catalog = Catalog::current().await?;
    let name = cargo.name.clone();

    Ok(match depot::update_cargo(&catalog, &mut cargo, Some(user.id)).await? {
        Ok(Update::Updated { to, .. }) => success(format!("{name} updated to version {to}.")),
        Ok(Update::UpToDate) => success(format!("{name} is up to date.")),
        Ok(Update::NotInDepot) => back_with_error("cargo", format!("{name} was not installed from the depot.")),
        Err(error) => back_with_error("cargo", format!("{name} could not be updated: {}", error.0)),
    })
}

/// `POST /admin/depot/update-all`: updates every cargo that has an update.
pub async fn update_all(user: Authenticated<User>) -> laravel::Result<Redirect> {
    let catalog = Catalog::current().await?;
    let mut updated = 0;
    let mut failed = Vec::new();
    for mut cargo in depot::outdated(&catalog).await? {
        match depot::update_cargo(&catalog, &mut cargo, Some(user.id)).await? {
            Ok(Update::Updated { .. }) => updated += 1,
            Ok(_) => {}
            Err(_) => failed.push(cargo.name.clone()),
        }
    }

    if !failed.is_empty() {
        return Ok(back_with_error(
            "cargo",
            format!("Could not update {}.", failed.join(", ")),
        ));
    }
    Ok(success(if updated == 0 {
        "Every depot cargo is up to date.".to_owned()
    } else {
        format!("Updated {}.", counted(updated, "cargo", "cargo"))
    }))
}
