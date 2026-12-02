//! The `interconnects` table.

use laravel::time::Timestamp;
use laravel::model::{BelongsTo, BelongsToMany, create, factory, Faker, IntoCreate, model};

use crate::models::{Node, Server, User};


#[model(table = "interconnects")]
pub struct Interconnect {
    pub id: i64,
    pub node_id: i64,
    pub user_id: i64,
    pub name: String,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub user: BelongsTo<User>,
    #[belongs_to]
    pub node: BelongsTo<Node>,
    #[belongs_to_many]
    pub servers: BelongsToMany<Server>,
}

#[factory(Interconnect)]
pub struct InterconnectFactory;

impl InterconnectFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Interconnect> {
        create!(Interconnect {
            user: User::factory(),
            node: Node::factory(),
            name: fake.unique().word(),
        })
    }
}
