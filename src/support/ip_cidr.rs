//! IP address and CIDR range checks of the PHP panel's `App\Rules\ValidIpOrCidr`: which entries an
//! API key's IP allowlist may hold, and whether one allowlist stays inside another.

use std::net::IpAddr;

/// Whether `value` is an IPv4 or IPv6 address, or a CIDR range such as `203.0.113.0/24`: at most
/// 49 characters, no whitespace, and a prefix of `0` to `32` (IPv4) or `0` to `128` (IPv6) written
/// without leading zeros.
pub fn is_valid(value: &str) -> bool {
    parse(value).is_some()
}

/// Whether every entry of `child` falls within at least one entry of `parent`. An empty `parent`
/// contains only an empty `child`, and an empty `child` is never contained in a non-empty
/// `parent` (an empty allowlist admits no address, which is not narrower than any address).
pub fn is_list_contained(child: &[String], parent: &[String]) -> bool {
    if parent.is_empty() {
        return child.is_empty();
    }
    if child.is_empty() {
        return false;
    }

    child
        .iter()
        .all(|child| parent.iter().any(|parent| cidr_contains(parent, child)))
}

/// Whether the range `child` lies inside the range `parent`; a plain address is a full-length
/// range. Invalid entries and mixed address families are never contained.
pub fn cidr_contains(parent: &str, child: &str) -> bool {
    let (Some(parent), Some(child)) = (parse(parent), parse(child)) else {
        return false;
    };
    if parent.bits != child.bits || child.prefix < parent.prefix {
        return false;
    }

    let mask = if parent.prefix == 0 {
        0
    } else {
        u128::MAX << (128 - parent.prefix)
    };
    parent.address & mask == child.address & mask
}

/// An address or range, with the address left-aligned in 128 bits so both families compare alike.
struct Range {
    address: u128,
    prefix: u32,
    bits: u32,
}

fn parse(value: &str) -> Option<Range> {
    if value.is_empty() || value.len() > 49 || value.chars().any(char::is_whitespace) {
        return None;
    }

    let (address, prefix) = match value.split_once('/') {
        None => (value, None),
        Some((address, prefix)) => {
            let digits_ok = prefix == "0"
                || (!prefix.is_empty()
                    && prefix.len() <= 3
                    && !prefix.starts_with('0')
                    && prefix.bytes().all(|byte| byte.is_ascii_digit()));
            if !digits_ok {
                return None;
            }
            (address, Some(prefix.parse::<u32>().ok()?))
        }
    };

    let (address, bits) = match address.parse::<IpAddr>().ok()? {
        IpAddr::V4(ip) => (u128::from(u32::from(ip)) << 96, 32),
        IpAddr::V6(ip) => (u128::from(ip), 128),
    };
    let prefix = prefix.unwrap_or(bits);
    if prefix > bits {
        return None;
    }

    // Left-aligned, an IPv4 prefix covers the same leading bits of the 128.
    Some(Range { address, prefix, bits })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn validates_addresses_and_ranges_like_php() {
        for valid in [
            "203.0.113.9",
            "203.0.113.0/24",
            "0.0.0.0/0",
            "2001:db8::/32",
            "::1",
            "10.0.0.0/32",
        ] {
            assert!(is_valid(valid), "{valid}");
        }
        for invalid in [
            "",
            "nope",
            "203.0.113.0/33",
            "2001:db8::/129",
            "10.0.0.0/08",
            "10.0.0.0/",
            "10.0.0.0/1/2",
            "10.0.0.0/-1",
            " 10.0.0.1",
            "10.0.0.1 /8",
            "1234/8",
        ] {
            assert!(!is_valid(invalid), "{invalid}");
        }
        assert!(!is_valid(&format!("2001:db8::{}", ":1".repeat(20))));
    }

    #[test]
    fn ranges_contain_narrower_ranges_of_the_same_family() {
        assert!(cidr_contains("203.0.113.0/24", "203.0.113.128/25"));
        assert!(cidr_contains("203.0.113.0/24", "203.0.113.10"));
        assert!(cidr_contains("203.0.113.0/24", "203.0.113.0/24"));
        assert!(cidr_contains("0.0.0.0/0", "198.51.100.1"));
        assert!(!cidr_contains("203.0.113.0/24", "203.0.114.5"));
        assert!(!cidr_contains("203.0.113.128/25", "203.0.113.0/24"));
        assert!(!cidr_contains("203.0.113.0/25", "203.0.113.130"));
        assert!(!cidr_contains("::/0", "10.0.0.1"));
        assert!(cidr_contains("2001:db8::/32", "2001:db8:1::/48"));
        assert!(!cidr_contains("2001:db8::/32", "2001:db9::1"));
        assert!(!cidr_contains("nope", "10.0.0.1"));
        // The parent's host bits don't matter, only its prefix.
        assert!(cidr_contains("203.0.113.77/24", "203.0.113.1"));
        assert!(cidr_contains("203.0.113.0/23", "203.0.112.9"));
        assert!(!cidr_contains("203.0.113.0/23", "203.0.114.9"));
    }

    #[test]
    fn lists_are_contained_when_every_entry_is() {
        let parent = list(&["203.0.113.0/24", "198.51.100.7"]);
        assert!(is_list_contained(&list(&["203.0.113.128/25", "198.51.100.7"]), &parent));
        assert!(!is_list_contained(
            &list(&["203.0.113.128/25", "198.51.100.8"]),
            &parent
        ));
        assert!(!is_list_contained(&[], &parent));
        assert!(is_list_contained(&[], &[]));
        assert!(!is_list_contained(&list(&["10.0.0.1"]), &[]));
    }

    #[test]
    fn accepts_addresses_and_ranges() {
        for value in [
            "1.2.3.4",
            "0.0.0.0/0",
            "10.0.0.0/8",
            "192.168.1.0/24",
            "::1",
            "2001:db8::/32",
            "::/0",
            "1.2.3.4/32",
        ] {
            assert!(is_valid(value), "{value}");
        }
    }

    #[test]
    fn rejects_everything_else() {
        for value in [
            "",
            "not-an-ip",
            "1.2.3",
            "1.2.3.4/33",
            "::1/129",
            "1.2.3.4/",
            "1.2.3.4/01",
            "1.2.3.4/1/2",
            "1.2.3.4/a",
            "01.2.3.4",
            "1.2.3.4 ",
            "1.2.3.4/1000",
            "example.com/24",
            "010.0.0.1",
            "fe80::1%eth0",
        ] {
            assert!(!is_valid(value), "{value}");
        }
        assert!(!is_valid(&format!("2001:db8:0:0:0:0:0:1/{}", "1".repeat(30))));
    }
}
