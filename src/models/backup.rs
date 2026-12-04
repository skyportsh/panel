//! The `backups` table.

use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::Server;

#[model(table = "backups")]
pub struct Backup {
    pub id: i64,
    pub server_id: i64,
    pub checksum: Option<String>,
    pub completed_at: Option<Timestamp>,
    /// Where the archive is: `local` (on the node) or `s3`.
    #[default]
    pub disk: String,
    /// The S3 multipart upload in progress, while the node uploads the archive.
    pub upload_id: Option<String>,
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
