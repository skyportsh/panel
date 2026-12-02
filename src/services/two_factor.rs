//! TOTP two-factor authentication compatible with Laravel Fortify: the same encrypted
//! `users.two_factor_secret` and `two_factor_recovery_codes` columns, 16-character base32 secrets,
//! 6-digit SHA-1 codes over 30 seconds with one step of drift either way, and
//! `xxxxxxxxxx-xxxxxxxxxx` recovery codes.

use hmac::{Hmac, Mac};
use laravel::cache;
use laravel::db;
use laravel::time::ToSpan;
use qrcode::QrCode;
use qrcode::render::svg;
use rand::Rng;
use sha1::Sha1;

use crate::models::User;
use crate::support::php_crypt;
use crate::support::random;

const SECRET_LENGTH: usize = 16;
const PERIOD: i64 = 30;
/// How many 30-second steps either side of now a code may come from (Fortify's `window`).
const WINDOW: i64 = 1;
const RECOVERY_CODES: usize = 8;

pub fn generate_secret() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut rng = rand::thread_rng();
    (0..SECRET_LENGTH)
        .map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char)
        .collect()
}

pub fn generate_recovery_code() -> String {
    format!("{}-{}", random::alphanumeric(10), random::alphanumeric(10))
}

/// The code for a 30-second step.
pub fn code_at(secret: &str, step: i64) -> Option<String> {
    let key = data_encoding::BASE32_NOPAD
        .decode(secret.trim_end_matches('=').to_ascii_uppercase().as_bytes())
        .ok()?;
    let mut mac = Hmac::<Sha1>::new_from_slice(&key).ok()?;
    mac.update(&step.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = usize::from(digest[19] & 0x0f);
    let binary = (u32::from(digest[offset]) & 0x7f) << 24
        | u32::from(digest[offset + 1]) << 16
        | u32::from(digest[offset + 2]) << 8
        | u32::from(digest[offset + 3]);

    Some(format!("{:06}", binary % 1_000_000))
}

/// The 30-second step a code verifies at, if it is valid around `now` (Unix seconds).
pub fn verify_at(secret: &str, code: &str, now: i64) -> Option<i64> {
    let code = code.trim();
    if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let current = now.div_euclid(PERIOD);

    (current - WINDOW..=current + WINDOW).find(|step| {
        code_at(secret, *step).is_some_and(|expected| crate::support::hashing::hash_equals(&expected, code))
    })
}

/// Verifies a code and remembers it for the window, so the same code can't be used twice (as
/// Fortify's provider caches `fortify.2fa_codes.*`).
pub async fn verify(secret: &str, code: &str) -> laravel::Result<bool> {
    let now = laravel::now().timestamp().as_second();
    let Some(step) = verify_at(secret, code, now) else {
        return Ok(false);
    };

    let key = format!(
        "fortify.2fa_codes.{}",
        crate::support::hashing::sha256_hex(format!("{secret}|{code}").as_bytes())
    );
    let last: Option<i64> = cache::get(&key).await?;
    if last.is_some_and(|last| last >= step) {
        return Ok(false);
    }
    cache::put(&key, step, (PERIOD * (2 * WINDOW + 1)).seconds()).await?;

    Ok(true)
}

pub fn decrypt_secret(user: &User) -> Option<String> {
    user.two_factor_secret
        .as_deref()
        .and_then(|secret| php_crypt::decrypt_serialized_string(secret).ok())
}

pub fn recovery_codes(user: &User) -> Vec<String> {
    user.two_factor_recovery_codes
        .as_deref()
        .and_then(|codes| php_crypt::decrypt_serialized_string(codes).ok())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

fn encrypt_codes(codes: &[String]) -> laravel::Result<String> {
    php_crypt::encrypt_serialized_string(&serde_json::to_string(codes)?)
}

/// Fortify's `EnableTwoFactorAuthentication`: a new unconfirmed secret and recovery codes, unless
/// the user already has a secret and `force` is false.
pub async fn enable(user: &User, force: bool) -> laravel::Result<()> {
    if user.two_factor_secret.is_some() && !force {
        return Ok(());
    }
    let secret = php_crypt::encrypt_serialized_string(&generate_secret())?;
    let codes = encrypt_codes(
        &(0..RECOVERY_CODES)
            .map(|_| generate_recovery_code())
            .collect::<Vec<_>>(),
    )?;
    let id = user.id;
    db::query!(
        "update users set two_factor_secret = {secret}, two_factor_recovery_codes = {codes}, two_factor_confirmed_at = null where id = {id}"
    )
    .update()
    .await?;

    Ok(())
}

pub async fn confirm(user: &User) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let id = user.id;
    db::query!("update users set two_factor_confirmed_at = {now} where id = {id}")
        .update()
        .await?;
    Ok(())
}

pub async fn disable(user: &User) -> laravel::Result<()> {
    let id = user.id;
    db::query!(
        "update users set two_factor_secret = null, two_factor_recovery_codes = null, two_factor_confirmed_at = null where id = {id}"
    )
    .update()
    .await?;
    Ok(())
}

pub async fn regenerate_recovery_codes(user: &User) -> laravel::Result<()> {
    let codes = encrypt_codes(
        &(0..RECOVERY_CODES)
            .map(|_| generate_recovery_code())
            .collect::<Vec<_>>(),
    )?;
    let id = user.id;
    db::query!("update users set two_factor_recovery_codes = {codes} where id = {id}")
        .update()
        .await?;
    Ok(())
}

/// Swaps a used recovery code for a new one, as Fortify's `replaceRecoveryCode` does.
pub async fn replace_recovery_code(user: &User, used: &str) -> laravel::Result<()> {
    let codes: Vec<String> = recovery_codes(user)
        .into_iter()
        .map(|code| if code == used { generate_recovery_code() } else { code })
        .collect();
    let codes = encrypt_codes(&codes)?;
    let id = user.id;
    db::query!("update users set two_factor_recovery_codes = {codes} where id = {id}")
        .update()
        .await?;
    Ok(())
}

/// The valid recovery code among the user's codes.
pub fn matching_recovery_code(user: &User, given: &str) -> Option<String> {
    recovery_codes(user)
        .into_iter()
        .find(|code| crate::support::hashing::hash_equals(code, given.trim()))
}

pub fn otpauth_url(app_name: &str, email: &str, secret: &str) -> String {
    let encode =
        |value: &str| percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC).to_string();
    format!(
        "otpauth://totp/{}:{}?secret={secret}&issuer={}&algorithm=SHA1&digits=6&period=30",
        encode(app_name),
        encode(email),
        encode(app_name)
    )
}

/// The QR code SVG the security page shows while setting up two-factor authentication.
pub fn qr_code_svg(url: &str) -> laravel::Result<String> {
    let code = QrCode::new(url.as_bytes()).map_err(|error| laravel::Error::msg(error.to_string()))?;
    Ok(code
        .render::<svg::Color<'_>>()
        .min_dimensions(192, 192)
        .dark_color(svg::Color("#2D3748"))
        .light_color(svg::Color("#FFFFFF"))
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238's SHA-1 test vector, truncated to six digits.
    #[test]
    fn matches_rfc_6238() {
        let secret = data_encoding::BASE32_NOPAD.encode(b"12345678901234567890");
        assert_eq!(code_at(&secret, 59 / 30).as_deref(), Some("287082"));
        assert_eq!(code_at(&secret, 1_111_111_109 / 30).as_deref(), Some("081804"));
    }

    #[test]
    fn verifies_within_one_step_of_drift() {
        let secret = "JBSWY3DPEHPK3PXP";
        let now = 1_700_000_000;
        let code = code_at(secret, now / 30).unwrap();
        assert_eq!(verify_at(secret, &code, now), Some(now / 30));
        assert!(verify_at(secret, &code, now + 30).is_some());
        assert!(verify_at(secret, &code, now + 90).is_none());
        assert!(verify_at(secret, "12345", now).is_none());
        assert!(verify_at(secret, "abcdef", now).is_none());
    }

    #[test]
    fn generates_fortify_shaped_values() {
        let secret = generate_secret();
        assert_eq!(secret.len(), 16);
        assert!(data_encoding::BASE32_NOPAD.decode(secret.as_bytes()).is_ok());
        let code = generate_recovery_code();
        assert_eq!(code.len(), 21);
        assert_eq!(code.as_bytes()[10], b'-');
        assert!(
            qr_code_svg(&otpauth_url("Skyport", "a@b.c", &secret))
                .unwrap()
                .contains("<svg")
        );
    }
}
