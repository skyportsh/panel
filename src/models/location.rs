//! The `locations` table.

use laravel::time::Timestamp;
use laravel::model::{create, factory, Faker, HasMany, IntoCreate, model};

use crate::models::Node;


#[model(table = "locations")]
pub struct Location {
    pub id: i64,
    pub country: String,
    pub name: String,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[has_many]
    pub nodes: HasMany<Node>,
}

#[factory(Location)]
pub struct LocationFactory;

impl LocationFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Location> {
        create!(Location {
            name: format!("{} {}", fake.city(), fake.unique().number(1_i64..=1_000_000)),
            country: fake.country_code(),
        })
    }
}
