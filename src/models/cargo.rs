//! The `cargos` table.

use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::{CargoBay, Server};

#[model(table = "cargos")]
pub struct Cargo {
    pub id: i64,
    pub author: String,
    pub cargofile: String,
    /// The bay the cargo is filed under, if any.
    pub cargo_bay_id: Option<i64>,
    pub config_files: Option<String>,
    pub config_logs: Option<String>,
    pub config_startup: Option<String>,
    pub config_stop: Option<String>,
    pub definition: serde_json::Value,
    /// The depot entry the cargo was installed from, if any.
    pub depot_key: Option<String>,
    /// The version of that entry the cargo has.
    pub depot_version: Option<i64>,
    pub description: Option<String>,
    pub docker_images: Option<serde_json::Value>,
    pub features: Option<serde_json::Value>,
    pub file_denylist: Option<serde_json::Value>,
    pub file_hidden_list: Option<serde_json::Value>,
    pub install_container: Option<String>,
    pub install_entrypoint: Option<String>,
    pub install_script: Option<String>,
    pub name: String,
    #[default]
    pub requires_privileged: bool,
    pub slug: String,
    #[default]
    pub source_type: String,
    pub startup_command: Option<String>,
    pub variables: Option<serde_json::Value>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[has_many]
    pub servers: HasMany<Server>,
    #[belongs_to]
    pub cargo_bay: BelongsTo<Option<CargoBay>>,
}

#[factory(Cargo)]
pub struct CargoFactory;

impl CargoFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Cargo> {
        let name = format!("{} {}", fake.unique().word(), fake.word());
        let slug = laravel::str::Str::slug(name.as_str());
        let definition = serde_json::json!({ "name": name, "startup": "./start.sh" });
        create!(Cargo {
            name,
            slug,
            author: fake.email(),
            description: fake.sentence(),
            cargofile: "",
            definition,
        })
    }
}
