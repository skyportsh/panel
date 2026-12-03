//! The `nodes` table.

use laravel::model::{BelongsTo, Faker, HasMany, HasOne, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::{Allocation, DatabaseHost, Location, NodeCredential, Server};

#[model(table = "nodes")]
pub struct Node {
    pub id: i64,
    pub location_id: i64,
    #[default]
    pub daemon_port: i64,
    pub daemon_uuid: Option<String>,
    pub daemon_version: Option<String>,
    pub enrolled_at: Option<Timestamp>,
    pub fqdn: String,
    pub last_seen_at: Option<Timestamp>,
    pub name: String,
    #[default]
    pub sftp_port: i64,
    #[default]
    pub status: String,
    pub system_info: Option<serde_json::Value>,
    #[default]
    pub use_ssl: bool,
    pub description: Option<String>,
    /// The memory servers may be given, in MiB; 0 is unlimited.
    #[default]
    pub memory_mib: i64,
    /// How far past `memory_mib` servers may go, in percent.
    #[default]
    pub memory_overallocate: i64,
    /// The disk servers may be given, in MiB; 0 is unlimited.
    #[default]
    pub disk_mib: i64,
    /// How far past `disk_mib` servers may go, in percent.
    #[default]
    pub disk_overallocate: i64,
    /// Whether the node takes no new servers or transfers and its servers are closed to users.
    #[default]
    pub maintenance_mode: bool,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub location: BelongsTo<Location>,
    #[has_one]
    pub credential: HasOne<Option<NodeCredential>>,
    #[has_many]
    pub servers: HasMany<Server>,
    #[has_many]
    pub allocations: HasMany<Allocation>,
    #[has_many]
    pub database_hosts: HasMany<DatabaseHost>,
}

#[factory(Node)]
pub struct NodeFactory;

impl NodeFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Node> {
        create!(Node {
            location: Location::factory(),
            name: format!("{} Node {}", fake.city(), fake.unique().number(1_i64..=1_000_000)),
            fqdn: fake
                .unique()
                .url()
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .trim_end_matches('/')
                .to_owned(),
            daemon_port: 2800,
            sftp_port: 3128,
            use_ssl: fake.boolean(50),
        })
    }
}
