//! Password hashes and digests compatible with the PHP panel.
//!
//! The PHP panel hashes with `HASH_DRIVER=argon2id` by default (its `CompatibleArgon2IdHasher`
//! also accepts bcrypt and argon2i), so an existing database can hold `$argon2id$`, `$argon2i$`,
//! and `$2y$` hashes. The framework only verifies bcrypt, so login and the current-password
//! rule go through [`verify_password`]. New hashes are bcrypt (`laravel::hash`), which the PHP
//! panel also accepts, so a database can move back.

use argon2::{Argon2, PasswordHash, PasswordVerifier};
use sha2::{Digest, Sha256};

/// Whether `password` matches a bcrypt, argon2id, or argon2i `hash`. The check runs on the
/// blocking pool.
pub async fn verify_password(password: &str, hash: &str) -> bool {
    if hash.starts_with("$argon2") {
        let (password, hash) = (password.to_owned(), hash.to_owned());
        return tokio::task::spawn_blocking(move || verify_argon2(&password, &hash))
            .await
            .unwrap_or(false);
    }

    laravel::hash::check(password, hash).await
}

fn verify_argon2(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|parsed| Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok())
}

/// The lowercase hex SHA-256 of `bytes`, as PHP's `hash('sha256', ...)`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Compares two strings in constant time, as PHP's `hash_equals`.
pub fn hash_equals(known: &str, user: &str) -> bool {
    use subtle::ConstantTimeEq;

    known.len() == user.len() && bool::from(known.as_bytes().ct_eq(user.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Hashes of "password" made by PHP 8.4: password_hash('password', PASSWORD_BCRYPT) and
    // password_hash('password', PASSWORD_ARGON2ID) / PASSWORD_ARGON2I.
    const BCRYPT: &str = "$2y$04$PhuGStrzwfLZKujUMKb1Ze..ZATxammYqC3wEMFeOtqnRh0GJfpE.";
    const ARGON2ID: &str =
        "$argon2id$v=19$m=65536,t=4,p=1$Q2NxbmxPc1J6UUpkTElBYw$34ZfEltvG8LDDE27nUAezGptuKzAuLOj7cbq5X1kIo8";
    const ARGON2I: &str =
        "$argon2i$v=19$m=65536,t=4,p=1$dG9jdXV5SzhHVksuM2cxOQ$staDRhVSbboYtyy3uWXrhp0H3pp1hhJCbFKYUUlCErs";

    #[tokio::test]
    async fn verifies_php_bcrypt_hashes() {
        assert!(verify_password("password", BCRYPT).await);
        assert!(!verify_password("Password", BCRYPT).await);
    }

    #[tokio::test]
    async fn verifies_php_argon2_hashes() {
        assert!(verify_password("password", ARGON2ID).await);
        assert!(!verify_password("wrong", ARGON2ID).await);
        assert!(verify_password("password", ARGON2I).await);
        assert!(!verify_password("wrong", ARGON2I).await);
    }

    #[tokio::test]
    async fn rejects_unknown_formats() {
        assert!(!verify_password("password", "password").await);
        assert!(!verify_password("password", "").await);
        assert!(!verify_password("password", "$argon2id$garbage").await);
    }

    #[test]
    fn sha256_matches_php() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hash_equals_compares_exactly() {
        assert!(hash_equals("abc", "abc"));
        assert!(!hash_equals("abc", "abd"));
        assert!(!hash_equals("abc", "ab"));
    }
}
