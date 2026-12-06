//! The `users` table.

use laravel::auth::{Authenticatable, MustVerifyEmail, RememberToken};
use laravel::hash::PasswordHash;
use laravel::model::{Faker, HasMany, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

use crate::models::{ApiKey, Passkey, Server, ServerUser, UserActivity};

#[model(table = "users")]
#[derive(Authenticatable, MustVerifyEmail)]
pub struct User {
    pub id: i64,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    #[default]
    pub is_admin: bool,
    pub name: String,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub suspended_at: Option<Timestamp>,
    /// When the account last lost its administrator rights.
    pub admin_revoked_at: Option<Timestamp>,
    pub two_factor_confirmed_at: Option<Timestamp>,
    #[serde(skip)]
    pub two_factor_recovery_codes: Option<String>,
    #[serde(skip)]
    pub two_factor_secret: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,

    #[has_many]
    pub activities: HasMany<UserActivity>,
    #[has_many]
    pub passkeys: HasMany<Passkey>,
    #[has_many]
    pub servers: HasMany<Server>,
    #[has_many]
    pub server_users: HasMany<ServerUser>,
    #[has_many]
    pub api_keys: HasMany<ApiKey>,
}

impl User {
    /// An administrator now or before: their email address and password can only be changed by
    /// themselves, from their account settings.
    pub fn has_protected_credentials(&self) -> bool {
        self.is_admin || self.admin_revoked_at.is_some()
    }

    pub fn is_suspended(&self) -> bool {
        self.suspended_at.is_some()
    }

    /// Whether two-factor authentication is on, as the PHP panel's `two_factor_enabled` prop
    /// reports it: a secret is stored, confirmed or not.
    pub fn has_two_factor_secret(&self) -> bool {
        self.two_factor_secret.is_some()
    }

    /// Whether two-factor authentication is set up and confirmed, which the login challenge needs.
    pub fn has_enabled_two_factor(&self) -> bool {
        self.two_factor_secret.is_some() && self.two_factor_confirmed_at.is_some()
    }
}

impl From<&User> for laravel::mail::Address {
    fn from(user: &User) -> Self {
        laravel::mail::Address::new(&user.email).with_name(&user.name)
    }
}

#[factory(User)]
pub struct UserFactory;

impl UserFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<User> {
        create!(User {
            name: fake.name(),
            email: fake.unique().email().to_lowercase(),
            email_verified_at: laravel::now(),
            password: "password",
        })
    }

    pub fn unverified(self) -> Self {
        self.state(|user, _| user.email_verified_at(None::<Timestamp>))
    }

    pub fn admin(self) -> Self {
        self.state(|user, _| user.is_admin(true))
    }

    pub fn suspended(self) -> Self {
        self.state(|user, _| user.suspended_at(laravel::now()))
    }

    /// A confirmed TOTP secret with the recovery code `recovery-code-1`, stored the way PHP's
    /// Fortify stores them.
    pub fn with_two_factor(self) -> Self {
        self.state(|user, _| {
            let secret = crate::support::php_crypt::encrypt_serialized_string("JBSWY3DPEHPK3PXP")
                .expect("the application key encrypts");
            let codes = crate::support::php_crypt::encrypt_serialized_string(r#"["recovery-code-1"]"#)
                .expect("the application key encrypts");
            user.two_factor_secret(secret)
                .two_factor_recovery_codes(codes)
                .two_factor_confirmed_at(laravel::now())
        })
    }
}
