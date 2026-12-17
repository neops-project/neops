//! Who a process belongs to and whom it exchanges data with.

use std::collections::{HashMap, HashSet};
use std::fs;

use super::inspect::{comm, Sockets};
use super::{anon, json};
use crate::process::{self, read_lossy, sanitize, Process};
use crate::sockets;
use crate::watch::netlink;

const ANCESTORS: usize = 24;
const DESCENDANTS: usize = 100;
const DEPTH: usize = 8;
const PARTNERS: usize = 60;

/// Bytes sent and received through a pipe or socket, by its number, as far as
/// they were counted.
pub type Moved = HashMap<u64, (u64, u64)>;

fn member(p: &Process, depth: usize) -> String {
    json::list([
        p.pid.to_string(),
        json::string(&comm(p.pid)),
        p.rss_kib.to_string(),
        json::number(p.cpu_seconds as f64),
        depth.to_string(),
        json::string(&anon::command(&p.command, &comm(p.pid))),
    ])
}

/// The chain above a process, outermost first, and everything below it.
fn family(pid: u32, all: &[Process]) -> (String, String) {
    let by_pid: HashMap<u32, &Process> = all.iter().map(|p| (p.pid, p)).collect();
    let mut above = Vec::new();
    let mut at = by_pid.get(&pid).map_or(0, |p| p.ppid);
    while let Some(p) = by_pid.get(&at) {
        above.push(*p);
        if above.len() >= ANCESTORS {
            break;
        }
        at = p.ppid;
    }
    let above = json::list(above.iter().rev().map(|p| member(p, 0)));

    let mut children: HashMap<u32, Vec<&Process>> = HashMap::new();
    for p in all {
        children.entry(p.ppid).or_default().push(p);
    }
    let mut below = Vec::new();
    let mut waiting: Vec<(&Process, usize)> = Vec::new();
    let push = |of: u32, depth, waiting: &mut Vec<_>| {
        let mut found = children.get(&of).cloned().unwrap_or_default();
        found.sort_by_key(|p| std::cmp::Reverse(p.pid));
        waiting.extend(found.into_iter().map(|p| (p, depth)));
    };
    push(pid, 1, &mut waiting);
    while let Some((p, depth)) = waiting.pop() {
        if below.len() >= DESCENDANTS {
            break;
        }
        below.push(member(p, depth));
        if depth < DEPTH {
            push(p.pid, depth + 1, &mut waiting);
        }
    }
    (above, json::list(below))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum End {
    Socket(u64),
    Pipe(u64),
}

fn end(link: &str) -> Option<End> {
    let inode = |kind: &str| {
        link.strip_prefix(kind)?
            .strip_suffix(']')?
            .parse::<u64>()
            .ok()
    };
    if let Some(n) = inode("socket:[") {
        Some(End::Socket(n))
    } else {
        inode("pipe:[").map(End::Pipe)
    }
}

/// The sockets and pipes a process has open, with their descriptor.
fn ends(pid: u32) -> Option<Vec<(u64, End)>> {
    let entries = fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
    Some(
        entries
            .flatten()
            .filter_map(|entry| {
                let fd = entry.file_name().to_str()?.parse().ok()?;
                let link = fs::read_link(entry.path()).ok()?;
                Some((fd, end(&link.to_string_lossy())?))
            })
            .collect(),
    )
}

/// Whether a descriptor is the writing end.
fn writes(pid: u32, fd: u64) -> bool {
    let info = read_lossy(&format!("/proc/{pid}/fdinfo/{fd}")).unwrap_or_default();
    process::field(&info, "flags")
        .and_then(|v| u32::from_str_radix(v.trim(), 8).ok())
        .is_some_and(|flags| flags & 3 != 0)
}

/// The other side of some connections.
#[derive(Default)]
struct Partner {
    pid: Option<u32>,
    name: String,
    ways: Vec<(&'static str, u64)>,
    sent: u64,
    received: u64,
    /// Whether any bytes could be counted.
    counted: bool,
}

#[derive(Default)]
struct Partners(Vec<Partner>);

impl Partners {
    fn add(
        &mut self,
        pid: Option<u32>,
        name: String,
        way: &'static str,
        bytes: Option<(u64, u64)>,
    ) {
        let at = self
            .0
            .iter()
            .position(|p| p.pid == pid && (pid.is_some() || p.name == name));
        let at = at.unwrap_or_else(|| {
            self.0.push(Partner {
                pid,
                name,
                ..Partner::default()
            });
            self.0.len() - 1
        });
        let partner = &mut self.0[at];
        match partner.ways.iter_mut().find(|w| w.0 == way) {
            Some(found) => found.1 += 1,
            None => partner.ways.push((way, 1)),
        }
        if let Some((sent, received)) = bytes {
            partner.sent += sent;
            partner.received += received;
            partner.counted = true;
        }
    }

    fn json(mut self) -> String {
        self.0.sort_by(|a, b| {
            (b.sent + b.received, b.counted)
                .cmp(&(a.sent + a.received, a.counted))
                .then(a.name.cmp(&b.name))
        });
        json::list(self.0.iter().take(PARTNERS).map(|p| {
            let ways = p
                .ways
                .iter()
                .map(|(way, n)| json::list([json::string(way), n.to_string()]));
            json::object(&[
                ("pid", p.pid.map_or("null".to_string(), |p| p.to_string())),
                ("name", json::string(&p.name)),
                ("ways", json::list(ways)),
                ("sent", p.sent.to_string()),
                ("received", p.received.to_string()),
                ("counted", p.counted.to_string()),
            ])
        }))
    }
}

/// Everyone at the other end of the process's sockets and pipes, and the
/// ports it waits on.
fn partners(pid: u32, all: &[Process], moved: &Moved) -> Option<(String, String)> {
    let own = ends(pid)?;
    let unix: HashMap<u64, u64> = netlink::unix_pairs().into_iter().collect();
    let tcp = netlink::tcp();
    let tcp_by_inode: HashMap<u64, &netlink::Traffic> = tcp.iter().map(|t| (t.inode, t)).collect();
    let tcp_by_ends: HashMap<_, u64> = tcp.iter().map(|t| ((t.local, t.peer), t.inode)).collect();
    let other_sockets: HashMap<u64, sockets::Socket> =
        sockets::read().into_iter().map(|s| (s.inode, s)).collect();
    // The inode at the far end of one of our sockets, if it is on this machine.
    let far = |inode: u64| {
        unix.get(&inode).copied().or_else(|| {
            let t = tcp_by_inode.get(&inode)?;
            tcp_by_ends.get(&(t.peer, t.local)).copied()
        })
    };

    // Who holds the far ends. Of a pipe only those at the opposite end count:
    // others that write into the same one do not talk to us.
    let wanted: HashSet<End> = own
        .iter()
        .filter_map(|&(_, end)| match end {
            End::Socket(inode) => far(inode).map(End::Socket),
            End::Pipe(inode) => Some(End::Pipe(inode)),
        })
        .collect();
    let ours: HashSet<(End, bool)> = own
        .iter()
        .filter(|o| matches!(o.1, End::Pipe(_)))
        .map(|&(fd, end)| (end, writes(pid, fd)))
        .collect();
    let mut holders: HashMap<End, Vec<u32>> = HashMap::new();
    for p in all.iter().filter(|p| p.pid != pid) {
        for (fd, end) in ends(p.pid).unwrap_or_default() {
            let opposite =
                !matches!(end, End::Pipe(_)) || ours.contains(&(end, !writes(p.pid, fd)));
            if wanted.contains(&end) && opposite {
                let found = holders.entry(end).or_default();
                if !found.contains(&p.pid) {
                    found.push(p.pid);
                }
            }
        }
    }

    let names = Sockets::read();
    let mut partners = Partners::default();
    let mut listening: Vec<(&str, u16)> = Vec::new();
    let mut done = HashSet::new();
    for &(fd, end) in &own {
        // Several descriptors may stand for the same thing.
        let writing = matches!(end, End::Pipe(_)) && writes(pid, fd);
        if !done.insert((end, writing)) {
            continue;
        }
        let counted = |inode| moved.get(&inode).copied();
        match end {
            End::Pipe(inode) => {
                let way = if writing {
                    "pipe it writes into"
                } else {
                    "pipe it reads from"
                };
                for &other in holders.get(&end).into_iter().flatten() {
                    partners.add(Some(other), comm(other), way, counted(inode));
                }
            }
            End::Socket(inode) => {
                let holder = |inode| {
                    holders
                        .get(&End::Socket(inode))
                        .and_then(|h| h.iter().min().copied())
                };
                if let Some(&peer) = unix.get(&inode) {
                    // Both ends may be ours, to wake our own threads.
                    if own.iter().any(|o| o.1 == End::Socket(peer)) {
                        continue;
                    }
                    match holder(peer) {
                        Some(other) => {
                            partners.add(Some(other), comm(other), "local socket", counted(inode))
                        }
                        None => {
                            let path = names.describe(&format!("socket:[{peer}]")).1;
                            let name = if path.starts_with("socket /") {
                                path
                            } else {
                                "a program neops may not look into".to_string()
                            };
                            partners.add(None, name, "local socket", counted(inode));
                        }
                    }
                } else if let Some(t) = tcp_by_inode.get(&inode) {
                    let bytes = Some((t.sent, t.received));
                    match far(inode).and_then(holder) {
                        Some(other) => partners.add(
                            Some(other),
                            comm(other),
                            "network on this computer",
                            bytes,
                        ),
                        None => partners.add(None, t.peer.to_string(), "network", bytes),
                    }
                } else if let Some(s) = other_sockets.get(&inode) {
                    if s.state == sockets::State::Listening {
                        if !listening.contains(&(s.protocol, s.local.port())) {
                            listening.push((s.protocol, s.local.port()));
                        }
                    } else if s.remote.port() != 0 {
                        let name = sanitize(&s.remote.to_string());
                        partners.add(None, name, "network", None);
                    }
                }
            }
        }
    }
    let listening = json::list(
        listening
            .iter()
            .map(|(protocol, port)| json::list([json::string(protocol), port.to_string()])),
    );
    Some((partners.json(), listening))
}

pub fn read(pid: u32, moved: &Moved) -> String {
    let all = process::read_all().unwrap_or_default();
    let (above, below) = family(pid, &all);
    let mut fields = vec![("above", above), ("below", below)];
    match partners(pid, &all, moved) {
        Some((partners, listening)) => {
            fields.push(("partners", partners));
            fields.push(("listening", listening));
        }
        None => fields.push(("closed", "true".to_string())),
    }
    json::object(&fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    #[test]
    fn knows_ends() {
        assert_eq!(end("socket:[12]"), Some(End::Socket(12)));
        assert_eq!(end("pipe:[3]"), Some(End::Pipe(3)));
        assert_eq!(end("/etc/hosts"), None);
    }

    #[test]
    fn finds_children_and_pipes() {
        let mut child = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.as_mut().unwrap().write_all(b"x").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(150));
        let mine = read(std::process::id(), &Moved::new());
        let theirs = read(child.id(), &Moved::new());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(mine.contains(&format!("[{},\"cat\"", child.id())), "{mine}");
        // The pipe into `cat` leads back here.
        let me = format!("\"pid\":{},", std::process::id());
        assert!(theirs.contains(&me), "{theirs}");
        assert!(theirs.contains("pipe it reads from"), "{theirs}");
    }
}
