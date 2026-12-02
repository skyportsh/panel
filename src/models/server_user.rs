//! The `server_users` table.

use laravel::time::Timestamp;
use laravel::model::{BelongsTo, create, factory, Faker, IntoCreate, model};

use crate::models::{Server, User};


#[model(table = "server_users")]
pub struct ServerUser {
    pub id: i64,
    pub server_id: i64,
    pub user_id: Option<i64>,
    pub email: String,
    pub permissions: serde_json::Value,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub server: BelongsTo<Server>,
    #[belongs_to]
    pub user: BelongsTo<Option<User>>,
}

#[factory(ServerUser)]
pub struct ServerUserFactory;

impl ServerUserFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<ServerUser> {
        // PHP copies the user's email; use `ServerUserFactory::for_user` to keep them in step.
        let permissions = serde_json::json!([]);
        create!(ServerUser {
            server: Server::factory(),
            user: User::factory(),
            email: fake.unique().email().to_lowercase(),
            permissions,
        })
    }
}
