//! Who this PC's door admits, as the Mac host's DoorPolicy decides it for its two doors. Windows has one
//! listener, so its home door and remote door are one door on one port, judged by where a connection comes
//! from: home (this PC's networks, link-local, loopback) always; a VPN such as Tailscale with Remote access
//! on; the internet with Remote access and "Allow connections from the internet" both on. Require pairing,
//! Remote access, the port, internet access and the address name are this PC's alone (`app.json`), never a
//! device's. Pure: no clock, no network.
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

pub const DEFAULT_PORT: u16 = 7455;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Home,
    Vpn,
    Internet,
}

/// Where a connection comes from. Tailscale (100.64.0.0/10, fd7a:115c:a1e0::/48) is a VPN; private,
/// link-local, unique-local and loopback addresses are at home; anything else is the internet.
pub fn origin(ip: IpAddr) -> Origin {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            if o[0] == 100 && (o[1] & 0xc0) == 64 {
                Origin::Vpn
            } else if a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() {
                Origin::Home
            } else {
                Origin::Internet
            }
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            if s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0 {
                Origin::Vpn
            } else if a.is_loopback() || a.is_unspecified() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80 {
                Origin::Home
            } else {
                Origin::Internet
            }
        }
    }
}

/// `origin`, knowing this PC's own addresses: a global IPv6 address in the same /64 as one of them is a
/// device on this PC's own network (native IPv6 at home), so it is home, as the away quality counts it.
pub fn origin_from(ip: IpAddr, own: &[IpAddr]) -> Origin {
    match origin(ip) {
        Origin::Internet if !crate::privacy::is_away_from(ip, own) => Origin::Home,
        o => o,
    }
}

/// Where one of this PC's own addresses is reached from: its VPN ones over the VPN, any other (a global IPv6 or IPv4
/// on its adapter included) from this PC's own network.
pub fn own_origin(ip: IpAddr) -> Origin {
    match origin(ip) {
        Origin::Vpn => Origin::Vpn,
        _ => Origin::Home,
    }
}

/// The door's switches, as `app.json` keeps them (camelCase, beside the app's other settings).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// On: only paired devices connect. Off: any device at home connects too (TLS either way).
    pub require_pairing: bool,
    /// Devices reach this PC from other networks: through a VPN, or (with `internet_access`) the internet.
    pub remote_access: bool,
    /// The door's TCP port; 7455 unless this PC's user chose another.
    pub remote_port: u16,
    /// Sources outside this PC's networks and VPNs, for a port forwarded on the router.
    pub internet_access: bool,
    /// The router's dynamic DNS name ("home.example.net", or with ":port"); "" for none.
    pub remote_address_name: String,
}
impl Default for Config {
    /// As the Mac host: pairing required, Remote access and internet access off, port 7455.
    fn default() -> Self {
        Self {
            require_pairing: true,
            remote_access: false,
            remote_port: DEFAULT_PORT,
            internet_access: false,
            remote_address_name: String::new(),
        }
    }
}
impl Config {
    /// A hand-edited file within bounds: a port below 1024 is 7455 again.
    pub fn clamped(mut self) -> Self {
        if self.remote_port < 1024 {
            self.remote_port = DEFAULT_PORT;
        }
        self
    }
    /// Internet access counts only while Remote access is on.
    pub fn internet(&self) -> bool {
        self.remote_access && self.internet_access
    }
    /// Before TLS starts, so a refused source gets no byte.
    pub fn admits(&self, origin: Origin) -> bool {
        match origin {
            Origin::Home => true,
            Origin::Vpn => self.remote_access,
            Origin::Internet => self.internet(),
        }
    }
    /// A `sill/1` session: a paired key from any admitted source; any key at home while Require pairing is off.
    pub fn admits_session(&self, origin: Origin, paired: bool) -> bool {
        self.admits(origin) && (paired || (origin == Origin::Home && !self.require_pairing))
    }
    /// Whether a running session is still served after a change, and if not its goodbye reason. `was_paired`: its
    /// key was paired when it started. In the Mac's order: "removed", "remoteOff", "internetOff", "pairingRequired".
    pub fn cut(&self, origin: Origin, was_paired: bool, paired: bool) -> Option<&'static str> {
        if was_paired && !paired {
            return Some("removed");
        }
        if origin != Origin::Home && !self.remote_access {
            return Some("remoteOff");
        }
        if origin == Origin::Internet && !self.internet() {
            return Some("internetOff");
        }
        if !paired && !self.admits_session(origin, false) {
            return Some("pairingRequired");
        }
        None
    }
}

/// What is wrong with a port typed into the field: blocking (it cannot be saved), or only a warning.
pub fn port_problem(text: &str) -> Option<(&'static str, bool)> {
    let t = text.trim();
    let port = (!t.is_empty() && t.len() <= 5 && t.bytes().all(|b| b.is_ascii_digit()))
        .then(|| t.parse::<u32>().ok())
        .flatten();
    match port {
        Some(p) if (1024..=65535).contains(&p) => {
            (p >= 49152).then_some(("Ports from 49152 up can be taken by any app at any moment.", false))
        }
        _ => Some(("Choose a port from 1024 to 65535.", true)),
    }
}

/// The address name parsed: a DNS name or an IP literal, with an optional port. `Err` says what to tell the user.
pub fn parse_address_name(text: &str) -> Result<(String, Option<u16>), &'static str> {
    const BAD: &str = "That doesn\u{2019}t look like an address. Try home.example.net, or home.example.net:17455.";
    let t = text.trim();
    if t.contains('%') {
        return Err("Remove the part after %: it only works on this network.");
    }
    if t.is_empty() || t.len() > 253 || t.contains(char::is_whitespace) || t.contains('/') || t.contains('@') {
        return Err(BAD);
    }
    let (host, port) = if let Some(rest) = t.strip_prefix('[') {
        let (h, after) = rest.split_once(']').ok_or(BAD)?;
        let port = match after {
            "" => None,
            p => Some(p.strip_prefix(':').ok_or(BAD)?),
        };
        h.parse::<std::net::Ipv6Addr>().map_err(|_| BAD)?;
        (h.to_owned(), port)
    } else if t.matches(':').count() > 1 {
        t.parse::<std::net::Ipv6Addr>().map_err(|_| BAD)?;
        (t.to_owned(), None)
    } else {
        let (h, p) = t.split_once(':').map_or((t, None), |(h, p)| (h, Some(p)));
        let label = |l: &str| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        if h.parse::<std::net::Ipv4Addr>().is_err() && !h.trim_end_matches('.').split('.').all(label) {
            return Err(BAD);
        }
        (h.to_ascii_lowercase(), p)
    };
    let port = match port {
        None => None,
        Some(p) => Some(p.parse::<u16>().ok().filter(|p| *p > 0).ok_or(BAD)?),
    };
    Ok((host, port))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn origins_are_home_vpn_or_internet() {
        for home in ["192.168.1.20", "10.0.0.7", "172.16.4.4", "127.0.0.1", "169.254.1.1", "::1", "fe80::1", "fd00::5", "::ffff:192.168.1.2"] {
            assert_eq!(origin(ip(home)), Origin::Home, "{home}");
        }
        for vpn in ["100.64.0.1", "100.101.102.103", "100.127.255.254", "fd7a:115c:a1e0::1", "::ffff:100.70.1.1"] {
            assert_eq!(origin(ip(vpn)), Origin::Vpn, "{vpn}");
        }
        for internet in ["8.8.8.8", "100.128.0.1", "100.63.0.1", "2001:4860::8888"] {
            assert_eq!(origin(ip(internet)), Origin::Internet, "{internet}");
        }
    }

    #[test]
    fn a_global_ipv6_on_this_pcs_own_network_is_home() {
        let own = [ip("192.168.1.20"), ip("2001:db8:1:2::20")];
        assert_eq!(origin_from(ip("2001:db8:1:2::9"), &own), Origin::Home);
        assert_eq!(origin_from(ip("2001:db8:1:3::9"), &own), Origin::Internet);
        assert_eq!(origin_from(ip("100.101.102.103"), &own), Origin::Vpn);
        assert_eq!(origin_from(ip("8.8.8.8"), &own), Origin::Internet);
        assert_eq!(own_origin(ip("2001:db8:1:2::20")), Origin::Home);
        assert_eq!(own_origin(ip("100.101.102.103")), Origin::Vpn);
    }

    #[test]
    fn defaults_match_the_mac() {
        let c = Config::default();
        assert!(c.require_pairing && !c.remote_access && !c.internet_access);
        assert_eq!(c.remote_port, 7455);
        let c: Config = serde_json::from_str(r#"{"requirePairing":false,"remoteAccess":true,"remotePort":80,"internetAccess":true,"remoteAddressName":""}"#).unwrap();
        assert_eq!(c.clamped().remote_port, 7455);
    }

    #[test]
    fn the_door_admits_home_always_vpn_with_remote_access_internet_with_both() {
        let mut c = Config::default();
        assert!(c.admits(Origin::Home) && !c.admits(Origin::Vpn) && !c.admits(Origin::Internet));
        c.internet_access = true;
        assert!(!c.admits(Origin::Internet), "internet access counts only with Remote access");
        c.remote_access = true;
        assert!(c.admits(Origin::Vpn) && c.admits(Origin::Internet));
        c.internet_access = false;
        assert!(c.admits(Origin::Vpn) && !c.admits(Origin::Internet));
    }

    #[test]
    fn unpaired_keys_connect_only_at_home_with_require_pairing_off() {
        let mut c = Config { remote_access: true, internet_access: true, ..Config::default() };
        assert!(!c.admits_session(Origin::Home, false));
        assert!(c.admits_session(Origin::Home, true) && c.admits_session(Origin::Vpn, true));
        c.require_pairing = false;
        assert!(c.admits_session(Origin::Home, false));
        assert!(!c.admits_session(Origin::Vpn, false) && !c.admits_session(Origin::Internet, false));
    }

    #[test]
    fn a_change_cuts_the_sessions_it_no_longer_serves() {
        let on = Config { remote_access: true, internet_access: true, require_pairing: false, ..Config::default() };
        assert_eq!(on.cut(Origin::Internet, true, true), None);
        assert_eq!(on.cut(Origin::Home, false, false), None);
        assert_eq!(on.cut(Origin::Home, true, false), Some("removed"));
        let no_internet = Config { internet_access: false, ..on.clone() };
        assert_eq!(no_internet.cut(Origin::Internet, true, true), Some("internetOff"));
        assert_eq!(no_internet.cut(Origin::Vpn, true, true), None);
        let off = Config { remote_access: false, ..on.clone() };
        assert_eq!(off.cut(Origin::Vpn, true, true), Some("remoteOff"));
        assert_eq!(off.cut(Origin::Internet, true, true), Some("remoteOff"));
        assert_eq!(off.cut(Origin::Home, true, true), None);
        let required = Config { require_pairing: true, ..on };
        assert_eq!(required.cut(Origin::Home, false, false), Some("pairingRequired"));
        assert_eq!(required.cut(Origin::Home, false, true), None, "paired since it connected");
    }

    #[test]
    fn port_problems_block_or_warn() {
        assert_eq!(port_problem("7455"), None);
        assert_eq!(port_problem(" 7460 "), None);
        assert!(port_problem("1023").unwrap().1);
        assert!(port_problem("65536").unwrap().1);
        assert!(port_problem("").unwrap().1);
        assert!(port_problem("74a5").unwrap().1);
        assert!(port_problem("+7455").unwrap().1);
        assert_eq!(port_problem("50000"), Some(("Ports from 49152 up can be taken by any app at any moment.", false)));
    }

    #[test]
    fn address_names_are_names_or_literals_with_an_optional_port() {
        assert_eq!(parse_address_name("Home.Example.net"), Ok(("home.example.net".into(), None)));
        assert_eq!(parse_address_name("home.example.net:17455"), Ok(("home.example.net".into(), Some(17455))));
        assert_eq!(parse_address_name("203.0.113.9"), Ok(("203.0.113.9".into(), None)));
        assert_eq!(parse_address_name("[2001:db8::1]:8000"), Ok(("2001:db8::1".into(), Some(8000))));
        assert_eq!(parse_address_name("2001:db8::1"), Ok(("2001:db8::1".into(), None)));
        assert_eq!(parse_address_name("fe80::1%3"), Err("Remove the part after %: it only works on this network."));
        for bad in ["", "http://home.example.net", "home example", "-bad.net", "home.example.net:0", "home.example.net:99999", "a_b.net", "[::1"] {
            assert!(parse_address_name(bad).is_err(), "{bad}");
        }
    }
}
