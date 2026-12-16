//! Watches processes, their files and connections by reading them again and
//! again. This works for any user, but only shows what that user may see.

use std::collections::HashMap;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::events::{Census, Event, Member, Message, Who};
use super::netlink;
use crate::display::program_name;
use crate::process::{self, field, read_lossy, sanitize, TICKS_PER_SECOND};
use crate::system::Monitor;

/// How often processes are read, at most.
const ROUND: Duration = Duration::from_millis(500);
/// Reading may take this share of the time, so it slows down on a busy system.
const PATIENCE: u32 = 12;
/// The group that all kernel threads are shown as.
pub const KERNEL: &str = "kernel threads";

/// What `/proc/<pid>/stat` says.
struct Stat {
    name: String,
    ppid: u32,
    kernel_thread: bool,
    ticks: u64,
    start: u64,
    pages: u64,
    core: usize,
}

fn parse_stat(line: &str) -> Option<Stat> {
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    let fields: Vec<&str> = line.get(close + 1..)?.split_whitespace().collect();
    // fields[0] is field 3 ("state") in proc(5).
    let number = |i: usize| fields.get(i)?.parse::<u64>().ok();
    Some(Stat {
        name: sanitize(line.get(open + 1..close)?),
        ppid: number(1)? as u32,
        // PF_KTHREAD among the flags.
        kernel_thread: number(6)? & 0x0020_0000 != 0,
        ticks: number(11)? + number(12)?,
        start: number(19)?,
        pages: number(21)?,
        core: number(36)? as usize,
    })
}

fn page_kib() -> u64 {
    extern "C" {
        fn getpagesize() -> i32;
    }
    // SAFETY: takes no arguments and cannot fail.
    unsafe { getpagesize() as u64 / 1024 }
}

/// What was already learned about a process.
struct Known {
    start: u64,
    name: String,
    program: String,
    ticks: u64,
}

/// What the open files of all processes tell.
#[derive(Default)]
struct Descriptors {
    /// The process holding each socket, the oldest if there are several.
    sockets: HashMap<u64, u32>,
    pipes: HashMap<u64, Vec<u32>>,
}

pub struct Collector {
    monitor: Monitor,
    taken: Instant,
    known: HashMap<u32, Known>,
    /// Path and position of each open file, by process and descriptor.
    positions: HashMap<(u32, u32), (String, u64)>,
    disk: HashMap<u32, (u64, u64)>,
    traffic: HashMap<u64, (u64, u64)>,
    descriptors: Descriptors,
    unix: Vec<(u64, u64)>,
    round: u64,
}

impl Collector {
    pub fn new() -> Self {
        Collector {
            monitor: Monitor::new(),
            taken: Instant::now(),
            known: HashMap::new(),
            positions: HashMap::new(),
            disk: HashMap::new(),
            traffic: HashMap::new(),
            descriptors: Descriptors::default(),
            unix: Vec::new(),
            round: 0,
        }
    }

    /// Every process but neops itself. The command line is only read when a
    /// process is new or has started another program.
    fn members(&mut self, elapsed: f64) -> Vec<Member> {
        let own = std::process::id();
        let page = page_kib();
        let uptime = process::uptime_seconds();
        let mut members = Vec::new();
        let mut known = HashMap::new();
        let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
        for pid in entries.filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok()) {
            let stat = read_lossy(&format!("/proc/{pid}/stat"));
            let Some(stat) = stat.as_deref().and_then(parse_stat) else {
                continue;
            };
            if pid == own || stat.ppid == own {
                continue;
            }
            let before = self
                .known
                .remove(&pid)
                .filter(|k| k.start == stat.start && k.name == stat.name);
            let used = before
                .as_ref()
                .map_or(0, |k| stat.ticks.saturating_sub(k.ticks));
            let program = match before {
                Some(before) => before.program,
                None if stat.kernel_thread => KERNEL.to_string(),
                None => process::read_process(pid, uptime)
                    .map_or(stat.name.clone(), |p| program_name(&p.command)),
            };
            members.push(Member {
                pid,
                ppid: stat.ppid,
                program: program.clone(),
                cpu_percent: used as f64 / TICKS_PER_SECOND as f64 / elapsed * 100.0,
                core: stat.core,
                rss_kib: stat.pages * page,
            });
            known.insert(
                pid,
                Known {
                    start: stat.start,
                    name: stat.name,
                    program,
                    ticks: stat.ticks,
                },
            );
        }
        self.known = known;
        members
    }

    /// Everything that is there now, and what happened since the last time.
    pub fn read(&mut self) -> (Census, Vec<Event>) {
        let mut events = Vec::new();
        let now = Instant::now();
        let elapsed = now.duration_since(self.taken).as_secs_f64().max(0.001);
        self.taken = now;

        let mut census = Census {
            cores: self.monitor.snapshot().cpu_cores,
            processes: self.members(elapsed),
            ..Census::default()
        };
        // Looking through all open files costs more, so it is done less often.
        if self.round.is_multiple_of(2) {
            self.scan_descriptors(&census.processes, &mut events);
            self.scan_disk(&census.processes, &mut events);
        }
        if self.round.is_multiple_of(4) {
            self.unix = netlink::unix_pairs();
        }
        self.scan_traffic(&mut census, &mut events);
        self.links(&mut census);
        self.round += 1;
        (census, events)
    }

    fn scan_descriptors(&mut self, members: &[Member], events: &mut Vec<Event>) {
        let mut found = Descriptors::default();
        let mut positions = HashMap::new();
        for member in members {
            let pid = member.pid;
            let Ok(entries) = fs::read_dir(format!("/proc/{pid}/fd")) else {
                continue;
            };
            for entry in entries.flatten() {
                let (Ok(link), Ok(fd)) = (
                    fs::read_link(entry.path()),
                    entry.file_name().to_string_lossy().parse::<u32>(),
                ) else {
                    continue;
                };
                let link = link.to_string_lossy();
                let inode = |kind: &str| {
                    let rest = link.strip_prefix(kind)?.strip_suffix(']')?;
                    rest.parse::<u64>().ok()
                };
                if let Some(inode) = inode("socket:[") {
                    let holder = found.sockets.entry(inode).or_insert(pid);
                    *holder = pid.min(*holder);
                } else if let Some(inode) = inode("pipe:[") {
                    found.pipes.entry(inode).or_default().push(pid);
                } else if is_interesting(&link) {
                    let info = read_lossy(&format!("/proc/{pid}/fdinfo/{fd}")).unwrap_or_default();
                    let number =
                        |key, radix| u64::from_str_radix(field(&info, key)?.trim(), radix).ok();
                    let position = number("pos", 10).unwrap_or(0);
                    let write = number("flags", 8).unwrap_or(0) & 3 != 0;
                    let path = sanitize(&link);
                    let bytes = match self.positions.get(&(pid, fd)) {
                        Some((old, before)) if *old == path => position.checked_sub(*before),
                        // Newly opened, unless this is the first look.
                        _ => (self.round > 0).then_some(0),
                    };
                    let changed = match self.positions.get(&(pid, fd)) {
                        Some((old, before)) => *old != path || *before != position,
                        None => true,
                    };
                    if let Some(bytes) = bytes.filter(|_| changed) {
                        if fs::metadata(entry.path()).is_ok_and(|m| m.is_file()) {
                            events.push(Event::File {
                                who: Who::pid(pid),
                                path: path.clone(),
                                write,
                                bytes,
                            });
                        }
                    }
                    positions.insert((pid, fd), (path, position));
                }
            }
        }
        self.positions = positions;
        self.descriptors = found;
    }

    fn scan_disk(&mut self, members: &[Member], events: &mut Vec<Event>) {
        let mut disk = HashMap::new();
        for member in members {
            let Some(text) = read_lossy(&format!("/proc/{}/io", member.pid)) else {
                continue;
            };
            let bytes = |key| {
                let value = field(&text, key).and_then(|v| v.trim().parse::<u64>().ok());
                value.unwrap_or(0)
            };
            let now = (bytes("read_bytes"), bytes("write_bytes"));
            if let Some(before) = self.disk.get(&member.pid) {
                let read = now.0.saturating_sub(before.0);
                let written = now.1.saturating_sub(before.1);
                if read + written > 0 {
                    events.push(Event::Disk {
                        who: Who::pid(member.pid),
                        read,
                        written,
                    });
                }
            }
            disk.insert(member.pid, now);
        }
        self.disk = disk;
    }

    fn scan_traffic(&mut self, census: &mut Census, events: &mut Vec<Event>) {
        let connections = netlink::tcp();
        let holder = |inode| self.descriptors.sockets.get(&inode).copied();
        // Who is at the other end of a connection within this computer.
        let by_ends: HashMap<_, u64> = connections
            .iter()
            .map(|c| ((c.local, c.peer), c.inode))
            .collect();
        let mut traffic = HashMap::new();
        for c in &connections {
            traffic.insert(c.inode, (c.sent, c.received));
            let Some(pid) = holder(c.inode) else {
                continue;
            };
            let before = self.traffic.get(&c.inode);
            let sent = before.map_or(0, |b| c.sent.saturating_sub(b.0));
            let received = before.map_or(0, |b| c.received.saturating_sub(b.1));
            let other = by_ends.get(&(c.peer, c.local)).and_then(|&i| holder(i));
            if let Some(other) = other {
                census.links.push((pid, other));
                if sent > 0 {
                    events.push(Event::Talk {
                        from: Who::pid(pid),
                        to: Who::pid(other),
                        bytes: sent,
                    });
                }
            } else if !c.peer.ip().is_loopback() {
                census.peers.push((pid, c.peer.ip(), c.peer.port()));
                if sent + received > 0 {
                    events.push(Event::Network {
                        who: Who::pid(pid),
                        peer: c.peer.ip(),
                        port: c.peer.port(),
                        sent,
                        received,
                    });
                }
            }
        }
        self.traffic = traffic;
    }

    /// Adds the connections made by pipes and Unix sockets.
    fn links(&self, census: &mut Census) {
        for (own, peer) in &self.unix {
            let sockets = &self.descriptors.sockets;
            if let (Some(&a), Some(&b)) = (sockets.get(own), sockets.get(peer)) {
                census.links.push((a, b));
            }
        }
        for holders in self.descriptors.pipes.values() {
            if let Some((&first, rest)) = holders.split_first() {
                census
                    .links
                    .extend(rest.iter().map(|&other| (first, other)));
            }
        }
        for link in &mut census.links {
            *link = (link.0.min(link.1), link.0.max(link.1));
        }
        census.links.retain(|(a, b)| a != b);
        census.links.sort_unstable();
        census.links.dedup();
    }
}

/// Files that say something about what a program does. Libraries and the
/// kernel's virtual files would drown them out.
pub fn is_interesting(path: &str) -> bool {
    path.starts_with('/')
        && !["/proc/", "/sys/", "/dev/", "/memfd:"]
            .iter()
            .any(|start| path.starts_with(start))
        && !path.ends_with(".so")
        && !path.contains(".so.")
}

/// Reads until the web is closed.
pub fn run(mut collector: Collector, sender: SyncSender<Message>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        let (census, events) = collector.read();
        // If the screen cannot keep up, this reading is dropped.
        let _ = sender.try_send(Message::Census(census));
        for event in events {
            let _ = sender.try_send(Message::Event(event));
        }
        let wait = ROUND.max(started.elapsed() * PATIENCE);
        let resting = Instant::now();
        while resting.elapsed() < wait && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stat() {
        let line = "42 (a (b)) S 7 1 1 0 -1 2097152 0 0 0 0 30 12 0 0 20 0 1 0 99 0 \
                    250 0 0 0 0 0 0 0 0 0 0 0 0 0 17 3 0 0";
        let stat = parse_stat(line).unwrap();
        assert_eq!(
            (stat.name.as_str(), stat.ppid, stat.ticks),
            ("a (b)", 7, 42)
        );
        assert_eq!((stat.start, stat.pages, stat.core), (99, 250, 3));
        assert!(stat.kernel_thread);
    }

    #[test]
    fn leaves_out_libraries_and_virtual_files() {
        assert!(is_interesting("/home/a/notes.txt"));
        for path in [
            "/usr/lib/libc.so.6",
            "/proc/1/stat",
            "pipe:[4]",
            "/dev/null",
        ] {
            assert!(!is_interesting(path), "{path}");
        }
    }

    #[test]
    fn notices_our_own_reading_of_a_file() {
        use std::io::Read;
        let path = std::env::temp_dir().join(format!("neops-web-{}", std::process::id()));
        fs::write(&path, [7; 5000]).unwrap();
        let member = |pid| Member {
            pid,
            ppid: 0,
            program: String::new(),
            cpu_percent: 0.0,
            core: 0,
            rss_kib: 0,
        };
        let mut collector = Collector::new();
        let mut file = fs::File::open(&path).unwrap();
        let me = [member(std::process::id())];
        collector.scan_descriptors(&me, &mut Vec::new());
        collector.round = 1;
        file.read_exact(&mut [0; 3000]).unwrap();
        let mut events = Vec::new();
        collector.scan_descriptors(&me, &mut events);
        fs::remove_file(&path).unwrap();
        let name = path.to_string_lossy();
        assert!(events.iter().any(|e| matches!(e,
            Event::File { path, write: false, bytes: 3000, .. } if *path == *name)));
    }
}
