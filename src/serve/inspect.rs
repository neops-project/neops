//! One process up close: what each of its threads is doing right now, and what
//! it holds open.

use std::collections::HashMap;
use std::fs;

use super::{anon, calls, json};
use crate::process::{self, read_lossy, sanitize, TICKS_PER_SECOND};
use crate::sockets;

const THREADS: usize = 200;
const DESCRIPTORS: usize = 200;
const CHILDREN: usize = 60;

/// What sockets lead to, by their number.
#[derive(Default)]
pub struct Sockets(HashMap<u64, (&'static str, String)>);

impl Sockets {
    pub fn read() -> Self {
        let mut found = HashMap::new();
        for s in sockets::read() {
            let text = match s.state {
                sockets::State::Listening => {
                    format!("{} port {} (waiting)", s.protocol, s.local.port())
                }
                _ if s.remote.port() == 0 => format!("{} port {}", s.protocol, s.local.port()),
                _ => format!("{} {}", s.protocol, s.remote),
            };
            found.insert(s.inode, ("network", text));
        }
        // Sockets between programs on this machine.
        let local = read_lossy("/proc/net/unix").unwrap_or_default();
        for line in local.lines().skip(1) {
            let words: Vec<&str> = line.split_whitespace().collect();
            let Some(inode) = words.get(6).and_then(|w| w.parse().ok()) else {
                continue;
            };
            let text = words.get(7).map_or_else(
                || "another program".to_string(),
                |path| format!("socket {}", anon::relative(sanitize(path))),
            );
            found.insert(inode, ("local", text));
        }
        Sockets(found)
    }

    /// What the target of a link in `/proc/<pid>/fd` is: its kind and a name.
    pub fn describe(&self, link: &str) -> (&'static str, String) {
        let inode = |kind: &str| {
            link.strip_prefix(kind)?
                .strip_suffix(']')?
                .parse::<u64>()
                .ok()
        };
        if let Some(inode) = inode("socket:[") {
            return self
                .0
                .get(&inode)
                .cloned()
                .unwrap_or_else(|| ("network", "a socket".to_string()));
        }
        if inode("pipe:[").is_some() {
            return ("pipe", "a pipe".to_string());
        }
        if let Some(kind) = link.strip_prefix("anon_inode:") {
            let name = match kind.trim_matches(['[', ']']) {
                "eventpoll" => "an event watcher",
                "eventfd" => "a wake-up counter",
                "timerfd" => "a timer",
                "signalfd" => "signals",
                "io_uring" => "a queue of requests (io_uring)",
                "inotify" => "a watch on files",
                "pidfd" => "another process",
                other => return ("other", sanitize(other)),
            };
            return ("other", name.to_string());
        }
        let kind = if link.starts_with("/dev/") {
            "device"
        } else {
            "file"
        };
        (kind, sanitize(link))
    }

    /// What descriptor `fd` of a process or thread leads to.
    pub fn target(&self, pid: u32, fd: u64) -> Option<(&'static str, String)> {
        let link = fs::read_link(format!("/proc/{pid}/fd/{fd}")).ok()?;
        Some(self.describe(&link.to_string_lossy()))
    }

    /// What an event watcher waits for, such as `3 network, 1 timer`.
    fn watched(&self, pid: u32, fd: u64) -> String {
        let info = read_lossy(&format!("/proc/{pid}/fdinfo/{fd}")).unwrap_or_default();
        let mut kinds: Vec<(String, usize)> = Vec::new();
        for line in info.lines() {
            let Some(rest) = line.strip_prefix("tfd:") else {
                continue;
            };
            let Some(watched) = rest.split_whitespace().next().and_then(|w| w.parse().ok()) else {
                continue;
            };
            let Some((kind, text)) = self.target(pid, watched) else {
                continue;
            };
            let kind = match kind {
                "network" => "network connections",
                "local" => "local sockets",
                "pipe" => "pipes",
                "file" => "files",
                "device" => "devices",
                _ => &text,
            };
            match kinds.iter_mut().find(|k| k.0 == kind) {
                Some(k) => k.1 += 1,
                None => kinds.push((kind.to_string(), 1)),
            }
        }
        let parts: Vec<String> = kinds
            .into_iter()
            .map(|(kind, count)| {
                if count == 1 {
                    kind
                } else {
                    format!("{count} × {kind}")
                }
            })
            .collect();
        parts.join(", ")
    }
}

/// The number and arguments from `/proc/<pid>/syscall`.
fn parse_call(text: &str) -> Option<(u64, [u64; 6])> {
    let mut words = text.split_whitespace();
    let number = words.next()?.parse().ok()?;
    let mut arguments = [0; 6];
    for argument in &mut arguments {
        *argument = u64::from_str_radix(words.next()?.strip_prefix("0x")?, 16).ok()?;
    }
    Some((number, arguments))
}

/// Calls whose first argument is the descriptor they work on.
fn works_on_descriptor(call: &str) -> bool {
    [
        "read",
        "write",
        "pread64",
        "pwrite64",
        "readv",
        "writev",
        "recvfrom",
        "recvmsg",
        "recvmmsg",
        "sendto",
        "sendmsg",
        "sendmmsg",
        "accept",
        "accept4",
        "connect",
        "fsync",
        "fdatasync",
        "flock",
        "ioctl",
        "getdents64",
    ]
    .contains(&call)
}

struct Thread {
    id: u32,
    name: String,
    state: char,
    ticks: u64,
    core: u64,
}

fn thread(pid: u32, id: u32) -> Option<Thread> {
    let stat = read_lossy(&format!("/proc/{pid}/task/{id}/stat"))?;
    let (open, close) = (stat.find('(')?, stat.rfind(')')?);
    let fields: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
    let number = |i: usize| fields.get(i)?.parse::<u64>().ok();
    Some(Thread {
        id,
        name: sanitize(stat.get(open + 1..close)?),
        state: fields.first()?.chars().next()?,
        ticks: number(11)? + number(12)?,
        core: number(36)?,
    })
}

/// A thread with what it waits for, and in root mode which call it is in.
fn thread_json(pid: u32, t: &Thread, sockets: &Sockets) -> String {
    let wchan = read_lossy(&format!("/proc/{pid}/task/{}/wchan", t.id)).unwrap_or_default();
    let call = read_lossy(&format!("/proc/{pid}/task/{}/syscall", t.id))
        .and_then(|text| parse_call(&text));
    let mut kind = "";
    let mut target = String::new();
    let name = call.map(|(number, arguments)| {
        let name = calls::name(number).map_or_else(|| format!("call {number}"), String::from);
        if works_on_descriptor(&name) {
            if let Some(found) = sockets.target(pid, arguments[0]) {
                (kind, target) = found;
            }
        } else if name.starts_with("epoll") {
            (kind, target) = ("watcher", sockets.watched(pid, arguments[0]));
        }
        name
    });
    json::list([
        t.id.to_string(),
        json::string(&t.name),
        json::string(&t.state.to_string()),
        json::number(t.ticks as f64 / TICKS_PER_SECOND as f64),
        t.core.to_string(),
        json::string(&sanitize(wchan.trim())),
        json::string(&name.unwrap_or_default()),
        json::string(kind),
        json::string(&target),
    ])
}

pub fn comm(pid: u32) -> String {
    sanitize(
        read_lossy(&format!("/proc/{pid}/comm"))
            .unwrap_or_default()
            .trim(),
    )
}

fn link(pid: u32, name: &str) -> String {
    fs::read_link(format!("/proc/{pid}/{name}"))
        .map_or_else(|_| String::new(), |path| sanitize(&path.to_string_lossy()))
}

/// The fields of the snapshot, or `None` if there is no such process.
pub fn read(pid: u32) -> Option<Vec<(&'static str, String)>> {
    let uptime = process::uptime_seconds();
    let p = process::read_process(pid, uptime)?;
    let sockets = Sockets::read();
    let users = process::user_names();
    let user = users.get(&p.uid).cloned().unwrap_or(p.uid.to_string());

    let tasks: Vec<u32> = fs::read_dir(format!("/proc/{pid}/task"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .collect();
    let mut threads: Vec<Thread> = tasks.iter().filter_map(|&id| thread(pid, id)).collect();
    let thread_count = threads.len();
    threads.sort_by_key(|t| (std::cmp::Reverse(t.ticks), t.id));
    let threads = json::list(
        threads
            .iter()
            .take(THREADS)
            .map(|t| thread_json(pid, t, &sockets)),
    );

    let mut children: Vec<u32> = tasks
        .iter()
        .filter_map(|id| read_lossy(&format!("/proc/{pid}/task/{id}/children")))
        .flat_map(|list| {
            list.split_whitespace()
                .filter_map(|c| c.parse().ok())
                .collect::<Vec<u32>>()
        })
        .collect();
    children.sort_unstable();
    let children = json::list(children.into_iter().take(CHILDREN).filter_map(|child| {
        let c = process::read_process(child, uptime)?;
        let age = uptime - c.start_time as f64 / TICKS_PER_SECOND as f64;
        Some(json::list([
            child.to_string(),
            json::string(&comm(child)),
            json::number(age.max(0.0)),
            json::string(&anon::command(&c.command, &comm(child))),
        ]))
    }));

    let entries = fs::read_dir(format!("/proc/{pid}/fd"));
    let open = entries.is_ok();
    let mut descriptors: Vec<u64> = entries
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .collect();
    descriptors.sort_unstable();
    let descriptor_count = descriptors.len();
    let files = json::list(descriptors.into_iter().take(DESCRIPTORS).filter_map(|fd| {
        let (kind, text) = sockets.target(pid, fd)?;
        Some(json::list([
            fd.to_string(),
            json::string(kind),
            json::string(&text),
        ]))
    }));

    let age = uptime - p.start_time as f64 / TICKS_PER_SECOND as f64;
    Some(vec![
        ("pid", pid.to_string()),
        ("started", p.start_time.to_string()),
        ("name", json::string(&comm(pid))),
        (
            "command",
            json::string(&anon::command(&p.command, &comm(pid))),
        ),
        ("exe", json::string(&link(pid, "exe"))),
        ("cwd", json::string(&link(pid, "cwd"))),
        ("user", json::string(&user)),
        ("state", json::string(&p.state.to_string())),
        ("age", json::number(age.max(0.0))),
        ("cpuSeconds", p.cpu_seconds.to_string()),
        ("memory", p.rss_kib.to_string()),
        ("open", open.to_string()),
        (
            "parent",
            json::list([p.ppid.to_string(), json::string(&comm(p.ppid))]),
        ),
        ("children", children),
        ("threads", threads),
        ("threadCount", thread_count.to_string()),
        ("files", files),
        ("fileCount", descriptor_count.to_string()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_current_call() {
        let text = "0 0x3 0x7f10 0x1000 0x0 0x0 0x0 0x7ffd 0x7f20\n";
        assert_eq!(parse_call(text), Some((0, [3, 0x7f10, 0x1000, 0, 0, 0])));
        assert_eq!(parse_call("running\n"), None);
        assert_eq!(parse_call("-1 0x7ffd 0x7f20\n"), None);
    }

    #[test]
    fn names_what_descriptors_lead_to() {
        let sockets = Sockets(HashMap::from([(7, ("network", "tcp 1.2.3.4:443".into()))]));
        let of = |link| sockets.describe(link);
        assert_eq!(of("socket:[7]"), ("network", "tcp 1.2.3.4:443".to_string()));
        assert_eq!(of("pipe:[9]"), ("pipe", "a pipe".to_string()));
        assert_eq!(
            of("anon_inode:[eventpoll]"),
            ("other", "an event watcher".to_string())
        );
        assert_eq!(of("/dev/null"), ("device", "/dev/null".to_string()));
        assert_eq!(of("/etc/hosts"), ("file", "/etc/hosts".to_string()));
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn tells_what_a_thread_is_waiting_in() {
        use std::process::{Command, Stdio};
        // The shell's own `read` waits in the call `read`; a newer `cat` would
        // use `splice` on a pipe.
        let mut child = Command::new("sh")
            .args(["-c", "read line"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let readable = fs::read(format!("/proc/{}/syscall", child.id())).is_ok();
        let fields = read(child.id()).unwrap();
        child.kill().unwrap();
        child.wait().unwrap();
        // Some systems do not allow this even for one's own children.
        if readable {
            let threads = &fields.iter().find(|f| f.0 == "threads").unwrap().1;
            assert!(threads.contains(r#""read","pipe","a pipe""#), "{threads}");
        }
    }

    #[test]
    fn reads_this_process() {
        let fields = read(std::process::id()).unwrap();
        let of = |name: &str| fields.iter().find(|f| f.0 == name).unwrap().1.clone();
        assert_eq!(of("pid"), std::process::id().to_string());
        assert_eq!(of("open"), "true");
        assert!(of("threads").starts_with("[["));
    }
}
