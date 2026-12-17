//! Orders processes as a tree of parents and children.

use std::collections::{HashMap, HashSet};

use crate::process::Process;

/// Orders processes depth-first and returns each with the branch drawn in
/// front of it. Siblings keep the order they have in `processes`.
pub fn arrange(processes: &[Process]) -> Vec<(String, &Process)> {
    walk(processes)
        .into_iter()
        .map(|(path, process)| {
            let branch = match path.split_last() {
                None => String::new(),
                Some((&own, above)) => {
                    let rails = above.iter().map(|&last| if last { "   " } else { "│  " });
                    let tip = if own { "└─ " } else { "├─ " };
                    rails.chain([tip]).collect()
                }
            };
            (branch, process)
        })
        .collect()
}

/// The same order. With each process goes, for every step down from its root,
/// whether that was the last child.
pub fn walk(processes: &[Process]) -> Vec<(Vec<bool>, &Process)> {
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
        visit(p, Vec::new(), &children, &mut seen, &mut rows);
    }
    rows
}

fn visit<'a>(
    process: &'a Process,
    path: Vec<bool>,
    children: &HashMap<u32, Vec<&'a Process>>,
    seen: &mut HashSet<u32>,
    rows: &mut Vec<(Vec<bool>, &'a Process)>,
) {
    if !seen.insert(process.pid) {
        return;
    }
    rows.push((path.clone(), process));

    let Some(kids) = children.get(&process.pid) else {
        return;
    };
    for (i, kid) in kids.iter().enumerate() {
        let mut down = path.clone();
        down.push(i + 1 == kids.len());
        visit(kid, down, children, seen, rows);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn process(pid: u32, ppid: u32) -> Process {
        Process {
            pid,
            tid: pid,
            ppid,
            state: 'S',
            name: format!("p{pid}"),
            rss_kib: 100,
            command: format!("/usr/bin/p{pid} --flag"),
            ..Process::default()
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
