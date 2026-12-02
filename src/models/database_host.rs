//! The `database_hosts` table.

use laravel::crypt::Encrypted;
use laravel::time::Timestamp;
use laravel::model::{BelongsTo, create, factory, Faker, HasMany, IntoCreate, model};

use crate::models::{Node, ServerDatabase};


#[model(table = "database_hosts")]
pub struct DatabaseHost {
    pub id: i64,
    pub node_id: Option<i64>,
    pub host: String,
    pub max_databases: Option<i64>,
    pub name: String,
    #[serde(skip)]
    pub password: Encrypted<String>,
    #[default]
    pub port: i64,
    pub username: String,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub node: BelongsTo<Option<Node>>,
    #[has_many]
    pub databases: HasMany<ServerDatabase>,
}

#[factory(DatabaseHost)]
pub struct DatabaseHostFactory;

impl DatabaseHostFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<DatabaseHost> {
        create!(DatabaseHost {
            name: format!("{} {}", fake.unique().word(), fake.word()),
            host: "127.0.0.1",
            port: 3306,
            username: "skyport_admin",
            password: fake.alphanumeric(24),
        })
    }
}
