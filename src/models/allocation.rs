//! The `allocations` table.

use laravel::time::Timestamp;
use laravel::model::{BelongsTo, create, factory, Faker, HasOne, IntoCreate, model};

use crate::models::{Node, Server};


#[model(table = "allocations")]
pub struct Allocation {
    pub id: i64,
    pub node_id: i64,
    pub server_id: Option<i64>,
    #[default]
    pub bind_ip: String,
    pub ip_alias: Option<String>,
    pub port: i64,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub node: BelongsTo<Node>,
    /// The server whose primary allocation this is (`servers.allocation_id`), as in PHP.
    #[has_one]
    pub server: HasOne<Option<Server>>,
    /// The server this allocation is assigned to (`allocations.server_id`).
    #[belongs_to(foreign_key = "server_id")]
    pub assigned_server: BelongsTo<Option<Server>>,
}

#[factory(Allocation)]
pub struct AllocationFactory;

impl AllocationFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Allocation> {
        create!(Allocation {
            node: Node::factory(),
            bind_ip: "0.0.0.0",
            port: fake.unique().number(25565_i64..=40000),
            ip_alias: fake.url(),
        })
    }
}
