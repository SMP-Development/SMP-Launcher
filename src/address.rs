//! Server address parsing, as in `addresses.py` from SMP-Hosted.

use std::net::IpAddr;

pub const DEFAULT_PORT: u16 = 7777;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// Canonical form: `1.2.3.4:7777` or `[::1]:7777`.
    pub address: String,
    pub host: String,
    pub port: u16,
    pub ip: IpAddr,
}

const BAD: &str = "Enter an IP and port from 1 to 65535, for example 127.0.0.1:7777";

/// IP or IP:port. IPv6 with a port is written in brackets; bare IPv6 gets the default port.
pub fn endpoint(text: &str) -> Result<Endpoint, String> {
    let text = text.trim();
    if text.contains('%') {
            return Err("Specify an IP without the interface identifier".into());
    }
    let (host, port) = if let Some(rest) = text.strip_prefix('[') {
        let (host, suffix) = rest
            .split_once(']')
            .ok_or("IPv6 format with port: [address]:port")?;
        if suffix.is_empty() {
            (host, None)
        } else if let Some(port) = suffix.strip_prefix(':') {
            (host, Some(port))
        } else {
            return Err("IPv6 format with port: [address]:port".into());
        }
    } else if text.matches(':').count() == 1 {
        let (host, port) = text.split_once(':').unwrap();
        (host, Some(port))
    } else {
        (text, None)
    };
    let port = match port {
        None => DEFAULT_PORT,
        Some(p) if !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()) => {
            match p.parse::<u32>() {
                Ok(n @ 1..=65535) => n as u16,
                _ => return Err(BAD.into()),
            }
        }
        Some(_) => return Err(BAD.into()),
    };
    let mut ip: IpAddr = host.parse().map_err(|_| BAD.to_string())?;
    if let IpAddr::V6(v6) = ip {
        if let Some(v4) = v6.to_ipv4_mapped() {
            ip = IpAddr::V4(v4);
        }
    }
    if ip.is_multicast() || ip.is_unspecified() {
        return Err(BAD.into());
    }
    let address = match ip {
        IpAddr::V4(v4) => format!("{v4}:{port}"),
        IpAddr::V6(v6) => format!("[{v6}]:{port}"),
    };
    Ok(Endpoint { address, host: ip.to_string(), port, ip })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str) -> String {
        endpoint(text).unwrap().address
    }

    #[test]
    fn canonical_forms() {
        assert_eq!(ok(" 127.0.0.1 "), "127.0.0.1:7777");
        assert_eq!(ok("10.0.0.5:0080"), "10.0.0.5:80");
        assert_eq!(ok("::1"), "[::1]:7777");
        assert_eq!(ok("[2001:DB8::1]:8000"), "[2001:db8::1]:8000");
        assert_eq!(ok("[::ffff:192.0.2.7]:9"), "192.0.2.7:9");
        let e = endpoint("[::1]").unwrap();
        assert_eq!((e.host.as_str(), e.port), ("::1", 7777));
    }

    #[test]
    fn rejects_bad_input() {
        for bad in [
            "", "host:7777", "1.2.3.4:", "1.2.3.4:0", "1.2.3.4:65536", "1.2.3.4:+80",
            "1.2.3.4:٣", "0.0.0.0", "224.0.0.1", "[ff02::1]:7777", "[::1]x",
            "[::1", "fe80::1%eth0", "01.2.3.4", "1.2.3.4:123456",
        ] {
            assert!(endpoint(bad).is_err(), "expected the parser to reject {bad:?}");
        }
    }
}
