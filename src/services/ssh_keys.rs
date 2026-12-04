//! SSH public keys users add to log in to SFTP with: parsing the OpenSSH form, and fingerprints
//! as `ssh-keygen -l` prints them.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use sha2::{Digest, Sha256};

/// Key types skyportd's SSH server accepts.
pub const ALGORITHMS: [&str; 6] = [
    "ssh-ed25519",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "ssh-rsa",
    "sk-ssh-ed25519@openssh.com",
];
/// RSA keys shorter than this are refused.
pub const MIN_RSA_BITS: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicKey {
    pub algorithm: String,
    /// `algorithm base64`, without the comment.
    pub openssh: String,
    /// `SHA256:...`
    pub fingerprint: String,
    pub comment: Option<String>,
}

/// Parses one public key in OpenSSH form (`ssh-ed25519 AAAA... comment`).
pub fn parse(input: &str) -> Result<PublicKey, &'static str> {
    let mut fields = input.split_whitespace();
    let (Some(algorithm), Some(encoded)) = (fields.next(), fields.next()) else {
        return Err("Paste a public key in OpenSSH form, such as the contents of ~/.ssh/id_ed25519.pub.");
    };
    let comment = fields.collect::<Vec<_>>().join(" ");
    if algorithm.contains("PRIVATE") || input.contains("PRIVATE KEY") {
        return Err("That is a private key. Paste the public key (the .pub file) instead.");
    }
    if !ALGORITHMS.contains(&algorithm) {
        return Err("That key type isn't supported. Use an Ed25519, ECDSA or RSA (2048 bits or more) key.");
    }
    let blob = STANDARD.decode(encoded).map_err(|_| "The key isn't valid base64.")?;

    let mut reader = Reader(&blob);
    if reader.string()? != algorithm.as_bytes() {
        return Err("The key's contents don't match its type.");
    }
    match algorithm {
        "ssh-ed25519" => {
            if reader.string()?.len() != 32 {
                return Err("The Ed25519 key is malformed.");
            }
        }
        "sk-ssh-ed25519@openssh.com" => {
            if reader.string()?.len() != 32 {
                return Err("The security key is malformed.");
            }
            reader.string()?;
        }
        "ssh-rsa" => {
            reader.string()?;
            let modulus = reader.string()?;
            if rsa_bits(modulus) < MIN_RSA_BITS {
                return Err("RSA keys must be at least 2048 bits.");
            }
        }
        _ => {
            let curve = reader.string()?;
            if !algorithm.ends_with(std::str::from_utf8(curve).unwrap_or_default()) {
                return Err("The ECDSA key's curve doesn't match its type.");
            }
            reader.string()?;
        }
    }
    if !reader.0.is_empty() {
        return Err("The key has trailing data.");
    }

    Ok(PublicKey {
        algorithm: algorithm.to_owned(),
        openssh: format!("{algorithm} {}", STANDARD.encode(&blob)),
        fingerprint: format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&blob))),
        comment: Some(comment).filter(|comment| !comment.is_empty()),
    })
}

/// The bit length of an SSH `mpint`.
fn rsa_bits(modulus: &[u8]) -> usize {
    let trimmed: &[u8] = {
        let start = modulus.iter().position(|byte| *byte != 0).unwrap_or(modulus.len());
        &modulus[start..]
    };
    trimmed
        .first()
        .map_or(0, |first| trimmed.len() * 8 - first.leading_zeros() as usize)
}

/// Reads SSH wire-format strings (a big-endian `u32` length, then the bytes).
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn string(&mut self) -> Result<&'a [u8], &'static str> {
        const MALFORMED: &str = "The key is malformed.";
        if self.0.len() < 4 {
            return Err(MALFORMED);
        }
        let length = u32::from_be_bytes([self.0[0], self.0[1], self.0[2], self.0[3]]) as usize;
        let rest = &self.0[4..];
        if rest.len() < length {
            return Err(MALFORMED);
        }
        let (value, rest) = rest.split_at(length);
        self.0 = rest;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED25519: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGtxbAxQGkzZ+H4IhH2GAPOb6WOZ2C8yyESwDiZFCCrA alice@laptop";

    fn wire(parts: &[&[u8]]) -> String {
        let mut blob = Vec::new();
        for part in parts {
            blob.extend_from_slice(&(part.len() as u32).to_be_bytes());
            blob.extend_from_slice(part);
        }
        STANDARD.encode(blob)
    }

    #[test]
    fn ed25519_keys_parse_with_their_fingerprint() {
        let key = parse(ED25519).unwrap();
        assert_eq!(key.algorithm, "ssh-ed25519");
        assert_eq!(key.comment.as_deref(), Some("alice@laptop"));
        assert_eq!(
            key.openssh,
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGtxbAxQGkzZ+H4IhH2GAPOb6WOZ2C8yyESwDiZFCCrA"
        );
        let blob = STANDARD
            .decode("AAAAC3NzaC1lZDI1NTE5AAAAIGtxbAxQGkzZ+H4IhH2GAPOb6WOZ2C8yyESwDiZFCCrA")
            .unwrap();
        assert_eq!(
            key.fingerprint,
            format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&blob)))
        );
        assert_eq!(
            parse(&format!("  {}  ", key.openssh)).unwrap().fingerprint,
            key.fingerprint
        );
    }

    #[test]
    fn short_rsa_keys_and_mismatched_types_are_refused() {
        let mut small = vec![0u8];
        small.extend(vec![0xffu8; 128]);
        let rsa1024 = format!("ssh-rsa {}", wire(&[b"ssh-rsa", &[1, 0, 1], &small]));
        assert_eq!(parse(&rsa1024).unwrap_err(), "RSA keys must be at least 2048 bits.");

        let mut big = vec![0u8];
        big.extend(vec![0xffu8; 256]);
        let rsa2048 = format!("ssh-rsa {}", wire(&[b"ssh-rsa", &[1, 0, 1], &big]));
        assert!(parse(&rsa2048).is_ok());

        let lying = format!("ssh-rsa {}", wire(&[b"ssh-ed25519", &[7; 32]]));
        assert_eq!(parse(&lying).unwrap_err(), "The key's contents don't match its type.");
        let curve = format!(
            "ecdsa-sha2-nistp256 {}",
            wire(&[b"ecdsa-sha2-nistp256", b"nistp384", &[4; 97]])
        );
        assert!(parse(&curve).is_err());
        let ecdsa = format!(
            "ecdsa-sha2-nistp256 {}",
            wire(&[b"ecdsa-sha2-nistp256", b"nistp256", &[4; 65]])
        );
        assert!(parse(&ecdsa).is_ok());
    }

    #[test]
    fn garbage_and_private_keys_are_refused() {
        for input in [
            "",
            "ssh-ed25519",
            "ssh-dss AAAAB3NzaC1kc3M=",
            "ssh-ed25519 !!!notbase64",
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            &format!("ssh-ed25519 {}", wire(&[b"ssh-ed25519", &[7; 31]])),
            &format!("ssh-ed25519 {}", wire(&[b"ssh-ed25519", &[7; 32], b"extra"])),
        ] {
            assert!(parse(input).is_err(), "{input}");
        }
    }
}
