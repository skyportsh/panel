//! The `workflows` table.

use laravel::time::Timestamp;
use laravel::model::{BelongsTo, create, factory, Faker, IntoCreate, model};

use crate::models::Server;


#[model(table = "workflows")]
pub struct Workflow {
    pub id: i64,
    pub server_id: i64,
    pub edges: serde_json::Value,
    #[default]
    pub enabled: bool,
    pub name: String,
    pub nodes: serde_json::Value,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub server: BelongsTo<Server>,
}

#[factory(Workflow)]
pub struct WorkflowFactory;

impl WorkflowFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Workflow> {
        let nodes = serde_json::json!([]);
        let edges = serde_json::json!([]);
        create!(Workflow {
            server: Server::factory(),
            name: fake.words(2),
            enabled: true,
            nodes,
            edges,
        })
    }
}
