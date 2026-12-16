//! Looks for things worth telling the user about, in plain words.

use super::{Context, Goto, Level};
use crate::display::program_name;
use crate::live::treemap::{programs, Measure};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Warning,
    Note,
    Good,
}

pub struct Finding {
    /// Stays the same between readings, so that a selection does too.
    pub key: String,
    pub severity: Severity,
    pub text: String,
    pub goto: Goto,
    pub explanation: &'static str,
}

fn finding(
    key: &str,
    severity: Severity,
    text: String,
    goto: Goto,
    explanation: &'static str,
) -> Finding {
    Finding {
        key: key.to_string(),
        severity,
        text,
        goto,
        explanation,
    }
}

/// Problems first, then things that are good to know.
pub fn find(context: &Context) -> Vec<Finding> {
    let mut found = Vec::new();
    let memory = &context.physical;
    let total = memory.total.max(1) as f64;
    let available = (memory.free + memory.cache) as f64 / total * 100.0;

    if available < 10.0 {
        found.push(finding(
            "memory-full",
            Severity::Warning,
            format!("Memory is nearly full: only {available:.0}% could be freed or is unused"),
            Goto::Level(Level::Memory),
            "When memory runs out, the kernel swaps pages to disk or ends a process.",
        ));
    }
    if memory.swap_used > memory.swap_total / 10 && memory.swap_used > 0 {
        let percent = memory.swap_used as f64 / memory.swap_total.max(1) as f64 * 100.0;
        found.push(finding(
            "swap",
            Severity::Warning,
            format!("{percent:.0}% of swap is in use"),
            Goto::Level(Level::Memory),
            "Swap is disk space for memory pages. Reading them back is slow.",
        ));
    }
    if let Some(pressure) = &context.snapshot.pressure {
        for (key, what, percent) in [
            ("wait-cpu", "a free CPU core", pressure.cpu),
            ("wait-memory", "memory", pressure.memory),
            ("wait-disk", "the disk", pressure.io),
        ] {
            if percent >= 10.0 {
                found.push(finding(
                    key,
                    Severity::Warning,
                    format!("Tasks waited for {what} {percent:.0}% of the time"),
                    Goto::Performance,
                    "Waiting time is a better sign of a slow machine than high usage.",
                ));
            }
        }
    }

    let zombies: Vec<_> = context
        .processes
        .iter()
        .filter(|p| p.state == 'Z')
        .collect();
    if let Some(zombie) = zombies.first() {
        let parent = context.processes.iter().find(|p| p.pid == zombie.ppid);
        let name = parent.map_or("?".to_string(), |p| program_name(&p.command));
        found.push(finding(
            "zombies",
            Severity::Warning,
            format!(
                "{} zombie: {name} ({}) has not collected it",
                zombies.len(),
                zombie.ppid
            ),
            Goto::Details(zombie.ppid),
            "A zombie has ended but its parent has not yet read its exit status with wait.",
        ));
    }

    // Busy for the last few readings, not just for a moment.
    let busy = context.processes.iter().find(|p| {
        let samples = context.history.of(p);
        samples.len() >= 5 && samples.iter().rev().take(5).all(|s| s.cpu > 90.0)
    });
    if let Some(p) = busy {
        found.push(finding(
            "busy",
            Severity::Warning,
            format!(
                "{} ({}) keeps a whole core busy",
                program_name(&p.command),
                p.pid
            ),
            Goto::Details(p.pid),
            "A process that never waits runs whenever the scheduler lets it.",
        ));
    }

    let blocked = context.processes.iter().filter(|p| p.state == 'D').count();
    if blocked > 0 {
        found.push(finding(
            "blocked",
            Severity::Note,
            format!("{blocked} in uninterruptible sleep, usually waiting for a disk"),
            Goto::Performance,
            "Such a process cannot be ended until the kernel operation returns.",
        ));
    }

    if let Some(largest) = programs(context.processes, Measure::Memory).first() {
        let share = largest.value / total * 100.0;
        if share >= 20.0 {
            found.push(finding(
                "largest",
                Severity::Note,
                format!(
                    "{} holds up to {share:.0}% of RAM in {} processes",
                    largest.name, largest.count
                ),
                Goto::Level(Level::Program(largest.name.clone())),
                "Resident sizes count shared pages in every process, so this is an upper bound.",
            ));
        }
    }
    for mount in context.mounts.iter().filter(|m| m.used_percent >= 90.0) {
        found.push(finding(
            &format!("disk-{}", mount.path),
            Severity::Warning,
            format!("{} is {:.0}% full", mount.path, mount.used_percent),
            Goto::Level(Level::Mount(mount.path.clone())),
            "A full filesystem makes programs fail when they try to save.",
        ));
    }

    if !found.iter().any(|f| f.severity == Severity::Warning) {
        found.push(finding(
            "calm",
            Severity::Good,
            "No problems found: no zombies, little waiting, enough memory".to_string(),
            Goto::Performance,
            "Checked: memory, swap, waiting times, zombies, busy processes and disks.",
        ));
    }
    if memory.cache as f64 / total >= 0.2 {
        found.push(finding(
            "cache",
            Severity::Good,
            format!(
                "{:.0}% of RAM is file cache, which is normal and freed when needed",
                memory.cache as f64 / total * 100.0
            ),
            Goto::Level(Level::Memory),
            "Unused RAM is wasted, so the kernel keeps recently read files there.",
        ));
    }
    found.sort_by_key(|f| f.severity);
    found
}
