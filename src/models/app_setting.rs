//! The `app_settings` table.

use laravel::time::Timestamp;
use laravel::model::{create, factory, Faker, IntoCreate, model};


#[model(table = "app_settings")]
pub struct AppSetting {
    pub id: i64,
    pub key: String,
    pub value: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[factory(AppSetting)]
pub struct AppSettingFactory;

impl AppSettingFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<AppSetting> {
        create!(AppSetting {
            key: fake.unique().slug(),
            value: fake.words(2),
        })
    }
}
