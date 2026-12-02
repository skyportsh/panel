//! Random strings in the formats the PHP panel generates.

use rand::Rng;
use rand::distributions::Alphanumeric;

/// A random alphanumeric string, as Laravel's `Str::random($length)`.
pub fn alphanumeric(length: usize) -> String {
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(length)
        .map(char::from)
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn alphanumeric_has_the_requested_length_and_alphabet() {
        let value = super::alphanumeric(40);
        assert_eq!(value.len(), 40);
        assert!(value.chars().all(|c| c.is_ascii_alphanumeric()));
        assert_ne!(value, super::alphanumeric(40));
    }
}
