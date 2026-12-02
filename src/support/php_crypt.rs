//! Values that the PHP panel encrypts with `encrypt()`, which serializes before encrypting.
//!
//! Fortify stores `two_factor_secret` and `two_factor_recovery_codes` with `encrypt($value)`, so
//! the plaintext is PHP-serialized: `s:16:"JBSWY3DPEHPK3PXP";`. Values written with
//! `Crypt::encryptString` (the `encrypted` model cast) have no serialization; use
//! [`laravel::crypt::Encrypted`] or `laravel::crypt::encrypt_string` for those.

/// Encrypts `value` as PHP's `encrypt($value)` does for a string.
pub fn encrypt_serialized_string(value: &str) -> laravel::Result<String> {
    laravel::crypt::encrypt_string(&serialize_string(value))
}

/// Decrypts a payload written by PHP's `encrypt($string)` (or [`encrypt_serialized_string`]).
pub fn decrypt_serialized_string(payload: &str) -> laravel::Result<String> {
    let plaintext = laravel::crypt::decrypt_string(payload)?;

    unserialize_string(&plaintext)
        .ok_or_else(|| laravel::Error::msg("the decrypted value isn't a PHP-serialized string"))
}

/// PHP's `serialize()` of a string: its length in bytes, then the bytes.
pub fn serialize_string(value: &str) -> String {
    format!("s:{}:\"{value}\";", value.len())
}

/// PHP's `unserialize()` of a string, or `None` when `serialized` holds anything else.
pub fn unserialize_string(serialized: &str) -> Option<String> {
    let rest = serialized.strip_prefix("s:")?;
    let (length, rest) = rest.split_once(':')?;
    let length: usize = length.parse().ok()?;
    let rest = rest.strip_prefix('"')?;
    let value = rest.get(..length)?;

    (rest.get(length..)? == "\";").then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_like_php() {
        assert_eq!(serialize_string("abc"), r#"s:3:"abc";"#);
        assert_eq!(serialize_string("é"), r#"s:2:"é";"#);
        assert_eq!(serialize_string(""), r#"s:0:"";"#);
    }

    #[test]
    fn unserializes_strings() {
        assert_eq!(unserialize_string(r#"s:3:"abc";"#).as_deref(), Some("abc"));
        assert_eq!(unserialize_string(r#"s:2:"é";"#).as_deref(), Some("é"));
        assert_eq!(unserialize_string(r#"s:5:"a"b"c";"#).as_deref(), Some(r#"a"b"c"#));
        assert_eq!(unserialize_string(r#"s:0:"";"#).as_deref(), Some(""));
    }

    #[test]
    fn rejects_other_values() {
        for value in [
            r#"i:3;"#,
            r#"s:4:"abc";"#,
            r#"s:2:"abc";"#,
            r#"s:3:"abc""#,
            "abc",
            r#"s:x:"abc";"#,
            "",
        ] {
            assert_eq!(unserialize_string(value), None, "{value}");
        }
    }
}
