//! Which resolved addresses a bot may reach: public unicast only (threat-model.md B3).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Whether `ip` is a public unicast address a bot request may connect to.
#[must_use]
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4_public(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4_public(v4),
            None => v6_public(v6),
        },
    }
}

fn v4_public(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let special = ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_documentation()
        || a == 0                                   // "this network"
        || (a == 100 && (b & 0xC0) == 64)           // 100.64/10 shared (CGNAT)
        || (a == 192 && b == 0 && c == 0)           // 192.0.0/24 IETF protocol assignments
        || (a == 198 && (b & 0xFE) == 18)           // 198.18/15 benchmarking
        || a >= 240; // 240/4 reserved
    !special
}

fn v6_public(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    let special = ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || (s[0] & 0xFE00) == 0xFC00                // fc00::/7 unique local
        || (s[0] & 0xFFC0) == 0xFE80                // fe80::/10 link local
        || (s[0] & 0xFFC0) == 0xFEC0                // fec0::/10 site local (deprecated)
        || (s[0] == 0x2001 && s[1] == 0x0DB8)       // 2001:db8::/32 documentation
        || (s[0] == 0x2001 && s[1] < 0x0200)        // 2001::/23 IETF protocol assignments
        || s[0] == 0x0064 && s[1] == 0xFF9B          // 64:ff9b::/96 NAT64 (may reach v4 private)
        || s[0] == 0x2002                            // 6to4 embeds a v4 address
        || (s[0] == 0x0100 && s[1..4] == [0, 0, 0])  // 100::/64 discard
        || ip.to_ipv4().is_some(); // ::/96 v4-compatible (deprecated)
    !special
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classification_table() {
        let cases = [
            ("1.1.1.1", true),
            ("93.184.215.14", true),
            ("0.0.0.0", false),
            ("0.1.2.3", false),
            ("127.0.0.1", false),
            ("10.1.2.3", false),
            ("172.16.0.1", false),
            ("172.32.0.1", true),
            ("192.168.1.1", false),
            ("169.254.169.254", false),
            ("100.64.0.1", false),
            ("100.127.255.255", false),
            ("100.128.0.1", true),
            ("192.0.0.8", false),
            ("192.0.2.1", false),
            ("198.18.0.1", false),
            ("198.19.255.255", false),
            ("198.20.0.1", true),
            ("198.51.100.7", false),
            ("203.0.113.9", false),
            ("224.0.0.1", false),
            ("240.0.0.1", false),
            ("255.255.255.255", false),
            ("2606:4700:4700::1111", true),
            ("::", false),
            ("::1", false),
            ("fc00::1", false),
            ("fd12:3456::1", false),
            ("fe80::1", false),
            ("fec0::1", false),
            ("ff02::1", false),
            ("2001:db8::1", false),
            ("2001::1", false),
            ("64:ff9b::a00:1", false),
            // NAT64's local-use prefix (RFC 8215), inside the 64:ff9b::/32 refused.
            ("64:ff9b:1::a00:1", false),
            ("2002:a00:1::", false),
            ("::ffff:127.0.0.1", false),
            ("::ffff:10.0.0.1", false),
            ("::ffff:1.1.1.1", true),
            ("::10.0.0.1", false),
        ];
        for (text, want) in cases {
            let ip: IpAddr = text.parse().unwrap();
            assert_eq!(is_public(ip), want, "{text}");
        }
    }
}
