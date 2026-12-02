//! IP addresses and CIDR ranges, as PHP's `App\Rules\ValidIpOrCidr` accepts them.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Whether `value` is an IPv4 or IPv6 address, or a CIDR range of one, at most 49 characters and
/// without whitespace.
pub fn is_valid(value: &str) -> bool {
    if value.is_empty() || value.len() > 49 || value.chars().any(char::is_whitespace) {
        return false;
    }

    let Some((address, prefix)) = value.split_once('/') else {
        return parse_ip(value).is_some();
    };
    if prefix.contains('/') {
        return false;
    }
    let canonical_prefix = prefix == "0"
        || (!prefix.is_empty()
            && prefix.len() <= 3
            && !prefix.starts_with('0')
            && prefix.bytes().all(|byte| byte.is_ascii_digit()));
    if !canonical_prefix {
        return false;
    }
    let prefix: u32 = prefix.parse().unwrap_or(u32::MAX);

    match parse_ip(address) {
        Some(IpAddr::V4(_)) => prefix <= 32,
        Some(IpAddr::V6(_)) => prefix <= 128,
        None => false,
    }
}

/// PHP's `FILTER_VALIDATE_IP`: dotted IPv4 without leading zeros, or IPv6.
fn parse_ip(value: &str) -> Option<IpAddr> {
    if let Ok(address) = value.parse::<Ipv4Addr>() {
        return Some(IpAddr::V4(address));
    }
    if value.contains(':')
        && let Ok(address) = value.parse::<Ipv6Addr>()
    {
        return Some(IpAddr::V6(address));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::is_valid;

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
        ] {
            assert!(!is_valid(value), "{value}");
        }
        assert!(!is_valid(&format!("2001:db8:0:0:0:0:0:1/{}", "1".repeat(30))));
    }
}
