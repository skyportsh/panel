//! The `backups` table.

use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::model::{BelongsTo, create, factory, Faker, IntoCreate, model};

use crate::models::Server;


#[model(table = "backups")]
pub struct Backup {
    pub id: i64,
    pub server_id: i64,
    pub checksum: Option<String>,
    pub completed_at: Option<Timestamp>,
    pub error: Option<String>,
    pub name: String,
    #[default]
    pub size_bytes: i64,
    #[default]
    pub status: String,
    pub uuid: Uuid,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub server: BelongsTo<Server>,
}

#[factory(Backup)]
pub struct BackupFactory;

impl BackupFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Backup> {
        create!(Backup {
            server: Server::factory(),
            name: fake.words(3),
            uuid: fake.uuid(),
            size_bytes: fake.number(1024_i64..=1024 * 1024 * 500),
            status: "completed",
            completed_at: laravel::now(),
        })
    }
}
