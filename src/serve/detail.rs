//! Everything about one program, read when it is looked at.

use std::fs;

use super::inspect::comm;
use super::{anon, json};
use crate::process::{self, read_lossy, sanitize, Process, TICKS_PER_SECOND};
use crate::{files, sockets};

const PROCESSES: usize = 40;
const FILES: usize = 60;
const CONNECTIONS: usize = 60;
const THREADS: usize = 48;

/// Where a link such as `/proc/<pid>/cwd` leads; empty if we may not look.
fn link(pid: u32, name: &str) -> String {
    fs::read_link(format!("/proc/{pid}/{name}"))
        .map_or_else(|_| String::new(), |path| sanitize(&path.to_string_lossy()))
}

struct Thread {
    id: u32,
    name: String,
    /// CPU time used so far.
    ticks: u64,
    state: String,
    /// The processor it last ran on.
    core: u64,
}

fn threads(pid: u32) -> Vec<Thread> {
    let Ok(entries) = fs::read_dir(format!("/proc/{pid}/task")) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let id = entry.file_name().to_str()?.parse().ok()?;
            let stat = read_lossy(&format!("/proc/{pid}/task/{id}/stat"))?;
            let (open, close) = (stat.find('(')?, stat.rfind(')')?);
            let fields: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
            let ticks = |i: usize| fields.get(i)?.parse::<u64>().ok();
            Some(Thread {
                id,
                name: sanitize(stat.get(open + 1..close)?),
                ticks: ticks(11)? + ticks(12)?,
                state: fields.first()?.to_string(),
                core: ticks(36)?,
            })
        })
        .collect()
}

pub fn read(name: &str, pids: &[u32]) -> String {
    let uptime = process::uptime_seconds();
    let users = process::user_names();
    let mut processes: Vec<Process> = pids
        .iter()
        .filter_map(|&pid| process::read_process(pid, uptime))
        .collect();
    processes.sort_by_key(|p| std::cmp::Reverse(p.rss_kib));
    let more = processes.len().saturating_sub(PROCESSES);

    // Whether something could not be looked at, because it is another user's.
    let mut hidden = false;
    let mut open = Vec::new();
    for p in processes.iter().take(PROCESSES) {
        match files::open_files(p.pid) {
            Some(found) => open.extend(found.into_iter().map(|file| (p.pid, file))),
            None => hidden = true,
        }
    }
    open.sort_by(|a, b| (!a.1.writes, &a.1.path).cmp(&(!b.1.writes, &b.1.path)));
    open.dedup_by(|a, b| a.1.path == b.1.path);

    let holders = sockets::holders(&processes);
    let connections = sockets::read()
        .into_iter()
        .filter_map(|s| Some((*holders.get(&s.inode)?, s)))
        .take(CONNECTIONS)
        .map(|(pid, s)| {
            json::object(&[
                ("pid", pid.to_string()),
                ("protocol", json::string(s.protocol)),
                ("local", json::string(&s.local.to_string())),
                ("remote", json::string(&s.remote.to_string())),
                ("state", json::string(s.state.name())),
            ])
        });

    let mut busy: Vec<Thread> = processes
        .iter()
        .take(PROCESSES)
        .flat_map(|p| threads(p.pid))
        .collect();
    let thread_count = busy.len();
    busy.sort_by_key(|t| std::cmp::Reverse(t.ticks));
    let busy = busy.into_iter().take(THREADS).map(|t| {
        json::object(&[
            ("id", t.id.to_string()),
            ("name", json::string(&t.name)),
            (
                "seconds",
                json::number(t.ticks as f64 / TICKS_PER_SECOND as f64),
            ),
            ("state", json::string(&t.state)),
            ("core", t.core.to_string()),
        ])
    });

    let processes = processes.iter().take(PROCESSES).map(|p| {
        let age = uptime - p.start_time as f64 / TICKS_PER_SECOND as f64;
        let user = users.get(&p.uid).cloned().unwrap_or(p.uid.to_string());
        json::object(&[
            ("pid", p.pid.to_string()),
            ("user", json::string(&user)),
            ("state", json::string(&p.state.to_string())),
            ("memory", p.rss_kib.to_string()),
            ("seconds", p.cpu_seconds.to_string()),
            (
                "command",
                json::string(&anon::command(&p.command, &comm(p.pid))),
            ),
            ("age", json::number(age.max(0.0))),
            ("program", json::string(&link(p.pid, "exe"))),
            ("folder", json::string(&link(p.pid, "cwd"))),
        ])
    });
    let files = open.iter().take(FILES).map(|(pid, f)| {
        json::object(&[
            ("pid", pid.to_string()),
            ("path", json::string(&f.path)),
            ("size", f.size_kib.to_string()),
            ("writes", f.writes.to_string()),
        ])
    });
    json::object(&[
        ("name", json::string(name)),
        ("processes", json::list(processes)),
        ("more", more.to_string()),
        ("threads", json::list(busy)),
        ("threadCount", thread_count.to_string()),
        ("files", json::list(files)),
        ("connections", json::list(connections)),
        ("hidden", hidden.to_string()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_this_process() {
        let detail = read("me", &[std::process::id()]);
        let pid = format!("\"pid\":{}", std::process::id());
        assert!(detail.starts_with("{\"name\":\"me\",\"processes\":[{") && detail.contains(&pid));
        assert!(detail.ends_with("\"hidden\":false}"), "{detail}");
    }
}
