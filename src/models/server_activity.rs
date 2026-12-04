//! The `server_activities` table: what people did on a server, from the panel, the API, the
//! console and SFTP.

use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::{Server, User};

#[model(table = "server_activities")]
pub struct ServerActivity {
    pub id: i64,
    pub server_id: i64,
    pub user_id: Option<i64>,
    /// `server:power.start`, `server:sftp.write`, `client.servers.files.write`, ...
    pub event: String,
    pub ip: Option<String>,
    pub properties: Option<serde_json::Value>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub server: BelongsTo<Server>,
    #[belongs_to]
    pub user: BelongsTo<Option<User>>,
}

#[factory(ServerActivity)]
pub struct ServerActivityFactory;

impl ServerActivityFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<ServerActivity> {
        create!(ServerActivity {
            server: Server::factory(),
            event: "server:console.command",
        })
    }
}
