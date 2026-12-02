//! The `passkeys` table.

use laravel::time::Timestamp;
use laravel::model::{BelongsTo, create, factory, Faker, IntoCreate, model};

use crate::models::User;


#[model(table = "passkeys")]
pub struct Passkey {
    pub id: i64,
    pub credential_id: String,
    pub user_id: i64,
    pub aaguid: Option<String>,
    #[default]
    pub counter: i64,
    pub last_used_at: Option<Timestamp>,
    pub name: String,
    pub public_key: String,
    pub transports: Option<serde_json::Value>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub user: BelongsTo<User>,
}

#[factory(Passkey)]
pub struct PasskeyFactory;

impl PasskeyFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Passkey> {
        let transports = serde_json::json!(["internal"]);
        create!(Passkey {
            user: User::factory(),
            name: format!("Passkey {}", fake.number(100_i64..=999)),
            credential_id: fake.unique().alphanumeric(64),
            public_key: fake.paragraph(),
            transports,
            counter: 0,
        })
    }
}
