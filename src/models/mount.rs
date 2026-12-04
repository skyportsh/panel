//! The `mounts` table: host directories admins bind into servers' containers.

use laravel::model::{BelongsToMany, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::Server;

#[model(table = "mounts")]
pub struct Mount {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    /// The path on the node. skyportd only mounts it when it sits inside one of the node's
    /// `docker.allowed_mounts` directories.
    pub source: String,
    /// The path inside the container.
    pub target: String,
    #[default]
    pub read_only: bool,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to_many]
    pub servers: BelongsToMany<Server>,
}

#[factory(Mount)]
pub struct MountFactory;

impl MountFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Mount> {
        let suffix = fake.unique().number(1_i64..=1_000_000);
        create!(Mount {
            name: format!("Shared {suffix}"),
            source: format!("/srv/skyport/shared/{suffix}"),
            target: format!("/mnt/shared-{suffix}"),
        })
    }
}
