//! The `user_ssh_keys` table: public keys a user may log in to SFTP with.

use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::User;

#[model(table = "user_ssh_keys")]
pub struct UserSshKey {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    /// `SHA256:` and the unpadded base64 of the key blob's SHA-256, as `ssh-keygen -l` shows it.
    pub fingerprint: String,
    /// The key in OpenSSH form without its comment (`ssh-ed25519 AAAA...`).
    pub public_key: String,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub user: BelongsTo<User>,
}

#[factory(UserSshKey)]
pub struct UserSshKeyFactory;

impl UserSshKeyFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<UserSshKey> {
        let suffix = fake.unique().number(1_i64..=1_000_000);
        create!(UserSshKey {
            user: User::factory(),
            name: format!("Laptop {suffix}"),
            fingerprint: format!("SHA256:fake{suffix}"),
            public_key: format!("ssh-ed25519 fake{suffix}"),
        })
    }
}
