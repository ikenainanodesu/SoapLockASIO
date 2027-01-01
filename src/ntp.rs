//! One unicast SNTP exchange. The local time base is never stepped by Windows
//! clock adjustments after the device opens.
use crate::clock::Clock;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::Duration;

fn endpoint(s: &str) -> Option<(&str, u16)> {
    if s.parse::<IpAddr>().is_ok() {
        return Some((s, 123));
    }
    let (host, port) = match s.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
            let port = port.parse::<u16>().ok()?;
            if port == 0 {
                return None;
            }
            if let Some(ip) = host.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                ip.parse::<std::net::Ipv6Addr>().ok()?;
                return Some((ip, port));
            }
            (host, port)
        }
        Some(_) => return None,
        None => (s, 123),
    };
    dns_name(host).then_some((host, port))
}

pub fn valid_host(s: &str) -> bool {
    s.is_empty() || (s.len() <= 253 && endpoint(s).is_some())
}

fn dns_name(s: &str) -> bool {
    s.len() <= 253
        && s.strip_suffix('.').unwrap_or(s).split('.').all(|p| {
            (1..=63).contains(&p.len())
                && !p.starts_with('-')
                && !p.ends_with('-')
                && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub at: f64,     // monotonic seconds since clock creation
    pub offset: f64, // seconds, remote minus local
    pub delay: f64,
}

type Result<T> = std::result::Result<T, &'static str>;

fn stamp(ns: u64) -> u64 {
    let seconds = ns / 1_000_000_000 + 2_208_988_800;
    (seconds << 32) | (((ns % 1_000_000_000) << 32) / 1_000_000_000)
}

// Subtract before converting to float. Wrapping handles the NTP era rollover.
fn delta(a: u64, b: u64) -> f64 {
    a.wrapping_sub(b) as i64 as f64 / 4_294_967_296.0
}

fn parse(p: &[u8], t1: u64, t4: u64, at: f64) -> Result<Sample> {
    if p.len() < 48 || p[0] & 7 != 4 || !matches!((p[0] >> 3) & 7, 3 | 4) {
        return Err("Invalid NTP packet");
    }
    let read = |i: usize| u64::from_be_bytes(p[i..i + 8].try_into().unwrap());
    if read(24) != t1 {
        return Err("Request mismatch");
    }
    if p[1] == 0 {
        return Err("Kiss-o'-Death");
    }
    if p[0] >> 6 == 3 || p[1] > 15 {
        return Err("Server unsynchronized");
    }
    let (t2, t3) = (read(32), read(40));
    if t2 == 0 || t3 == 0 || delta(t3, t2) < 0.0 {
        return Err("Invalid timestamps");
    }
    let delay = delta(t4, t1) - delta(t3, t2);
    if !(-0.000_1..=0.25).contains(&delay) {
        return Err("RTT out of range");
    }
    Ok(Sample {
        at,
        delay: delay.max(0.0),
        offset: (delta(t2, t1) + delta(t3, t4)) / 2.0,
    })
}

fn exchange(addr: SocketAddr, clock: &Clock) -> Result<Sample> {
    let local = if addr.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    };
    let socket = UdpSocket::bind(local).map_err(|_| "UDP bind failed")?;
    socket.connect(addr).map_err(|_| "UDP connect failed")?;
    let timeout = Some(Duration::from_millis(700));
    socket
        .set_read_timeout(timeout)
        .map_err(|_| "UDP timeout setup failed")?;
    socket
        .set_write_timeout(timeout)
        .map_err(|_| "UDP timeout setup failed")?;
    let mut request = [0; 48];
    request[0] = 0x23;
    request[2] = 6;
    let start = clock.elapsed_ns();
    let t1 = stamp(clock.epoch_ns + start);
    request[40..48].copy_from_slice(&t1.to_be_bytes());
    socket.send(&request).map_err(|_| "NTP send failed")?;
    let mut response = [0; 1024];
    let n = socket.recv(&mut response).map_err(|_| "No NTP reply")?;
    let end = clock.elapsed_ns();
    parse(
        &response[..n],
        t1,
        stamp(clock.epoch_ns + end),
        (start + end) as f64 * 0.5e-9,
    )
}

pub fn query(host: &str, clock: &Clock) -> Result<Sample> {
    let addrs = endpoint(host)
        .ok_or("Invalid NTP endpoint")?
        .to_socket_addrs()
        .map_err(|_| "DNS lookup failed")?;
    let mut last = Err("No address");
    for addr in addrs.take(2) {
        last = exchange(addr, clock);
        if last.is_ok() || matches!(last, Err("Kiss-o'-Death")) {
            break;
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_formats() {
        for s in [
            "",
            "time.home",
            "ptp-1.lan.",
            "127.0.0.1",
            "::1",
            "time.lan:8123",
            "[::1]:8123",
        ] {
            assert!(valid_host(s));
        }
        for s in [
            "time:65536",
            "time:0",
            "time:",
            "ntp://local",
            "x y",
            "-x",
            "a..b",
            ".",
        ] {
            assert!(!valid_host(s));
        }
    }

    #[test]
    fn era_wrap_and_validation() {
        let t1 = u64::MAX - 1_000_000;
        let t2 = t1.wrapping_add(6_000_000);
        let t3 = t2 + 100_000;
        let t4 = t1.wrapping_add(4_100_000);
        let mut p = [0; 48];
        p[0] = 0x24;
        p[1] = 2;
        for (i, t) in [(24, t1), (32, t2), (40, t3)] {
            p[i..i + 8].copy_from_slice(&t.to_be_bytes());
        }
        let s = parse(&p, t1, t4, 0.0).unwrap();
        assert_eq!(s.offset, 4_000_000.0 / 4_294_967_296.0);
        assert_eq!(s.delay, s.offset);
        assert!(parse(&p[..47], t1, t4, 0.0).is_err());
        assert!(parse(&p, t1 + 1, t4, 0.0).is_err());
        for (flags, stratum) in [(0xe4, 2), (0x23, 2), (0x24, 0), (0x24, 16)] {
            p[0] = flags;
            p[1] = stratum;
            assert!(parse(&p, t1, t4, 0.0).is_err());
        }
    }

    #[test]
    fn loopback_exchange() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let peer = std::thread::spawn(move || {
            let mut p = [0; 48];
            let (_, from) = server.recv_from(&mut p).unwrap();
            p[0] = 0x24;
            p[1] = 1;
            p.copy_within(40..48, 24);
            p.copy_within(40..48, 32);
            server.send_to(&p, from).unwrap();
        });
        assert!(exchange(addr, &Clock::new()).is_ok());
        peer.join().unwrap();
    }
}
