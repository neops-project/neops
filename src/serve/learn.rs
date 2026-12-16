//! What the tutorial looks at: a few facts about the machine, and the
//! processes its exercises ask the user to start. Like everything here it only
//! reads; the user runs the commands.

use std::fs;

use super::inspect::Sockets;
use super::json;
use crate::process::{self, field, read_lossy, sanitize};

/// The programs the exercises use.
const PRACTICE: [&str; 6] = ["sleep", "yes", "cat", "tail", "python3", "flock"];
const PROCESSES: usize = 60;
const DESCRIPTORS: usize = 8;

fn text(path: &str) -> String {
    sanitize(read_lossy(path).unwrap_or_default().trim())
}

/// The number after `key` on its line of `/proc/stat`.
fn counter(stat: &str, key: &str) -> u64 {
    stat.lines()
        .find_map(|line| {
            line.strip_prefix(key)?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
        .unwrap_or(0)
}

fn machine(user: &str) -> String {
    let stat = read_lossy("/proc/stat").unwrap_or_default();
    let cores = stat
        .lines()
        .filter(|l| l.starts_with("cpu") && l.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
        .count();
    let memory = read_lossy("/proc/meminfo").unwrap_or_default();
    let kib = |key: &str| {
        field(&memory, key)
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let load = read_lossy("/proc/loadavg").unwrap_or_default();
    let words: Vec<&str> = load.split_whitespace().collect();
    // The fourth word is how many tasks could run now, and how many there are.
    let threads = words
        .get(3)
        .and_then(|w| w.split_once('/')?.1.parse::<u64>().ok())
        .unwrap_or(0);
    let processes = fs::read_dir("/proc").map_or(0, |entries| {
        entries
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            })
            .count()
    });
    let program = fs::read_link("/proc/self/exe")
        .map(|p| sanitize(&p.to_string_lossy()))
        .unwrap_or_else(|_| "neops".to_string());
    json::object(&[
        ("kernel", json::string(&text("/proc/sys/kernel/osrelease"))),
        ("host", json::string(&text("/proc/sys/kernel/hostname"))),
        ("user", json::string(user)),
        ("init", json::string(&text("/proc/1/comm"))),
        ("program", json::string(&program)),
        ("cores", cores.to_string()),
        ("memory", kib("MemTotal").to_string()),
        ("available", kib("MemAvailable").to_string()),
        ("free", kib("MemFree").to_string()),
        ("swap", kib("SwapTotal").to_string()),
        (
            "swapUsed",
            (kib("SwapTotal").saturating_sub(kib("SwapFree"))).to_string(),
        ),
        ("uptime", json::number(process::uptime_seconds())),
        (
            "load",
            json::list(words.iter().take(3).map(|w| json::string(w))),
        ),
        ("processes", processes.to_string()),
        ("threads", threads.to_string()),
        ("switches", counter(&stat, "ctxt ").to_string()),
        ("started", counter(&stat, "processes ").to_string()),
    ])
}

/// One process of the user, if it is of a kind the exercises use.
fn practice(pid: u32, uid: u32, sockets: &Sockets) -> Option<String> {
    let name = text(&format!("/proc/{pid}/comm"));
    if !PRACTICE.contains(&name.as_str()) {
        return None;
    }
    let status = read_lossy(&format!("/proc/{pid}/status"))?;
    let number = |key: &str| {
        field(&status, key)
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    if number("Uid") != u64::from(uid) {
        return None;
    }
    let stat = read_lossy(&format!("/proc/{pid}/stat"))?;
    // As always, the first field after the name is field 3.
    let fields: Vec<&str> = stat
        .get(stat.rfind(')')? + 1..)?
        .split_whitespace()
        .collect();
    let value = |at: usize| fields.get(at).and_then(|v| v.parse::<i64>().ok());
    let parent = number("PPid");
    let command = read_lossy(&format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let command = sanitize(&command.replace('\0', " "));

    let mut open: Vec<u64> = fs::read_dir(format!("/proc/{pid}/fd"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .collect();
    open.sort_unstable();
    let files = json::list(open.into_iter().take(DESCRIPTORS).filter_map(|fd| {
        let link = fs::read_link(format!("/proc/{pid}/fd/{fd}")).ok()?;
        let link = link.to_string_lossy();
        let (kind, mut shown) = sockets.describe(&link);
        // Which pipe it is tells who is at the other end.
        if kind == "pipe" {
            shown = sanitize(&link);
        }
        Some(json::list([
            fd.to_string(),
            json::string(kind),
            json::string(&shown),
        ]))
    }));

    Some(json::object(&[
        ("pid", pid.to_string()),
        ("name", json::string(&name)),
        ("command", json::string(&command)),
        ("parent", parent.to_string()),
        (
            "parentName",
            json::string(&text(&format!("/proc/{parent}/comm"))),
        ),
        (
            "state",
            json::string(fields.first().copied().unwrap_or("?")),
        ),
        // In hundredths of a second, for the share since the last look.
        ("ticks", (value(11)? + value(12)?).to_string()),
        ("memory", number("VmRSS").to_string()),
        ("size", number("VmSize").to_string()),
        ("threads", number("Threads").to_string()),
        // Page faults, those that needed the drive included.
        ("faults", (value(7)? + value(9)?).to_string()),
        ("nice", value(16)?.to_string()),
        (
            "cores",
            json::string(field(&status, "Cpus_allowed_list").unwrap_or_default()),
        ),
        ("files", files),
    ]))
}

/// `uid` is the person who uses neops, whose processes the exercises are.
pub fn read(uid: u32) -> String {
    let users = process::user_names();
    let user = users.get(&uid).cloned().unwrap_or(uid.to_string());
    let mut pids: Vec<u32> = fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .collect();
    pids.sort_unstable();
    let sockets = Sockets::read();
    let found = pids
        .into_iter()
        .filter_map(|pid| practice(pid, uid, &sockets))
        .take(PROCESSES);
    let processes = json::list(found);
    json::object(&[("machine", machine(&user)), ("processes", processes)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn reads_counters() {
        let stat = "cpu 1 2\nctxt 42\nprocesses 7\n";
        assert_eq!(counter(stat, "ctxt "), 42);
        assert_eq!(counter(stat, "processes "), 7);
        assert_eq!(counter(stat, "nothing "), 0);
    }

    #[test]
    fn finds_what_an_exercise_started() {
        let mut child = Command::new("sleep").arg("73").spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        // SAFETY: only returns a number.
        let uid = {
            extern "C" {
                fn getuid() -> u32;
            }
            unsafe { getuid() }
        };
        let found = read(uid);
        let other = read(uid.wrapping_add(1));
        child.kill().unwrap();
        child.wait().unwrap();
        let line = format!(
            "\"pid\":{},\"name\":\"sleep\",\"command\":\"sleep 73\"",
            child.id()
        );
        assert!(found.contains(&line), "{found}");
        assert!(found.contains("\"cores\":\""));
        // Another user is not told about it.
        assert!(!other.contains(&line));
    }
}
