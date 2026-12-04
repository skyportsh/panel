//! Cargo bays: groups of cargo (Pterodactyl's nests). Cargo installed from the depot is filed
//! under the bay for its depot category, which is created the first time it's needed.

use laravel::model::create;
use serde_json::Value;

use crate::models::CargoBay;

/// The bay that collects the depot category `key`, created from `category` (its label and
/// description) when there is none yet.
pub async fn for_depot_category(key: &str, category: &Value) -> laravel::Result<Option<CargoBay>> {
    if let Some(bay) = CargoBay::first_where(CargoBay::depot_category.eq(key.to_owned())).await? {
        return Ok(Some(bay));
    }

    let label = category["label"].as_str().unwrap_or(key);
    let taken = CargoBay::query()
        .filter(CargoBay::name.eq(label.to_owned()))
        .exists()
        .await?;
    let name = if taken {
        format!("{label} (depot)")
    } else {
        label.to_owned()
    };
    let description = category["description"].as_str().map(str::to_owned);

    Ok(Some(
        create!(CargoBay {
            name: name,
            description: description,
            depot_category: Some(key.to_owned()),
        })
        .await?,
    ))
}
