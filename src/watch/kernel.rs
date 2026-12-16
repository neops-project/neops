//! What only root may watch: every file access, through fanotify, and every
//! signal and new or ended process, through the kernel's tracing.
//!
//! Both only observe. No access is ever held up, the tracing runs in a private
//! instance, and everything is removed when the web is closed.

use std::collections::HashSet;
use std::ffi::{c_char, CString};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::collect::is_interesting;
use super::events::{Event, Message, Who};
use crate::process::{field, read_lossy, sanitize};
use crate::system;

const O_NONBLOCK: i32 = 0o4000;
const PAUSE: Duration = Duration::from_millis(40);

const FAN_CLOEXEC: u32 = 1;
const FAN_NONBLOCK: u32 = 2;
const FAN_MARK_ADD: u32 = 1;
const FAN_MARK_FILESYSTEM: u32 = 0x100;
const FAN_ACCESS: u64 = 1;
const FAN_MODIFY: u64 = 2;
const FAN_OPEN: u64 = 0x20;
/// The size of `struct fanotify_event_metadata`.
const RECORD: usize = 24;

pub fn is_root() -> bool {
    extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: takes no arguments and cannot fail.
    unsafe { geteuid() == 0 }
}

/// One entry of what fanotify delivers.
#[derive(Debug, PartialEq)]
struct Record {
    mask: u64,
    /// An open descriptor of the file, which we have to close; -1 for none.
    fd: i32,
    pid: i32,
}

fn parse_records(bytes: &[u8]) -> Vec<Record> {
    let mut records = Vec::new();
    let mut at = 0;
    while at + RECORD <= bytes.len() {
        let four = |from: usize| -> [u8; 4] { bytes[at + from..at + from + 4].try_into().unwrap() };
        let length = u32::from_ne_bytes(four(0)) as usize;
        if length < RECORD || at + length > bytes.len() {
            break;
        }
        records.push(Record {
            mask: u64::from_ne_bytes(bytes[at + 8..at + 16].try_into().unwrap()),
            fd: i32::from_ne_bytes(four(16)),
            pid: i32::from_ne_bytes(four(20)),
        });
        at += length;
    }
    records
}

/// Starts watching every filesystem on a disk.
fn watch_files() -> io::Result<File> {
    extern "C" {
        fn fanotify_init(flags: u32, event_flags: u32) -> i32;
        fn fanotify_mark(fd: i32, flags: u32, mask: u64, dir: i32, path: *const c_char) -> i32;
    }
    // SAFETY: only numbers are passed.
    let fd = unsafe { fanotify_init(FAN_CLOEXEC | FAN_NONBLOCK, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor was just created and belongs to us.
    let group = unsafe { File::from_raw_fd(fd) };
    let mut watched = 0;
    for mount in system::mounts() {
        let Ok(path) = CString::new(std::ffi::OsStr::new(&mount.path).as_bytes()) else {
            continue;
        };
        // SAFETY: the path ends in zero; -100 means the current directory.
        let result = unsafe {
            fanotify_mark(
                group.as_raw_fd(),
                FAN_MARK_ADD | FAN_MARK_FILESYSTEM,
                FAN_ACCESS | FAN_MODIFY | FAN_OPEN,
                -100,
                path.as_ptr(),
            )
        };
        if result == 0 {
            watched += 1;
        }
    }
    if watched == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(group)
}

/// Whether neops itself did something.
fn is_ours(pid: u32) -> bool {
    pid == std::process::id()
}

fn name_of(pid: u32) -> String {
    let name = read_lossy(&format!("/proc/{pid}/comm")).unwrap_or_default();
    sanitize(&name)
}

fn read_files(mut group: File, sender: SyncSender<Message>, stop: Arc<AtomicBool>) {
    let mut buffer = [0; 16 * 1024];
    while !stop.load(Ordering::Relaxed) {
        // Collect for a moment, so that repeated accesses are reported once.
        thread::sleep(PAUSE);
        let mut seen = HashSet::new();
        for _ in 0..32 {
            let Ok(length @ 1..) = group.read(&mut buffer) else {
                break;
            };
            for record in parse_records(&buffer[..length]) {
                if record.fd < 0 {
                    continue;
                }
                // SAFETY: fanotify hands each descriptor to us, to be closed.
                let file = unsafe { OwnedFd::from_raw_fd(record.fd) };
                let pid = record.pid as u32;
                if is_ours(pid) {
                    continue;
                }
                let Ok(path) = fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())) else {
                    continue;
                };
                let path = sanitize(&path.to_string_lossy());
                let write = record.mask & FAN_MODIFY != 0;
                if is_interesting(&path) && seen.len() < 100 {
                    seen.insert((pid, path, write));
                }
            }
        }
        for (pid, path, write) in seen {
            let who = Who {
                pid,
                name: name_of(pid),
            };
            let _ = sender.try_send(Message::Event(Event::File {
                who,
                path,
                write,
                bytes: 0,
            }));
        }
    }
}

/// The text of `key=` in a trace line, up to the next key.
fn value<'a>(fields: &'a str, key: &str, next: &str) -> Option<&'a str> {
    let start = fields.find(key)? + key.len();
    let rest = &fields[start..];
    Some(&rest[..rest.find(next).unwrap_or(rest.len())])
}

fn number(fields: &str, key: &str) -> Option<i64> {
    value(fields, key, " ")?.parse().ok()
}

/// A line of `trace_pipe`, such as
/// `bash-12  [003] d..2.  5.1: signal_generate: sig=15 ... comm=x pid=9 ...`.
fn parse_trace(line: &str) -> Option<Event> {
    let cpu = line.find(" [")?;
    let (task, task_pid) = line[..cpu].trim().rsplit_once('-')?;
    let actor = Who {
        pid: task_pid.parse().ok()?,
        name: sanitize(task),
    };
    let rest = &line[cpu..];
    let after = |event: &str| {
        let start = rest.find(event)? + event.len();
        // A space in front lets every key be found the same way.
        Some(format!(" {}", &rest[start..]))
    };
    let who = |fields: &str, name: &str, pid: &str, next: &str| {
        Some(Who {
            pid: number(fields, pid)? as u32,
            name: sanitize(value(fields, name, next)?),
        })
    };

    if let Some(fields) = after(": signal_generate:") {
        // Codes up to 0 were sent by a program, others by the kernel itself.
        let from_program = number(&fields, " code=")? <= 0;
        Some(Event::Signal {
            from: from_program.then_some(actor),
            to: who(&fields, " comm=", " pid=", " pid=")?,
            signal: number(&fields, " sig=")? as u32,
        })
    } else if let Some(fields) = after(": sched_process_fork:") {
        Some(Event::Fork {
            parent: who(&fields, " comm=", " pid=", " pid=")?,
            child: who(&fields, " child_comm=", " child_pid=", " child_pid=")?,
        })
    } else if let Some(fields) = after(": sched_process_exec:") {
        let path = value(&fields, " filename=", " pid=")?;
        Some(Event::Exec {
            who: Who {
                pid: number(&fields, " pid=")? as u32,
                name: sanitize(path.rsplit('/').next().unwrap_or(path)),
            },
        })
    } else if let Some(fields) = after(": sched_process_exit:") {
        Some(Event::Exit {
            who: who(&fields, " comm=", " pid=", " pid=")?,
        })
    } else {
        None
    }
}

/// The process a thread belongs to; the number itself if it is gone already.
fn process_of(thread: u32) -> u32 {
    read_lossy(&format!("/proc/{thread}/status"))
        .and_then(|status| field(&status, "Tgid")?.trim().parse().ok())
        .unwrap_or(thread)
}

/// Replaces thread numbers by process numbers, and leaves out new threads and
/// what concerns only neops.
fn tidy(event: Event) -> Option<Event> {
    let process = |who: Who| Who {
        pid: process_of(who.pid),
        ..who
    };
    Some(match event {
        Event::Signal { from, to, signal } => {
            let (from, to) = (from.map(process), process(to));
            if is_ours(to.pid) {
                return None;
            }
            Event::Signal { from, to, signal }
        }
        Event::Fork { parent, child } => {
            let parent = process(parent);
            if process_of(child.pid) != child.pid || is_ours(parent.pid) {
                return None;
            }
            Event::Fork { parent, child }
        }
        Event::Exec { who } if !is_ours(who.pid) => Event::Exec { who },
        Event::Exit { who } if !is_ours(who.pid) => Event::Exit { who },
        _ => return None,
    })
}

const EVENTS: [&str; 4] = [
    "signal/signal_generate",
    "sched/sched_process_fork",
    "sched/sched_process_exec",
    "sched/sched_process_exit",
];

/// A private set of trace buffers, removed again when dropped.
struct Trace {
    directory: PathBuf,
    pipe: Option<File>,
}

impl Trace {
    fn start() -> io::Result<Trace> {
        let instances = ["/sys/kernel/tracing", "/sys/kernel/debug/tracing"]
            .iter()
            .map(|root| PathBuf::from(root).join("instances"))
            .find(|path| path.is_dir())
            .ok_or_else(|| io::Error::other("kernel tracing is not available"))?;
        // Remove what an earlier run left behind if it was killed.
        for entry in fs::read_dir(&instances)?.flatten() {
            let name = entry.file_name();
            let gone = name
                .to_string_lossy()
                .strip_prefix("neops-")
                .and_then(|rest| rest.split('-').next())
                .is_some_and(|pid| !PathBuf::from("/proc").join(pid).exists());
            if gone {
                let _ = fs::remove_dir(entry.path());
            }
        }
        let directory = instances.join(format!("neops-{}", std::process::id()));
        fs::create_dir(&directory)?;
        let mut trace = Trace {
            directory,
            pipe: None,
        };
        for event in EVENTS {
            fs::write(
                trace.directory.join("events").join(event).join("enable"),
                "1",
            )?;
        }
        trace.pipe = Some(
            fs::OpenOptions::new()
                .read(true)
                .custom_flags(O_NONBLOCK)
                .open(trace.directory.join("trace_pipe"))?,
        );
        Ok(trace)
    }

    fn read(mut self, sender: SyncSender<Message>, stop: Arc<AtomicBool>) {
        let mut buffer = [0; 64 * 1024];
        let mut text = String::new();
        while !stop.load(Ordering::Relaxed) {
            thread::sleep(PAUSE);
            let Some(pipe) = &mut self.pipe else {
                return;
            };
            for _ in 0..32 {
                let Ok(length @ 1..) = pipe.read(&mut buffer) else {
                    break;
                };
                text.push_str(&String::from_utf8_lossy(&buffer[..length]));
            }
            // The last line may not be complete yet.
            let complete = text.rfind('\n').map_or(0, |at| at + 1);
            for line in text[..complete].lines() {
                if let Some(event) = parse_trace(line).and_then(tidy) {
                    let _ = sender.try_send(Message::Event(event));
                }
            }
            text.drain(..complete);
        }
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        let _ = fs::write(self.directory.join("tracing_on"), "0");
        // The directory cannot be removed while the pipe is open.
        self.pipe = None;
        let _ = fs::remove_dir(&self.directory);
    }
}

/// Whether a source could be started, and why not.
pub type Status = Result<(), String>;

pub struct Kernel {
    pub files: Status,
    pub signals: Status,
    pub threads: Vec<JoinHandle<()>>,
}

pub fn start(sender: &SyncSender<Message>, stop: &Arc<AtomicBool>) -> Kernel {
    let mut kernel = Kernel {
        files: Err("needs sudo".to_string()),
        signals: Err("needs sudo".to_string()),
        threads: Vec::new(),
    };
    if !is_root() {
        return kernel;
    }
    let shared = || (sender.clone(), stop.clone());
    kernel.files = watch_files().map_err(|e| e.to_string()).map(|group| {
        let (sender, stop) = shared();
        kernel
            .threads
            .push(thread::spawn(move || read_files(group, sender, stop)));
    });
    kernel.signals = Trace::start().map_err(|e| e.to_string()).map(|trace| {
        let (sender, stop) = shared();
        kernel
            .threads
            .push(thread::spawn(move || trace.read(sender, stop)));
    });
    kernel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_trace_lines() {
        let who = |pid, name: &str| Who {
            pid,
            name: name.to_string(),
        };
        let line = "  my-shell 2-1234    [003] d..2.  5.1: signal_generate: \
                    sig=15 errno=0 code=0 comm=sleep pid=99 grp=1 res=0";
        assert_eq!(
            parse_trace(line),
            Some(Event::Signal {
                from: Some(who(1234, "my-shell 2")),
                to: who(99, "sleep"),
                signal: 15
            })
        );
        let kernel = line.replace("code=0", "code=128");
        assert!(matches!(
            parse_trace(&kernel),
            Some(Event::Signal { from: None, .. })
        ));
        let fork = "bash-7 [000] ..... 6.0: sched_process_fork: comm=bash pid=7 \
                    child_comm=bash child_pid=8";
        assert_eq!(
            parse_trace(fork),
            Some(Event::Fork {
                parent: who(7, "bash"),
                child: who(8, "bash")
            })
        );
        let exec = "bash-8 [000] ..... 6.0: sched_process_exec: filename=/usr/bin/ls \
                    pid=8 old_pid=8";
        assert_eq!(parse_trace(exec), Some(Event::Exec { who: who(8, "ls") }));
        let exit = "ls-8 [000] ..... 6.0: sched_process_exit: comm=ls pid=8 prio=120";
        assert_eq!(parse_trace(exit), Some(Event::Exit { who: who(8, "ls") }));
        assert_eq!(parse_trace("# tracer: nop"), None);
    }

    #[test]
    fn reads_fanotify_records() {
        let mut bytes = Vec::new();
        bytes.extend(24u32.to_ne_bytes());
        bytes.extend([3, 0]);
        bytes.extend(24u16.to_ne_bytes());
        bytes.extend(FAN_MODIFY.to_ne_bytes());
        bytes.extend(7i32.to_ne_bytes());
        bytes.extend(42i32.to_ne_bytes());
        bytes.extend([1, 2, 3]);
        let expected = Record {
            mask: FAN_MODIFY,
            fd: 7,
            pid: 42,
        };
        assert_eq!(parse_records(&bytes), [expected]);
    }
}
