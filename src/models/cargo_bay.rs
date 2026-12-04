//! The `cargo_bays` table: groups of cargo, Skyport's name for Pterodactyl's nests.

use laravel::model::{Faker, HasMany, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::Cargo;

#[model(table = "cargo_bays")]
pub struct CargoBay {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    /// The depot category this bay collects, so cargo installed from it lands here.
    pub depot_category: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[has_many]
    pub cargos: HasMany<Cargo>,
}

#[factory(CargoBay)]
pub struct CargoBayFactory;

impl CargoBayFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<CargoBay> {
        create!(CargoBay {
            name: format!("{} {}", fake.word(), fake.unique().number(1_i64..=1_000_000)),
        })
    }
}
