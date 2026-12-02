//! The authentication routes Laravel Fortify gave the PHP panel, with the panel's own
//! customisations (suspension, argon2 hashes, session revocation).

pub mod confirm_password;
pub mod login;
pub mod passkeys;
pub mod password_reset;
pub mod register;
pub mod two_factor;
pub mod verification;

/// Fortify's `fortify.home`.
pub const HOME: &str = "/home";
