//! The `servers` table.

use laravel::model::{BelongsTo, BelongsToMany, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::{
    Allocation, Backup, Cargo, FirewallRule, Interconnect, Node, ServerDatabase, ServerTransfer, ServerUser, User,
    Workflow,
};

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
    /// The CPUs the container may use, in `--cpuset-cpus` form (`0-3,6`). `None` allows all.
    pub cpu_pinning: Option<String>,
    /// Block IO weight, 10 to 1000.
    #[default]
    pub io_weight: i64,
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
    /// Whether skyportd skips the cargo's install script for this server.
    #[default]
    pub skip_install_script: bool,
    /// When an admin suspended the server; its users can't reach it meanwhile.
    pub suspended_at: Option<Timestamp>,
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
    #[has_many]
    pub events: HasMany<crate::models::ServerEvent>,
    #[belongs_to_many]
    pub interconnects: BelongsToMany<Interconnect>,
    #[belongs_to_many]
    pub mounts: BelongsToMany<crate::models::Mount>,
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

/// What a locked server page shows while the server moves to another node.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TransferLockState {
    pub status: String,
    pub progress: i64,
}

impl Server {
    pub fn is_transferring(&self) -> bool {
        self.status == "transferring"
    }

    pub fn is_suspended(&self) -> bool {
        self.suspended_at.is_some()
    }

    /// The newest active transfer.
    pub async fn active_transfer(&self) -> laravel::Result<Option<crate::models::ServerTransfer>> {
        use crate::models::ServerTransfer;

        ServerTransfer::query()
            .filter(
                ServerTransfer::server_id.eq(self.id) & ServerTransfer::status.is_in(ServerTransfer::ACTIVE_STATUSES),
            )
            .order_by(ServerTransfer::created_at.desc())
            .order_by(ServerTransfer::id.desc())
            .first()
            .await
    }

    /// The `serverTransfer` shared prop: `None` unless the server is transferring.
    pub async fn transfer_lock_state(&self) -> laravel::Result<Option<TransferLockState>> {
        if !self.is_transferring() {
            return Ok(None);
        }
        let transfer = self.active_transfer().await?;

        Ok(Some(TransferLockState {
            status: transfer
                .as_ref()
                .map_or_else(|| "archiving".to_owned(), |transfer| transfer.status.clone()),
            progress: transfer.and_then(|transfer| transfer.progress).unwrap_or(0),
        }))
    }
}
