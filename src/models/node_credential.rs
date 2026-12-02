//! The `node_credentials` table.

use laravel::crypt::Encrypted;
use laravel::time::Timestamp;
use laravel::model::{BelongsTo, create, factory, Faker, IntoCreate, model};

use crate::models::Node;


#[model(table = "node_credentials")]
pub struct NodeCredential {
    pub id: i64,
    pub node_id: i64,
    #[serde(skip)]
    pub daemon_callback_token: Option<Encrypted<String>>,
    #[serde(skip)]
    pub daemon_secret_hash: Option<String>,
    pub daemon_secret_issued_at: Option<Timestamp>,
    pub enrollment_expires_at: Option<Timestamp>,
    #[serde(skip)]
    pub enrollment_token_hash: Option<String>,
    pub enrollment_used_at: Option<Timestamp>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub node: BelongsTo<Node>,
}

#[factory(NodeCredential)]
pub struct NodeCredentialFactory;

impl NodeCredentialFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<NodeCredential> {
        create!(NodeCredential { node: Node::factory() })
    }
}
