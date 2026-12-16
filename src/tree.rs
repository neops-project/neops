//! Orders processes as a tree of parents and children.

use std::collections::{HashMap, HashSet};

use crate::process::Process;

/// Orders processes depth-first and returns each with the branch drawn in
/// front of it. Siblings keep the order they have in `processes`.
pub fn arrange(processes: &[Process]) -> Vec<(String, &Process)> {
    let listed: HashSet<u32> = processes.iter().map(|p| p.pid).collect();
    let mut children: HashMap<u32, Vec<&Process>> = HashMap::new();
    let mut roots = Vec::new();
    for p in processes {
        if p.ppid != p.pid && listed.contains(&p.ppid) {
            children.entry(p.ppid).or_default().push(p);
        } else {
            roots.push(p);
        }
    }

    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    // The second pass catches loops, which can only appear if a pid was reused
    // while we were reading `/proc`.
    for p in roots.into_iter().chain(processes) {
        visit(p, String::new(), "", &children, &mut seen, &mut rows);
    }
    rows
}

fn visit<'a>(
    process: &'a Process,
    branch: String,
    indent: &str,
    children: &HashMap<u32, Vec<&'a Process>>,
    seen: &mut HashSet<u32>,
    rows: &mut Vec<(String, &'a Process)>,
) {
    if !seen.insert(process.pid) {
        return;
    }
    rows.push((branch, process));

    let Some(kids) = children.get(&process.pid) else {
        return;
    };
    for (i, kid) in kids.iter().enumerate() {
        let (tip, rail) = if i + 1 == kids.len() {
            ("└─ ", "   ")
        } else {
            ("├─ ", "│  ")
        };
        visit(
            kid,
            format!("{indent}{tip}"),
            &format!("{indent}{rail}"),
            children,
            seen,
            rows,
        );
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn process(pid: u32, ppid: u32) -> Process {
        Process {
            pid,
            ppid,
            uid: 0,
            state: 'S',
            nice: 0,
            tty_nr: 0,
            start_time: 0,
            cpu_ticks: 0,
            cpu_seconds: 0,
            cpu_percent: 0.0,
            rss_kib: 100,
            command: format!("/usr/bin/p{pid} --flag"),
        }
    }

    fn drawn(processes: &[Process]) -> Vec<String> {
        arrange(processes)
            .iter()
            .map(|(branch, p)| format!("{branch}{}", p.pid))
            .collect()
    }

    #[test]
    fn draws_branches() {
        let list = [
            process(1, 0),
            process(2, 1),
            process(3, 2),
            process(4, 1),
            process(9, 7),
        ];
        assert_eq!(drawn(&list), ["1", "├─ 2", "│  └─ 3", "└─ 4", "9"]);
    }

    #[test]
    fn loops_do_not_hang_or_lose_processes() {
        let list = [process(5, 6), process(6, 5)];
        assert_eq!(drawn(&list), ["5", "└─ 6"]);
    }
}
