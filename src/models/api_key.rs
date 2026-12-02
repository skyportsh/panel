//! The `api_keys` table.

use laravel::time::Timestamp;
use laravel::model::{BelongsTo, create, factory, Faker, HasMany, IntoCreate, model};

use crate::models::User;


#[model(table = "api_keys")]
pub struct ApiKey {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub user_id: i64,
    pub allowed_ips: Option<serde_json::Value>,
    pub allowed_servers: Option<serde_json::Value>,
    pub expires_at: Option<Timestamp>,
    pub identifier: String,
    pub last_used_at: Option<Timestamp>,
    pub last_used_ip: Option<String>,
    pub name: String,
    pub permissions: serde_json::Value,
    pub rate_limit: Option<i64>,
    pub revoked_at: Option<Timestamp>,
    #[serde(skip)]
    pub token_hash: String,
    pub r#type: String,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub user: BelongsTo<User>,
    #[belongs_to(foreign_key = "parent_id")]
    pub parent: BelongsTo<Option<ApiKey>>,
    #[has_many(foreign_key = "parent_id")]
    pub children: HasMany<ApiKey>,
}

#[factory(ApiKey)]
pub struct ApiKeyFactory;

impl ApiKeyFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<ApiKey> {
        let identifier = fake.alphanumeric(ApiKey::IDENTIFIER_LENGTH);
        let secret = fake.alphanumeric(ApiKey::SECRET_LENGTH);
        let permissions = serde_json::json!(["*"]);
        create!(ApiKey {
            user: User::factory(),
            r#type: ApiKey::TYPE_CLIENT,
            identifier,
            token_hash: crate::support::hashing::sha256_hex(secret.as_bytes()),
            name: fake.words(3),
            permissions,
        })
    }
}

impl ApiKey {
    pub const TYPE_CLIENT: &'static str = "client";
    pub const TYPE_APPLICATION: &'static str = "application";
    pub const PREFIX_CLIENT: &'static str = "skp_c_";
    pub const PREFIX_APPLICATION: &'static str = "skp_a_";
    pub const IDENTIFIER_LENGTH: usize = 16;
    pub const SECRET_LENGTH: usize = 48;
}

impl ApiKeyFactory {
    pub fn application(self) -> Self {
        self.state(|key, _| key.r#type(ApiKey::TYPE_APPLICATION))
    }

    pub fn revoked(self) -> Self {
        self.state(|key, _| key.revoked_at(laravel::now()))
    }

    pub fn expired(self) -> Self {
        self.state(|key, _| key.expires_at(laravel::now() - laravel::time::ToSpan::days(1)))
    }

    /// Stores the hash of `secret`, so a test can authenticate with it.
    pub fn with_secret(self, secret: impl Into<String>) -> Self {
        let hash = crate::support::hashing::sha256_hex(secret.into().as_bytes());
        self.state(move |key, _| key.token_hash(&hash))
    }
}
