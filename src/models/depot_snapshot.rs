//! The `depot_snapshots` table: the latest depot index the panel fetched (the newest row wins).

use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

#[model(table = "depot_snapshots")]
pub struct DepotSnapshot {
    pub id: i64,
    /// The index JSON as fetched.
    pub body: String,
    /// The depot commit the index was built from.
    pub commit: Option<String>,
    pub generated_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[factory(DepotSnapshot)]
pub struct DepotSnapshotFactory;

impl DepotSnapshotFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<DepotSnapshot> {
        create!(DepotSnapshot {
            body: r#"{"schema":1,"items":[],"categories":[],"images":[]}"#,
        })
    }
}
