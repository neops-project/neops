//! What one process does, call by call, from the kernel's tracing. Only root
//! may do this. The process is not stopped or slowed down noticeably, and only
//! names, addresses and sizes are kept, never what is read or sent.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::relations::Moved;
use super::{anon, inspect::Sockets};
use super::{calls, json};
use crate::process::{field, read_lossy, sanitize};

const O_NONBLOCK: i32 = 0o4000;
const PAUSE: Duration = Duration::from_millis(50);
/// Tracing stops by itself when nobody has asked for this long.
const UNASKED: Duration = Duration::from_secs(6);
const KEPT: usize = 300;
/// Among this many of the newest entries a repeated one is added up.
const MERGED: usize = 6;
/// Calls that carry file names, which newer kernels print.
const NAMED: [&str; 13] = [
    "sys_enter_open",
    "sys_enter_openat",
    "sys_enter_openat2",
    "sys_enter_execve",
    "sys_enter_execveat",
    "sys_enter_unlink",
    "sys_enter_unlinkat",
    "sys_enter_rmdir",
    "sys_enter_mkdir",
    "sys_enter_mkdirat",
    "sys_enter_rename",
    "sys_enter_renameat",
    "sys_enter_renameat2",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Deed {
    /// `file`, `network`, `local`, `pipe`, `device`, `process` or `other`.
    kind: &'static str,
    verb: &'static str,
    target: String,
    bytes: u64,
    /// Why it did not work, or empty.
    error: &'static str,
}

struct Entry {
    number: u64,
    at: u64,
    count: u32,
    deed: Deed,
}

#[derive(Default)]
struct Log {
    entries: VecDeque<Entry>,
    next: u64,
    /// How often each call was made since the last time it was asked.
    calls: HashMap<&'static str, u64>,
    /// Events the kernel had to drop.
    missed: u64,
    /// Bytes sent and received through each pipe and socket, by its number.
    moved: Moved,
}

impl Log {
    fn add(&mut self, at: u64, deed: Deed) {
        let same = self.entries.iter_mut().rev().take(MERGED).find(|e| {
            (e.deed.verb, &e.deed.target, e.deed.error) == (deed.verb, &deed.target, deed.error)
        });
        if let Some(entry) = same {
            entry.count += 1;
            entry.deed.bytes += deed.bytes;
            entry.at = at;
            return;
        }
        self.next += 1;
        self.entries.push_back(Entry {
            number: self.next,
            at,
            count: 1,
            deed,
        });
        if self.entries.len() > KEPT {
            self.entries.pop_front();
        }
    }
}

/// A line of `trace_pipe` about a call.
#[derive(Debug, PartialEq)]
enum Line {
    Enter(u32, u64, [u64; 6]),
    Exit(u32, u64, i64),
    /// A file name of the call that the thread is in.
    Name(u32, String),
    Lost(u64),
}

/// Such as `bash-12 [003] ..... 5.1: sys_enter: NR 0 (3, 7f, 10, 0, 0, 0)`.
fn parse(line: &str) -> Option<Line> {
    if let Some((_, rest)) = line.split_once("[LOST ") {
        return Some(Line::Lost(rest.split_whitespace().next()?.parse().ok()?));
    }
    let bracket = line.find(" [")?;
    let thread = line[..bracket].trim().rsplit_once('-')?.1.parse().ok()?;
    let event = &line[bracket..];
    let event = &event[event.find(": sys_")? + 2..];
    if let Some(rest) = event.strip_prefix("sys_enter: NR ") {
        let (number, rest) = rest.split_once(" (")?;
        let mut arguments = [0; 6];
        for (into, word) in arguments
            .iter_mut()
            .zip(rest.trim_end_matches(')').split(", "))
        {
            *into = u64::from_str_radix(word, 16).ok()?;
        }
        Some(Line::Enter(thread, number.parse().ok()?, arguments))
    } else if let Some(rest) = event.strip_prefix("sys_exit: NR ") {
        let (number, result) = rest.split_once(" = ")?;
        Some(Line::Exit(
            thread,
            number.parse().ok()?,
            result.trim().parse().ok()?,
        ))
    } else {
        // `sys_openat(dfd: ..., filename: 0x7f.. "/etc/hosts", ...)`
        let start = event.find(" \"")? + 2;
        let length = event[start..].find('"')?;
        Some(Line::Name(thread, sanitize(&event[start..start + length])))
    }
}

/// Why a call failed, for those worth telling.
fn error(result: i64) -> &'static str {
    match -result {
        1 | 13 => "not allowed",
        2 => "not found",
        5 => "read or write error",
        17 => "exists already",
        28 => "no space left",
        32 => "the other side is gone",
        101 | 113 => "cannot be reached",
        104 => "connection reset",
        110 => "timed out",
        111 => "refused",
        _ => "failed",
    }
}

/// What a finished call amounts to; `None` for those not worth telling, such
/// as waiting.
fn deed(
    call: &str,
    arguments: [u64; 6],
    result: i64,
    name: Option<&str>,
    target: &dyn Fn(u64) -> Option<(&'static str, String)>,
    child: &dyn Fn(u64) -> (bool, String),
) -> Option<Deed> {
    let failed = (-4095..0).contains(&result);
    // Nothing there yet, interrupted, or still under way: not a failure.
    if matches!(result, -11 | -4 | -115 | -512 | -516) && call != "connect" {
        return None;
    }
    let on = |fd: u64| target(fd).unwrap_or(("unknown", format!("descriptor {fd}")));
    let made = |kind, verb, target: String, bytes| {
        let error = if failed && result != -115 {
            error(result)
        } else {
            ""
        };
        Some(Deed {
            kind,
            verb,
            target,
            bytes,
            error,
        })
    };
    let moved = if failed { 0 } else { result.max(0) as u64 };
    let named = |otherwise: &str| name.map_or(otherwise.to_string(), str::to_string);
    match call {
        "read" | "pread64" | "readv" | "preadv" | "preadv2" | "recvfrom" | "recvmsg"
        | "recvmmsg" | "write" | "pwrite64" | "writev" | "pwritev" | "pwritev2" | "sendto"
        | "sendmsg" | "sendmmsg" => {
            let (kind, text) = on(arguments[0]);
            // Wake-ups between threads are bookkeeping, not work.
            if kind == "other" {
                return None;
            }
            let verb = match (call.starts_with("recv") || call.contains("read"), kind) {
                (true, "network" | "local") => "received from",
                (false, "network" | "local") => "sent to",
                (true, _) => "read",
                (false, _) => "wrote",
            };
            let bytes = if call.ends_with("mmsg") { 0 } else { moved };
            made(kind, verb, text, bytes)
        }
        "open" | "openat" | "openat2" | "creat" => {
            let found = (!failed).then(|| target(result as u64)).flatten();
            let kind = found.as_ref().map_or("file", |f| f.0);
            let text = name.map(str::to_string).or(found.map(|f| f.1));
            let text = text.unwrap_or_else(|| "a file that is closed again".to_string());
            let verb = if failed { "tried to open" } else { "opened" };
            made(kind, verb, text, 0)
        }
        "connect" => {
            let (kind, text) = on(arguments[0]);
            made(kind, "connected to", text, 0)
        }
        "accept" | "accept4" => {
            let (kind, text) = on(if failed { arguments[0] } else { result as u64 });
            made(kind, "accepted a connection from", text, 0)
        }
        "execve" | "execveat" => made("process", "started the program", named("another one"), 0),
        "clone" | "clone3" | "fork" | "vfork" if result > 0 => {
            let (thread, name) = child(result as u64);
            let verb = if thread {
                "started a thread"
            } else {
                "started a process"
            };
            made("process", verb, format!("{name} ({result})"), 0)
        }
        "kill" | "tkill" | "tgkill" => {
            let (to, signal) = match call {
                "tgkill" => (arguments[1], arguments[2]),
                _ => (arguments[0], arguments[1]),
            };
            if signal == 0 {
                return None;
            }
            let signal = crate::watch::events::signal_name(signal as u32);
            made("process", "sent a signal", format!("{signal} to {to}"), 0)
        }
        "unlink" | "unlinkat" | "rmdir" => made("file", "deleted", named("a file"), 0),
        "rename" | "renameat" | "renameat2" => made("file", "renamed", named("a file"), 0),
        "mkdir" | "mkdirat" => made("file", "made the folder", named("a folder"), 0),
        // Code of a file made ready to run: a library being loaded.
        "mmap" if arguments[2] & 4 != 0 && arguments[3] & 0x20 == 0 && !failed => {
            let (kind, text) = on(arguments[4]);
            made(kind, "loaded code from", text, 0)
        }
        _ => None,
    }
}

/// Which descriptors were seen being opened, so that a file is still known
/// when it was closed again before we could look it up.
#[derive(Default)]
struct Opened(HashMap<u64, (&'static str, String)>);

impl Opened {
    fn note(&mut self, call: &str, arguments: [u64; 6], result: i64, name: Option<&str>) {
        let Ok(number) = u64::try_from(result) else {
            return;
        };
        match call {
            "close" => {
                self.0.remove(&arguments[0]);
            }
            "close_range" => self
                .0
                .retain(|&fd, _| fd < arguments[0] || fd > arguments[1]),
            "open" | "openat" | "openat2" | "creat" => match name {
                Some(name) => {
                    let kind = if name.starts_with("/dev/") {
                        "device"
                    } else {
                        "file"
                    };
                    self.0.insert(number, (kind, name.to_string()));
                }
                None => {
                    self.0.remove(&number);
                }
            },
            // The number now stands for something else.
            "socket" | "accept" | "accept4" | "dup" | "dup2" | "dup3" | "fcntl" => {
                self.0.remove(&number);
            }
            _ => {}
        }
    }
}

/// The process's tracing, removed again when dropped.
struct Instance {
    directory: PathBuf,
    pipe: Option<File>,
}

impl Instance {
    fn start(pid: u32) -> io::Result<Instance> {
        let instances = ["/sys/kernel/tracing", "/sys/kernel/debug/tracing"]
            .iter()
            .map(|root| PathBuf::from(root).join("instances"))
            .find(|path| path.is_dir())
            .ok_or_else(|| io::Error::other("kernel tracing is not available"))?;
        let directory = instances.join(format!("neops-{}-inspect", std::process::id()));
        // One left over from a moment ago.
        let _ = fs::remove_dir(&directory);
        fs::create_dir(&directory)?;
        let mut instance = Instance {
            directory,
            pipe: None,
        };
        let threads: Vec<String> = fs::read_dir(format!("/proc/{pid}/task"))?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        // Only this process, with the threads and children it starts.
        let set = |file: &str, value: &str| fs::write(instance.directory.join(file), value);
        set("set_event_pid", &threads.join(" "))?;
        set("options/event-fork", "1")?;
        set("buffer_size_kb", "2048")?;
        set("events/raw_syscalls/sys_enter/enable", "1")?;
        set("events/raw_syscalls/sys_exit/enable", "1")?;
        for event in NAMED {
            // Not every kernel has these.
            let _ = set(&format!("events/syscalls/{event}/enable"), "1");
        }
        instance.pipe = Some(
            fs::OpenOptions::new()
                .read(true)
                .custom_flags(O_NONBLOCK)
                .open(instance.directory.join("trace_pipe"))?,
        );
        Ok(instance)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = fs::write(self.directory.join("tracing_on"), "0");
        // The directory cannot be removed while the pipe is open.
        self.pipe = None;
        let _ = fs::remove_dir(&self.directory);
    }
}

/// The number of the pipe or socket behind a descriptor.
fn inode(thread: u32, fd: u64) -> Option<u64> {
    let link = fs::read_link(format!("/proc/{thread}/fd/{fd}")).ok()?;
    let link = link.to_string_lossy();
    let inside = link.split_once(":[")?.1.strip_suffix(']')?;
    inside.parse().ok()
}

/// Whether a number is a thread of the process, and its name.
fn born(process: u32, child: u64) -> (bool, String) {
    let status = read_lossy(&format!("/proc/{child}/status")).unwrap_or_default();
    let group = field(&status, "Tgid").and_then(|v| v.trim().parse::<u32>().ok());
    let name = field(&status, "Name").map_or_else(String::new, |v| sanitize(v.trim()));
    (group == Some(process), name)
}

/// Whether a thread belongs to the process, remembered for each.
fn belongs(process: u32, thread: u32, known: &mut HashMap<u32, bool>) -> bool {
    *known.entry(thread).or_insert_with(|| {
        let status = read_lossy(&format!("/proc/{thread}/status")).unwrap_or_default();
        field(&status, "Tgid").and_then(|v| v.trim().parse().ok()) == Some(process)
    })
}

fn follow(
    pid: u32,
    mut instance: Instance,
    log: &Mutex<Log>,
    asked: &Mutex<Instant>,
    stop: &AtomicBool,
    clock: Instant,
) {
    let mut buffer = [0; 64 * 1024];
    let mut text = String::new();
    let mut entered: HashMap<u32, (u64, [u64; 6])> = HashMap::new();
    let mut names: HashMap<u32, String> = HashMap::new();
    let mut known = HashMap::new();
    let mut opened = Opened::default();
    let mut sockets = (Sockets::read(), Instant::now());
    let idle = || {
        asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .elapsed()
            > UNASKED
    };
    while !stop.load(Ordering::Relaxed) && !idle() {
        thread::sleep(PAUSE);
        let Some(pipe) = &mut instance.pipe else {
            return;
        };
        // Bounded, so that a very busy process does not keep us here.
        for _ in 0..32 {
            let Ok(length @ 1..) = pipe.read(&mut buffer) else {
                break;
            };
            text.push_str(&String::from_utf8_lossy(&buffer[..length]));
        }
        // New connections have to be looked up soon, while they still exist.
        if sockets.1.elapsed() > Duration::from_millis(250) && !text.is_empty() {
            sockets = (Sockets::read(), Instant::now());
        }
        let at = clock.elapsed().as_millis() as u64;
        let complete = text.rfind('\n').map_or(0, |end| end + 1);
        let mut log = log.lock().unwrap_or_else(PoisonError::into_inner);
        for line in text[..complete].lines().filter_map(parse) {
            match line {
                Line::Lost(count) => log.missed += count,
                Line::Name(thread, name) => {
                    names.insert(thread, anon::relative(name));
                }
                Line::Enter(thread, number, arguments) => {
                    if !belongs(pid, thread, &mut known) {
                        continue;
                    }
                    if let Some(call) = calls::name(number) {
                        *log.calls.entry(call).or_default() += 1;
                        // These never come back.
                        if call == "exit_group" {
                            let target = format!("process {pid}");
                            log.add(
                                at,
                                Deed {
                                    kind: "process",
                                    verb: "ended",
                                    target,
                                    bytes: 0,
                                    error: "",
                                },
                            );
                        }
                    }
                    entered.insert(thread, (number, arguments));
                }
                Line::Exit(thread, number, result) => {
                    let name = names.remove(&thread);
                    let Some((_, arguments)) = entered.remove(&thread).filter(|e| e.0 == number)
                    else {
                        continue;
                    };
                    let Some(call) = calls::name(number) else {
                        continue;
                    };
                    let target = |fd| {
                        let seen = opened.0.get(&fd).cloned();
                        seen.or_else(|| sockets.0.target(thread, fd))
                    };
                    let child = |id| born(pid, id);
                    let done = deed(call, arguments, result, name.as_deref(), &target, &child);
                    if let Some(deed) = done {
                        if deed.bytes > 0 && matches!(deed.kind, "pipe" | "local") {
                            if let Some(inode) = inode(thread, arguments[0]) {
                                let total = log.moved.entry(inode).or_default();
                                if matches!(deed.verb, "wrote" | "sent to") {
                                    total.0 += deed.bytes;
                                } else {
                                    total.1 += deed.bytes;
                                }
                            }
                        }
                        log.add(at, deed);
                    }
                    opened.note(call, arguments, result, name.as_deref());
                }
            }
        }
        drop(log);
        text.drain(..complete);
    }
}

/// The tracing of one process, on a thread of its own.
pub struct Story {
    pub pid: u32,
    log: Arc<Mutex<Log>>,
    asked: Arc<Mutex<Instant>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    told: Instant,
}

impl Story {
    pub fn start(pid: u32, clock: Instant) -> io::Result<Story> {
        // Watching ourselves would feed on itself.
        if pid == std::process::id() {
            return Err(io::Error::other("neops does not trace itself"));
        }
        let instance = Instance::start(pid)?;
        let log = Arc::new(Mutex::new(Log::default()));
        let asked = Arc::new(Mutex::new(Instant::now()));
        let stop = Arc::new(AtomicBool::new(false));
        let shared = (log.clone(), asked.clone(), stop.clone());
        let thread = thread::spawn(move || {
            follow(pid, instance, &shared.0, &shared.1, &shared.2, clock);
        });
        Ok(Story {
            pid,
            log,
            asked,
            stop,
            thread: Some(thread),
            told: Instant::now(),
        })
    }

    /// Whether it still runs.
    pub fn running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// What went through each pipe and socket since this began.
    pub fn moved(&self) -> Moved {
        let log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        log.moved.clone()
    }

    /// The newest entries, and the calls made since the last time.
    pub fn read(&mut self) -> String {
        *self.asked.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
        let seconds = self.told.elapsed().as_secs_f64();
        self.told = Instant::now();
        let mut log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        let mut counted: Vec<(&str, u64)> = std::mem::take(&mut log.calls).into_iter().collect();
        counted.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let calls = counted
            .into_iter()
            .take(12)
            .map(|(name, n)| json::list([json::string(name), n.to_string()]));
        let entries = log.entries.iter().map(|e| {
            json::list([
                e.number.to_string(),
                e.at.to_string(),
                json::string(e.deed.kind),
                json::string(e.deed.verb),
                json::string(&e.deed.target),
                e.deed.bytes.to_string(),
                e.count.to_string(),
                json::string(e.deed.error),
            ])
        });
        json::object(&[
            ("entries", json::list(entries)),
            ("calls", json::list(calls)),
            ("seconds", json::number(seconds)),
            ("missed", log.missed.to_string()),
        ])
    }
}

impl Drop for Story {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_trace_lines() {
        let line =
            "  my-shell 2-1234    [003] .....  5.1: sys_enter: NR 0 (3, 7f10, 1000, 0, 0, 0)";
        assert_eq!(
            parse(line),
            Some(Line::Enter(1234, 0, [3, 0x7f10, 0x1000, 0, 0, 0]))
        );
        let line = "  cat-7 [000] .....  5.2: sys_exit: NR 257 = -2";
        assert_eq!(parse(line), Some(Line::Exit(7, 257, -2)));
        let line = r#"  cat-7 [000] ..... 5.2: sys_openat(dfd: AT_FDCWD, filename: 0x7f "/a b", flags: 0)"#;
        assert_eq!(parse(line), Some(Line::Name(7, "/a b".to_string())));
        // Older kernels only print where the name is.
        let line = "  cat-7 [000] ..... 5.2: sys_openat(dfd: ffffff9c, filename: 7f10, flags: 0)";
        assert_eq!(parse(line), None);
        assert_eq!(parse("CPU:3 [LOST 12 EVENTS]"), Some(Line::Lost(12)));
    }

    #[test]
    fn says_what_calls_amount_to() {
        let target = |fd| match fd {
            3 => Some(("network", "tcp 1.2.3.4:443".to_string())),
            4 => Some(("file", "/etc/hosts".to_string())),
            5 => Some(("other", "a wake-up counter".to_string())),
            _ => None,
        };
        let child = |_| (false, "ls".to_string());
        let of = |call, fd: u64, result, name| {
            deed(call, [fd, 0, 0, 0, 0, 0], result, name, &target, &child)
                .map(|d| (d.verb, d.target, d.bytes, d.error))
        };
        let text = str::to_string;
        assert_eq!(
            of("recvfrom", 3, 100, None),
            Some(("received from", text("tcp 1.2.3.4:443"), 100, ""))
        );
        assert_eq!(
            of("write", 4, 5, None),
            Some(("wrote", text("/etc/hosts"), 5, ""))
        );
        assert_eq!(
            of("openat", 0, -2, Some("/nope")),
            Some(("tried to open", text("/nope"), 0, "not found"))
        );
        assert_eq!(
            of("openat", 0, 4, None),
            Some(("opened", text("/etc/hosts"), 0, ""))
        );
        // Still connecting is no failure; nothing to read yet is nothing.
        assert_eq!(of("connect", 3, -115, None).unwrap().3, "");
        assert_eq!(of("read", 3, -11, None), None);
        assert_eq!(of("write", 5, 8, None), None);
        assert_eq!(of("epoll_wait", 3, 1, None), None);
        assert_eq!(
            of("clone", 0, 99, None),
            Some(("started a process", text("ls (99)"), 0, ""))
        );
    }

    type Shared = Arc<(Mutex<Log>, Mutex<Instant>, AtomicBool)>;

    /// Follows the lines of a made-up trace, as if this process had made them.
    fn run(lines: &str, name: &str) -> Shared {
        let me = std::process::id();
        let path = std::env::temp_dir().join(format!("neops-trace-{name}-{me}"));
        fs::write(&path, lines).unwrap();
        let instance = Instance {
            directory: path.with_extension("none"),
            pipe: Some(File::open(&path).unwrap()),
        };
        let shared = Arc::new((
            Mutex::new(Log::default()),
            Mutex::new(Instant::now()),
            AtomicBool::new(false),
        ));
        let inside = shared.clone();
        let thread = thread::spawn(move || {
            follow(
                me,
                instance,
                &inside.0,
                &inside.1,
                &inside.2,
                Instant::now(),
            );
        });
        thread::sleep(PAUSE * 6);
        shared.2.store(true, Ordering::Relaxed);
        thread.join().unwrap();
        fs::remove_file(&path).unwrap();
        shared
    }

    /// The whole way from the kernel's lines to the entries.
    #[test]
    #[cfg(target_arch = "x86_64")]
    fn follows_a_trace() {
        let me = std::process::id();
        let line = |event: &str| format!("  test-{me} [000] .....  1.0: {event}\n");
        // openat, read and close; no descriptor 900 exists to be looked up.
        let trace = [
            "sys_enter: NR 257 (ffffff9c, 7f00, 0, 0, 0, 0)",
            "sys_openat(dfd: AT_FDCWD, filename: 0x7f00 \"/etc/made-up\", flags: 0)",
            "sys_exit: NR 257 = 900",
            "sys_enter: NR 0 (384, 7f00, 1000, 0, 0, 0)",
            "sys_exit: NR 0 = 100",
            "sys_enter: NR 3 (384, 0, 0, 0, 0, 0)",
            "sys_exit: NR 3 = 0",
            "sys_enter: NR 0 (384, 7f00, 1000, 0, 0, 0)",
            "sys_exit: NR 0 = 5",
        ];
        let shared = run(&trace.map(line).concat(), "files");
        let log = shared.0.lock().unwrap();
        let found: Vec<(&str, &str, u64)> = log
            .entries
            .iter()
            .map(|e| (e.deed.verb, e.deed.target.as_str(), e.deed.bytes))
            .collect();
        assert_eq!(
            found,
            [
                ("opened", "/etc/made-up", 0),
                ("read", "/etc/made-up", 100),
                // Closed by then, so the name is no longer assumed.
                ("read", "descriptor 900", 5),
            ]
        );
        assert_eq!(log.calls["read"], 2);
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn counts_what_goes_through_local_sockets() {
        use std::os::fd::AsRawFd;
        use std::os::unix::net::UnixStream;
        let me = std::process::id();
        let (a, _b) = UnixStream::pair().unwrap();
        let fd = a.as_raw_fd();
        let line = |event: String| format!("  test-{me} [000] .....  1.0: {event}\n");
        // write and read on it.
        let trace = [
            format!("sys_enter: NR 1 ({fd:x}, 0, 0, 0, 0, 0)"),
            "sys_exit: NR 1 = 7".to_string(),
            format!("sys_enter: NR 0 ({fd:x}, 0, 0, 0, 0, 0)"),
            "sys_exit: NR 0 = 3".to_string(),
        ];
        let shared = run(&trace.map(line).concat(), "sockets");
        let log = shared.0.lock().unwrap();
        assert_eq!(log.moved[&inode(me, fd as u64).unwrap()], (7, 3));
    }

    #[test]
    fn adds_up_repeats() {
        let mut log = Log::default();
        let deed = Deed {
            kind: "file",
            verb: "read",
            target: "/a".to_string(),
            bytes: 10,
            error: "",
        };
        log.add(1, deed.clone());
        log.add(2, deed);
        assert_eq!(log.entries.len(), 1);
        assert_eq!((log.entries[0].count, log.entries[0].deed.bytes), (2, 20));
    }
}
