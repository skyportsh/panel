//! The `servers` table.

use laravel::time::Timestamp;
use laravel::model::{BelongsTo, BelongsToMany, create, factory, Faker, HasMany, IntoCreate, model};

use crate::models::{Allocation, Backup, Cargo, FirewallRule, Interconnect, Node, ServerDatabase, ServerTransfer, ServerUser, User, Workflow};


#[model(table = "servers")]
pub struct Server {
    pub id: i64,
    pub allocation_id: Option<i64>,
    pub cargo_id: i64,
    pub node_id: i64,
    pub user_id: i64,
    pub allocation_limit: Option<i64>,
    #[default]
    pub backup_limit: i64,
    #[default]
    pub cpu_limit: i64,
    #[default]
    pub database_limit: i64,
    pub disk_mib: i64,
    pub docker_image: Option<String>,
    pub docker_image_override: Option<String>,
    pub last_error: Option<String>,
    pub memory_mib: i64,
    pub name: String,
    pub startup_command_override: Option<String>,
    #[default]
    pub status: String,
    pub variables: Option<serde_json::Value>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub user: BelongsTo<User>,
    #[belongs_to]
    pub node: BelongsTo<Node>,
    #[belongs_to]
    pub cargo: BelongsTo<Cargo>,
    #[belongs_to]
    pub allocation: BelongsTo<Option<Allocation>>,
    #[has_many]
    pub allocations: HasMany<Allocation>,
    #[has_many]
    pub firewall_rules: HasMany<FirewallRule>,
    #[has_many]
    pub backups: HasMany<Backup>,
    #[has_many]
    pub databases: HasMany<ServerDatabase>,
    #[has_many]
    pub workflows: HasMany<Workflow>,
    #[has_many]
    pub server_users: HasMany<ServerUser>,
    #[has_many]
    pub transfers: HasMany<ServerTransfer>,
    #[belongs_to_many]
    pub interconnects: BelongsToMany<Interconnect>,
}

#[factory(Server)]
pub struct ServerFactory;

impl ServerFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Server> {
        create!(Server {
            user: User::factory(),
            node: Node::factory(),
            cargo: Cargo::factory(),
            name: format!("{} {}", fake.unique().word(), fake.word()),
            memory_mib: *fake.pick(&[1024_i64, 2048, 4096, 8192]),
            cpu_limit: *fake.pick(&[100_i64, 200, 400]),
            disk_mib: *fake.pick(&[5120_i64, 10240, 20480]),
            database_limit: 0,
            status: "pending",
        })
    }
}
