//! Digging into services: processes grouped the way systemd started them.

use std::collections::HashMap;

use super::{Context, Goto, Item, Level, Listing};
use crate::display::format_memory;
use crate::process::Process;
use crate::services;
use crate::ui::*;

struct Unit<'a> {
    path: String,
    members: Vec<&'a Process>,
    memory_kib: u64,
    cpu: f64,
}

fn unit_of<'a>(path: String, members: Vec<&'a Process>) -> Unit<'a> {
    Unit {
        // Without the kernel's figure, resident sizes have to do.
        memory_kib: services::memory_kib(&path)
            .unwrap_or_else(|| members.iter().map(|p| p.rss_kib).sum()),
        cpu: members.iter().map(|p| p.cpu_percent).sum(),
        path,
        members,
    }
}

fn group<'a>(context: &Context<'a>) -> Vec<Unit<'a>> {
    let mut groups: HashMap<String, Vec<&Process>> = HashMap::new();
    for process in context.processes {
        if let Some(path) = services::unit(process.pid) {
            groups.entry(path).or_default().push(process);
        }
    }
    let mut units: Vec<Unit> = groups
        .into_iter()
        .map(|(path, members)| unit_of(path, members))
        .collect();
    units.sort_by(|a, b| b.memory_kib.cmp(&a.memory_kib).then(a.path.cmp(&b.path)));
    units
}

pub fn all(context: &Context) -> Listing {
    let units = group(context);
    if units.is_empty() {
        return Listing::gone("This system does not group processes with control groups.");
    }
    let count = |kind| {
        units
            .iter()
            .filter(|u| services::kind(&u.path) == kind)
            .count()
    };
    let about = vec![
        vec![span(
            TEXT,
            format!(
                "{} · {} · {}",
                counted(count("system"), "system service", "system services"),
                counted(count("app"), "application", "applications"),
                counted(count("desktop"), "desktop service", "desktop services")
            ),
        )],
        vec![span(
            MUTED,
            "Memory is what the kernel charges to the group, including its file cache.",
        )],
    ];
    let mut listing = Listing::new(
        "Services and applications".to_string(),
        about,
        "By memory · enter for the processes",
        format!(
            "{:<30} {:<8} {:>5} {:>6} {:>9}",
            "NAME", "KIND", "PROCS", "CPU%", "MEMORY"
        ),
    );
    let largest = units.first().map_or(1, |u| u.memory_kib).max(1);
    let room = context.columns.saturating_sub(4 + 64).min(30);
    for unit in &units {
        let mut row = vec![
            span(
                TEXT,
                format!(
                    "{:<30} ",
                    truncate(&narrow(&services::name(&unit.path)), 30)
                ),
            ),
            span(MUTED, format!("{:<8} ", services::kind(&unit.path))),
            span(TEXT, format!("{:>5} ", unit.members.len())),
            span(heat(unit.cpu), format!("{:>6.1} ", unit.cpu)),
            span(TEXT, format!("{:>9}  ", format_memory(unit.memory_kib))),
        ];
        row.extend(meter(unit.memory_kib as f64 / largest as f64, room, BLUE));
        let item = Item::new(
            unit.path.clone(),
            Goto::Level(Level::Service(unit.path.clone())),
            "systemd puts each service and application into its own control group, \
             so that the kernel can count and limit what it uses.",
        );
        listing.add(item, row);
    }
    listing
}

pub fn one(context: &Context, path: &str) -> Listing {
    let mut members: Vec<&Process> = context
        .processes
        .iter()
        .filter(|p| services::unit(p.pid).as_deref() == Some(path))
        .collect();
    if members.is_empty() {
        return Listing::gone("This service is no longer running.");
    }
    members.sort_by_key(|p| (std::cmp::Reverse(p.rss_kib), p.pid));
    let unit = unit_of(path.to_string(), members);

    let about = vec![
        vec![
            span(MUTED, "memory "),
            span(BOLD, format_memory(unit.memory_kib)),
            span(MUTED, "   CPU "),
            span(heat(unit.cpu), format!("{:.1}%", unit.cpu)),
            span(MUTED, "   started by "),
            span(TEXT, services::kind(path)),
        ],
        vec![span(FAINT, narrow(path))],
    ];
    let mut listing = Listing::new(
        format!(
            "{} · {}",
            narrow(&services::name(path)),
            counted(unit.members.len(), "process", "processes")
        ),
        about,
        "Processes · enter for details",
        format!("{:>7}  {:>5}  {:>9}  COMMAND", "PID", "CPU%", "RSS"),
    );
    for p in &unit.members {
        let row = vec![
            span(CYAN, format!("{:>7}  ", p.pid)),
            span(heat(p.cpu_percent), format!("{:>5.1}  ", p.cpu_percent)),
            span(TEXT, format!("{:>9}  ", format_memory(p.rss_kib))),
            span(TEXT, narrow(&p.command)),
        ];
        let item = Item::new(
            p.pid.to_string(),
            Goto::Details(p.pid),
            "All processes a service starts stay in its control group, also if their \
             parent exits.",
        );
        listing.add(item.of(Some(p.pid)), row);
    }
    listing
}
