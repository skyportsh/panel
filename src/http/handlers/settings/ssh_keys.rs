//! `/settings/ssh-keys`: public keys the user can log in to SFTP with instead of a password.

use laravel::auth::Authenticated;
use laravel::model::create;
use laravel::prelude::*;
use laravel::routing::Params;
use serde_json::{Value, json};

use crate::http::handlers::invalid;
use crate::models::{User, UserSshKey};
use crate::services::ssh_keys;
use crate::support::time::iso8601_opt;

/// Most keys one account may hold.
pub const MAX_KEYS: u64 = 25;

/// The keys the security page lists.
pub async fn list(user_id: i64) -> laravel::Result<Vec<Value>> {
    Ok(UserSshKey::query()
        .filter(UserSshKey::user_id.eq(user_id))
        .order_by(UserSshKey::created_at.desc())
        .get()
        .await?
        .into_iter()
        .map(|key| {
            json!({
                "id": key.id,
                "name": key.name,
                "fingerprint": key.fingerprint,
                "algorithm": key.public_key.split(' ').next().unwrap_or_default(),
                "created_at": iso8601_opt(key.created_at.as_ref()),
            })
        })
        .collect())
}

#[laravel::input]
#[validate(authenticated)]
pub struct StoreSshKey {
    #[validate(required.message("Give the key a name."), max_length(255))]
    name: String,
    #[validate(required.message("Paste the public key."), max_length(16384))]
    public_key: String,
}

pub async fn store(user: Authenticated<User>, Valid(input): Valid<StoreSshKey>) -> laravel::Result<Redirect> {
    let key = ssh_keys::parse(&input.public_key).map_err(|message| invalid("public_key", message))?;
    let existing = UserSshKey::query()
        .filter(UserSshKey::user_id.eq(user.id))
        .get()
        .await?;
    if existing.iter().any(|stored| stored.fingerprint == key.fingerprint) {
        return Err(invalid("public_key", "This key is already on your account."));
    }
    if existing.len() as u64 >= MAX_KEYS {
        return Err(invalid(
            "public_key",
            &format!("An account can hold at most {MAX_KEYS} SSH keys."),
        ));
    }

    create!(UserSshKey {
        user_id: user.id,
        name: input.name.trim(),
        fingerprint: key.fingerprint,
        public_key: key.openssh,
    })
    .await?;

    Ok(Redirect::back().with("success", "SSH key added."))
}

pub async fn destroy(user: Authenticated<User>, Params(id): Params<i64>) -> laravel::Result<Redirect> {
    let deleted = UserSshKey::query()
        .filter(UserSshKey::id.eq(id) & UserSshKey::user_id.eq(user.id))
        .delete()
        .await?;
    if deleted == 0 {
        laravel::abort!(404);
    }

    Ok(Redirect::back().with("success", "SSH key removed."))
}
