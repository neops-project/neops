//! Asks the kernel about sockets through `sock_diag`, the interface that `ss`
//! uses. No special rights are needed.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

const AF_UNIX: u8 = 1;
const AF_INET: u8 = 2;
const AF_INET6: u8 = 10;
const SOCK_DIAG_BY_FAMILY: u16 = 20;
/// A request for a list of everything.
const REQUEST_DUMP: u16 = 0x301;
const DONE: u16 = 3;
const ERROR: u16 = 2;
const HEADER: usize = 16;

/// An established TCP connection and the bytes it has carried.
#[derive(Debug, PartialEq)]
pub struct Traffic {
    pub inode: u64,
    pub local: SocketAddr,
    pub peer: SocketAddr,
    /// Bytes the other side has confirmed to have received.
    pub sent: u64,
    pub received: u64,
}

/// Sends a request and gives each answer to `take`.
fn ask(request: &[u8], mut take: impl FnMut(&[u8])) -> io::Result<()> {
    extern "C" {
        fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
        fn send(fd: i32, data: *const u8, length: usize, flags: i32) -> isize;
        fn recv(fd: i32, data: *mut u8, length: usize, flags: i32) -> isize;
    }
    // AF_NETLINK, SOCK_RAW with close-on-exec, NETLINK_SOCK_DIAG.
    // SAFETY: only numbers are passed.
    let fd = unsafe { socket(16, 3 | 0o2000000, 4) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor was just created and belongs to us.
    let socket = unsafe { OwnedFd::from_raw_fd(fd) };

    let mut message = Vec::with_capacity(HEADER + request.len());
    message.extend(((HEADER + request.len()) as u32).to_ne_bytes());
    message.extend(SOCK_DIAG_BY_FAMILY.to_ne_bytes());
    message.extend(REQUEST_DUMP.to_ne_bytes());
    message.extend([0; 8]);
    message.extend(request);
    // SAFETY: the pointer and length describe `message`.
    if unsafe { send(socket.as_raw_fd(), message.as_ptr(), message.len(), 0) } < 0 {
        return Err(io::Error::last_os_error());
    }

    let mut buffer = vec![0; 32 * 1024];
    loop {
        // SAFETY: the pointer and length describe `buffer`.
        let length = unsafe { recv(socket.as_raw_fd(), buffer.as_mut_ptr(), buffer.len(), 0) };
        if length <= 0 {
            return Err(io::Error::last_os_error());
        }
        for (kind, payload) in messages(&buffer[..length as usize]) {
            match kind {
                DONE => return Ok(()),
                ERROR => return Err(io::Error::other("the kernel refused the request")),
                _ => take(payload),
            }
        }
    }
}

/// Splits an answer into the kind and content of each message.
fn messages(mut bytes: &[u8]) -> Vec<(u16, &[u8])> {
    let mut found = Vec::new();
    while bytes.len() >= HEADER {
        let length = u32::from_ne_bytes(bytes[..4].try_into().unwrap()) as usize;
        if length < HEADER || length > bytes.len() {
            break;
        }
        let kind = u16::from_ne_bytes(bytes[4..6].try_into().unwrap());
        found.push((kind, &bytes[HEADER..length]));
        bytes = &bytes[length.next_multiple_of(4).min(bytes.len())..];
    }
    found
}

/// The attribute of this kind among those that follow a message.
fn attribute(mut bytes: &[u8], wanted: u16) -> Option<&[u8]> {
    while bytes.len() >= 4 {
        let length = u16::from_ne_bytes([bytes[0], bytes[1]]) as usize;
        if length < 4 || length > bytes.len() {
            break;
        }
        if u16::from_ne_bytes([bytes[2], bytes[3]]) == wanted {
            return Some(&bytes[4..length]);
        }
        bytes = &bytes[length.next_multiple_of(4).min(bytes.len())..];
    }
    None
}

/// Reads an `inet_diag_msg` and the `tcp_info` after it.
fn parse_tcp(message: &[u8]) -> Option<Traffic> {
    let fixed = message.get(..72)?;
    let port = |at: usize| u16::from_be_bytes([fixed[at], fixed[at + 1]]);
    let address = |at: usize| -> Option<IpAddr> {
        Some(if fixed[0] == AF_INET {
            IpAddr::V4(Ipv4Addr::from(
                <[u8; 4]>::try_from(&fixed[at..at + 4]).ok()?,
            ))
        } else {
            let bytes = <[u8; 16]>::try_from(&fixed[at..at + 16]).ok()?;
            IpAddr::V6(Ipv6Addr::from(bytes)).to_canonical()
        })
    };
    // `bytes_acked` and `bytes_received` in `struct tcp_info`.
    let info = attribute(&message[72..], 2);
    let count = |at: usize| {
        info.and_then(|i| i.get(at..at + 8))
            .map_or(0, |b| u64::from_ne_bytes(b.try_into().unwrap()))
    };
    Some(Traffic {
        inode: u32::from_ne_bytes(fixed[68..72].try_into().ok()?) as u64,
        local: SocketAddr::new(address(8)?, port(4)),
        peer: SocketAddr::new(address(24)?, port(6)),
        sent: count(120),
        received: count(128),
    })
}

pub fn tcp() -> Vec<Traffic> {
    let mut found = Vec::new();
    for family in [AF_INET, AF_INET6] {
        // `struct inet_diag_req_v2`: TCP, with `tcp_info`, established only.
        let mut request = vec![family, 6, 1 << 1, 0];
        request.extend((1u32 << 1).to_ne_bytes());
        request.extend([0; 48]);
        let _ = ask(&request, |message| found.extend(parse_tcp(message)));
    }
    found
}

/// The inode numbers of each pair of connected Unix sockets.
pub fn unix_pairs() -> Vec<(u64, u64)> {
    // `struct unix_diag_req`: every state, showing the peer.
    let mut request = vec![AF_UNIX, 0, 0, 0];
    request.extend(u32::MAX.to_ne_bytes());
    request.extend([0; 4]);
    request.extend(4u32.to_ne_bytes());
    request.extend([0; 8]);
    let mut pairs = Vec::new();
    let _ = ask(&request, |message| {
        let number = |b: &[u8]| Some(u32::from_ne_bytes(b.try_into().ok()?) as u64);
        let own = message.get(4..8).and_then(number);
        let peer = message
            .get(16..)
            .and_then(|rest| attribute(rest, 2))
            .and_then(number);
        if let (Some(own), Some(peer)) = (own, peer) {
            pairs.push((own, peer));
        }
    });
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::os::unix::net::UnixStream;

    fn inode(socket: &impl AsRawFd) -> u64 {
        let link = fs::read_link(format!("/proc/self/fd/{}", socket.as_raw_fd())).unwrap();
        let text = link.to_string_lossy().into_owned();
        text["socket:[".len()..text.len() - 1].parse().unwrap()
    }

    #[test]
    fn counts_the_bytes_of_a_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut server = listener.accept().unwrap().0;
        client.write_all(&[1; 5000]).unwrap();
        server.read_exact(&mut [0; 5000]).unwrap();
        // The confirmation may arrive a moment later.
        std::thread::sleep(std::time::Duration::from_millis(100));
        let found = tcp();
        let find = |socket: &TcpStream| {
            let inode = inode(socket);
            found.iter().find(|t| t.inode == inode).unwrap()
        };
        assert_eq!(find(&server).received, 5000);
        // The start of a connection counts as one byte.
        assert!((5000..=5001).contains(&find(&client).sent));
        assert_eq!(find(&client).peer, listener.local_addr().unwrap());
    }

    #[test]
    fn finds_both_ends_of_a_unix_socket() {
        let (a, b) = UnixStream::pair().unwrap();
        assert!(unix_pairs().contains(&(inode(&a), inode(&b))));
    }
}
