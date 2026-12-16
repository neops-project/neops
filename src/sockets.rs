//! Network sockets from `/proc/net`, and which process holds each of them.

use std::collections::HashMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::process::{read_lossy, Process};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// Waiting for others to connect.
    Listening,
    Connected,
    Connecting,
    /// A UDP socket, which has no connections.
    Open,
    Closing,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Listening => "listening",
            State::Connected => "connected",
            State::Connecting => "connecting",
            State::Open => "open",
            State::Closing => "closing",
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            State::Listening => {
                "A server socket: the program waits here until somebody connects to \
                 this port."
            }
            State::Connected => {
                "An established TCP connection. The kernel resends lost packets and \
                 keeps them in order."
            }
            State::Connecting => "The three-way handshake of TCP is still going on.",
            State::Open => {
                "UDP sends single packets without a connection and does not resend \
                 lost ones."
            }
            State::Closing => {
                "The connection is over. TCP keeps it a little longer, so that late \
                 packets are not mistaken for new ones."
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Socket {
    pub protocol: &'static str,
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub state: State,
    pub uid: u32,
    /// The number that file descriptors refer to it by.
    pub inode: u64,
}

/// Who a socket belongs to, as far as we are allowed to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Owner {
    Process(u32),
    /// Held by a process of this user that we may not look into.
    User(u32),
    /// Closing connections that no program holds any more.
    Nobody,
}

/// Parses `address:port` in hexadecimal. The address is printed as 32-bit words
/// in the byte order of this machine.
fn parse_address(text: &str) -> Option<SocketAddr> {
    let (address, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let mut bytes = Vec::with_capacity(16);
    for word in address.as_bytes().chunks(8) {
        let word = std::str::from_utf8(word).ok()?;
        bytes.extend(u32::from_str_radix(word, 16).ok()?.to_ne_bytes());
    }
    let address = if bytes.len() == 4 {
        IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(bytes).ok()?))
    } else {
        // Shows IPv4 connections of IPv6 sockets as IPv4.
        IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?)).to_canonical()
    };
    Some(SocketAddr::new(address, port))
}

fn parse(text: &str, protocol: &'static str) -> Vec<Socket> {
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let state = match (*fields.get(3)?, protocol) {
                ("01", _) => State::Connected,
                ("0A", _) => State::Listening,
                ("02" | "03", _) => State::Connecting,
                ("07", "udp") => State::Open,
                _ => State::Closing,
            };
            Some(Socket {
                protocol,
                local: parse_address(fields.get(1)?)?,
                remote: parse_address(fields.get(2)?)?,
                state,
                uid: fields.get(7)?.parse().ok()?,
                inode: fields.get(9)?.parse().ok()?,
            })
        })
        .collect()
}

pub fn read() -> Vec<Socket> {
    [
        ("tcp", "tcp"),
        ("tcp6", "tcp"),
        ("udp", "udp"),
        ("udp6", "udp"),
    ]
    .into_iter()
    .flat_map(|(file, protocol)| {
        let text = read_lossy(&format!("/proc/net/{file}")).unwrap_or_default();
        parse(&text, protocol)
    })
    .collect()
}

/// The sockets that a process has open, if we may see them.
fn held_by(pid: u32) -> Option<Vec<u64>> {
    let entries = fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
    Some(
        entries
            .filter_map(|entry| {
                let link = fs::read_link(entry.ok()?.path()).ok()?;
                let inode = link.to_str()?.strip_prefix("socket:[")?;
                inode.strip_suffix(']')?.parse().ok()
            })
            .collect(),
    )
}

/// Which process holds each socket. A socket shared with child processes counts
/// for the oldest one.
pub fn holders(processes: &[Process]) -> HashMap<u64, u32> {
    let mut holders = HashMap::new();
    for process in processes {
        for inode in held_by(process.pid).unwrap_or_default() {
            let holder = holders.entry(inode).or_insert(process.pid);
            *holder = process.pid.min(*holder);
        }
    }
    holders
}

pub fn owner(socket: &Socket, holders: &HashMap<u64, u32>) -> Owner {
    match holders.get(&socket.inode) {
        _ if socket.inode == 0 => Owner::Nobody,
        Some(&pid) => Owner::Process(pid),
        None => Owner::User(socket.uid),
    }
}

/// What a well-known port is usually used for.
pub fn port_name(port: u16) -> Option<&'static str> {
    Some(match port {
        22 => "ssh",
        25 | 587 => "mail",
        53 => "dns",
        67 | 68 => "dhcp",
        80 | 8080 => "http",
        123 => "time",
        443 => "https",
        631 => "printing",
        1900 => "discovery",
        3306 => "mysql",
        5353 => "mdns",
        5355 => "llmnr",
        5432 => "postgres",
        6379 => "redis",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_endian = "little")]
    fn reads_addresses() {
        let show = |text| parse_address(text).unwrap().to_string();
        assert_eq!(show("0100007F:0277"), "127.0.0.1:631");
        assert_eq!(show("00000000000000000000000001000000:0050"), "[::1]:80");
        assert_eq!(
            show("0000000000000000FFFF00000101A8C0:01BB"),
            "192.168.1.1:443"
        );
    }

    #[test]
    fn tells_owners_apart() {
        let text = "  sl local rem st tx tr retr uid timeout inode\n\
                    0: 00000000:0016 00000000:0000 0A 0:0 0:0 0 0 0 11 1\n\
                    1: 00000000:0050 00000000:0000 06 0:0 0:0 0 1000 0 0 1\n";
        let sockets = parse(text, "tcp");
        assert_eq!(sockets[0].state, State::Listening);
        assert_eq!(owner(&sockets[0], &HashMap::new()), Owner::User(0));
        assert_eq!(
            owner(&sockets[0], &HashMap::from([(11, 5)])),
            Owner::Process(5)
        );
        assert_eq!(owner(&sockets[1], &HashMap::new()), Owner::Nobody);
    }

    #[test]
    fn finds_our_own_socket() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let socket = read()
            .into_iter()
            .find(|s| s.local.port() == port && s.state == State::Listening)
            .unwrap();
        assert!(held_by(std::process::id()).unwrap().contains(&socket.inode));
    }
}
