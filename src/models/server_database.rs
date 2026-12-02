//! The `server_databases` table.

use laravel::crypt::Encrypted;
use laravel::time::Timestamp;
use laravel::model::{BelongsTo, create, factory, Faker, IntoCreate, model};

use crate::models::{DatabaseHost, Server};


#[model(table = "server_databases")]
pub struct ServerDatabase {
    pub id: i64,
    pub database_host_id: i64,
    pub server_id: i64,
    pub database: String,
    pub name: String,
    #[serde(skip)]
    pub password: Encrypted<String>,
    #[default]
    pub remote: String,
    pub username: String,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub server: BelongsTo<Server>,
    #[belongs_to(foreign_key = "database_host_id")]
    pub host: BelongsTo<DatabaseHost>,
}

#[factory(ServerDatabase)]
pub struct ServerDatabaseFactory;

impl ServerDatabaseFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<ServerDatabase> {
        let suffix = fake.alphanumeric(10).to_lowercase();
        create!(ServerDatabase {
            server: Server::factory(),
            host: DatabaseHost::factory(),
            database: format!("s1_{suffix}"),
            name: suffix,
            username: format!("u1_{}", fake.alphanumeric(10).to_lowercase()),
            remote: "%",
            password: fake.alphanumeric(24),
        })
    }
}
