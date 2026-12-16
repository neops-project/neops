//! Everything about one program, read when it is looked at.

use super::json;
use crate::process::{self, Process};
use crate::{files, sockets};

const PROCESSES: usize = 40;
const FILES: usize = 60;
const CONNECTIONS: usize = 60;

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

    let processes = processes.iter().take(PROCESSES).map(|p| {
        let user = users.get(&p.uid).cloned().unwrap_or(p.uid.to_string());
        json::object(&[
            ("pid", p.pid.to_string()),
            ("user", json::string(&user)),
            ("state", json::string(&p.state.to_string())),
            ("memory", p.rss_kib.to_string()),
            ("seconds", p.cpu_seconds.to_string()),
            ("command", json::string(&p.command)),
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
