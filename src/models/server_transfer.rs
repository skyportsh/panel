//! The `server_transfers` table.

use laravel::time::Timestamp;
use laravel::model::{BelongsTo, create, factory, Faker, IntoCreate, model};

use crate::models::{Allocation, Node, Server};


#[model(table = "server_transfers")]
pub struct ServerTransfer {
    pub id: i64,
    pub server_id: i64,
    pub source_node_id: i64,
    pub target_allocation_id: i64,
    pub target_node_id: i64,
    pub archive_sha256: Option<String>,
    pub archive_size_bytes: Option<i64>,
    pub bytes_done: Option<i64>,
    pub bytes_per_second: Option<i64>,
    pub bytes_total: Option<i64>,
    pub error: Option<String>,
    pub progress: Option<i64>,
    pub source_cleaned_at: Option<Timestamp>,
    #[default]
    pub source_cleanup_attempts: i64,
    pub source_cleanup_error: Option<String>,
    pub source_cleanup_outcome: Option<String>,
    #[default]
    pub status: String,
    pub target_prepared_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub server: BelongsTo<Server>,
    #[belongs_to(foreign_key = "source_node_id")]
    pub source_node: BelongsTo<Node>,
    #[belongs_to(foreign_key = "target_node_id")]
    pub target_node: BelongsTo<Node>,
    #[belongs_to(foreign_key = "target_allocation_id")]
    pub target_allocation: BelongsTo<Allocation>,
}

#[factory(ServerTransfer)]
pub struct ServerTransferFactory;

impl ServerTransferFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<ServerTransfer> {
        create!(ServerTransfer {
            server: Server::factory(),
            source_node: Node::factory(),
            target_node: Node::factory(),
            target_allocation: Allocation::factory(),
            status: "archiving",
        })
    }
}
