//! The `server_events` table: a server's lifecycle history.

use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::{Server, User};

#[model(table = "server_events")]
pub struct ServerEvent {
    pub id: i64,
    pub server_id: i64,
    /// Who caused it; `None` for what skyportd reported.
    pub user_id: Option<i64>,
    /// One of the `server_events::KIND_*` constants.
    pub kind: String,
    pub message: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub server: BelongsTo<Server>,
    #[belongs_to]
    pub user: BelongsTo<Option<User>>,
}

#[factory(ServerEvent)]
pub struct ServerEventFactory;

impl ServerEventFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<ServerEvent> {
        create!(ServerEvent {
            server: Server::factory(),
            kind: "created",
        })
    }
}
