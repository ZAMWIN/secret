//! Resolve the DC id that the MTProxy must put into its transport init.
//!
//! grammers asks for a concrete Telegram DC IP through SOCKS5; the proxy only
//! receives a DC *id*, so we translate the destination address here.

use std::net::IpAddr;

/// DC id to announce when a destination is not a known Telegram address.
pub const DEFAULT_DC: i16 = 2;

/// Map a Telegram datacenter address to its DC id.
pub fn dc_id(ip: IpAddr) -> i16 {
    match ip {
        IpAddr::V4(v4) => match v4.octets() {
            [149, 154, 175, 10] | [149, 154, 175, 50] | [149, 154, 175, 53] => 1,
            [149, 154, 167, 40] | [149, 154, 167, 41] | [149, 154, 167, 51] => 2,
            [149, 154, 175, 100] | [149, 154, 175, 101] | [149, 154, 175, 117] => 3,
            [149, 154, 167, 91] | [149, 154, 167, 92] | [149, 154, 167, 220] => 4,
            [149, 154, 171, 5] | [91, 108, 56, _] => 5,
            [91, 105, 192, _] | [91, 105, 193, _] => 203,
            _ => DEFAULT_DC,
        },
        IpAddr::V6(v6) => match v6.octets() {
            [0x20, 0x01, 0x0b, 0x28, 0xf2, 0x3d, 0xf0, 0x01, ..] => 1,
            // 2001:67c:4e8:f002::/64 and 2001:67c:4e8:f004::/64.
            [0x20, 0x01, 0x06, 0x7c, 0x04, 0xe8, 0xf0, 0x02, ..] => 2,
            [0x20, 0x01, 0x0b, 0x28, 0xf2, 0x3d, 0xf0, 0x03, ..] => 3,
            [0x20, 0x01, 0x06, 0x7c, 0x04, 0xe8, 0xf0, 0x04, ..] => 4,
            [0x20, 0x01, 0x0b, 0x28, 0xf2, 0x3f, 0xf0, 0x05, ..] => 5,
            _ => DEFAULT_DC,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn maps_grammers_default_dcs() {
        assert_eq!(dc_id([149, 154, 175, 53].into()), 1);
        assert_eq!(dc_id([149, 154, 167, 41].into()), 2);
        assert_eq!(dc_id([149, 154, 175, 100].into()), 3);
        assert_eq!(dc_id([149, 154, 167, 92].into()), 4);
        assert_eq!(dc_id([91, 108, 56, 104].into()), 5);
    }

    #[test]
    fn maps_media_datacenter_addresses() {
        assert_eq!(dc_id([149, 154, 175, 10].into()), 1);
        assert_eq!(dc_id([149, 154, 175, 117].into()), 3);
        assert_eq!(dc_id([149, 154, 167, 91].into()), 4);
        assert_eq!(dc_id([91, 108, 56, 130].into()), 5);
        assert_eq!(dc_id([91, 108, 56, 200].into()), 5);
        assert_eq!(dc_id([91, 105, 192, 100].into()), 203);
        assert_eq!(dc_id([91, 105, 193, 42].into()), 203);
    }

    #[test]
    fn maps_ipv6_datacenter_prefixes() {
        let dc2: IpAddr = "2001:67c:4e8:f002::e".parse().expect("dc2 ipv6");
        let dc4: IpAddr = "2001:67c:4e8:f004::a".parse().expect("dc4 ipv6");
        let dc5: IpAddr = "2001:b28:f23f:f005::a".parse().expect("dc5 ipv6");
        assert_eq!(dc_id(dc2), 2);
        assert_eq!(dc_id(dc4), 4);
        assert_eq!(dc_id(dc5), 5);
    }

    #[test]
    fn unknown_address_falls_back_to_home_dc() {
        let ip = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10));
        assert_eq!(dc_id(ip), DEFAULT_DC);
    }
}
