//! The `depot_updates` table: each depot entry an admin installed or updated, with the changelog
//! it brought.

use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::{Cargo, User};

#[model(table = "depot_updates")]
pub struct DepotUpdate {
    pub id: i64,
    /// `None` once the cargo is deleted; `cargo_name` keeps what it was called.
    pub cargo_id: Option<i64>,
    pub user_id: Option<i64>,
    pub cargo_name: String,
    pub depot_key: String,
    /// `installed` or `updated`.
    pub action: String,
    pub from_version: Option<i64>,
    pub to_version: i64,
    /// The changelog entries between the two versions, newest first.
    pub changes: serde_json::Value,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub cargo: BelongsTo<Option<Cargo>>,
    #[belongs_to]
    pub user: BelongsTo<Option<User>>,
}

#[factory(DepotUpdate)]
pub struct DepotUpdateFactory;

impl DepotUpdateFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<DepotUpdate> {
        create!(DepotUpdate {
            cargo_name: "Minecraft: Vanilla",
            depot_key: "minecraft-vanilla",
            action: "installed",
            to_version: 1,
            changes: serde_json::json!([]),
        })
    }
}
