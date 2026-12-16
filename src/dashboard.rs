//! The panels with diagrams above the process list.

use std::collections::HashMap;

use crate::display::{format_memory, format_uptime, program_name};
use crate::process::Process;
use crate::system::{Pressure, Snapshot};
use crate::ui::*;

/// Lines inside each panel, and how many of them a chart takes.
const PANEL_LINES: usize = 6;
const CHART_HEIGHT: usize = 4;

/// Below this width the panels would be unreadable.
const MIN_WIDTH: usize = 72;
/// From this width on there is room for a third panel.
const WIDE: usize = 112;

/// One labelled meter per core in a grid, or `None` if they do not fit.
fn core_meters(cores: &[f64], room: usize) -> Option<Vec<Line>> {
    let rows = PANEL_LINES - 1;
    let per_row = cores.len().div_ceil(rows).max(1);
    let cell = room / per_row;
    // A label, a space, the meter and the gap to the next one.
    let cells = cell.checked_sub(4).filter(|&n| n >= 4)?;

    let mut lines = vec![Line::new(); rows];
    let height = cores.len().div_ceil(per_row);
    for (i, &load) in cores.iter().enumerate() {
        let line = &mut lines[i % height];
        line.push(span(MUTED, format!("{i:>2} ")));
        line.extend(meter(load / 100.0, cells, heat(load)));
        line.push(span(TEXT, " "));
    }
    Some(lines)
}

/// CPU chart: over time if there is a history, otherwise the load of each core.
fn cpu_panel(snapshot: &Snapshot, history: &[f64], columns: usize) -> Vec<Line> {
    let room = columns.saturating_sub(4);
    let total = snapshot.cpu_total;
    let cores = &snapshot.cpu_cores;
    let mut content = vec![vec![
        span(BOLD, format!("{total:>5.1}% ")),
        span(MUTED, format!("of {} cores", cores.len())),
    ]];

    if history.is_empty() {
        content.extend(core_meters(cores, room).unwrap_or_else(|| {
            // Too many cores for that, so draw one column for each.
            chart(cores, CHART_HEIGHT, 1, 0)
        }));
    } else {
        // The newest value is at the right edge.
        let shown = &history[history.len().saturating_sub(room)..];
        // Zoom in while the machine is quiet, so that the curve stays visible.
        let peak = shown.iter().copied().fold(0.0, f64::max);
        let scale = if peak <= 25.0 {
            25.0
        } else if peak <= 50.0 {
            50.0
        } else {
            100.0
        };
        content[0].push(span(FAINT, format!("  scale {scale}%")));

        let scaled: Vec<f64> = shown.iter().map(|v| v / scale * 100.0).collect();
        content.extend(timeline(&scaled, CHART_HEIGHT, room));
        let mut strip = vec![span(MUTED, "cores ")];
        strip.extend(
            cores
                .iter()
                .map(|&load| span(heat(load), column(load).to_string())),
        );
        content.push(strip);
    }
    panel("CPU", &content, columns)
}

/// Memory, swap and the states of all tasks as bars.
fn memory_panel(snapshot: &Snapshot, processes: &[Process], columns: usize) -> Vec<Line> {
    let room = columns.saturating_sub(4);
    let memory = &snapshot.memory;
    let share = |kib: u64, total: u64| kib as f64 / total.max(1) as f64;
    let used = share(memory.used_kib, memory.total_kib);
    let cache = share(memory.cache_kib, memory.total_kib);

    let mut swap = vec![span(MUTED, "swap ")];
    swap.extend(meter(
        share(memory.swap_used_kib, memory.swap_total_kib),
        room.saturating_sub(14),
        WARN,
    ));
    swap.push(span(
        TEXT,
        format!(" {:>8}", format_memory(memory.swap_used_kib)),
    ));

    let count = |states: &str| {
        processes
            .iter()
            .filter(|p| states.contains(p.state))
            .count()
    };
    let running = count("R");
    let waiting = count("SD");
    let idle = count("I");
    let other = processes.len() - running - waiting - idle;
    let all = processes.len().max(1) as f64;
    let states = [
        (running, GOOD, '█', "run"),
        (waiting, BLUE, '▓', "sleep"),
        (idle, MUTED, '▒', "idle"),
        (other, BAD, '█', "other"),
    ];
    let bar: Vec<_> = states
        .iter()
        .map(|&(n, style, glyph, _)| (n as f64 / all, style, glyph))
        .collect();
    let legend: Line = states
        .iter()
        .filter(|(n, ..)| *n > 0)
        .flat_map(|&(n, style, glyph, name)| {
            [
                span(style, format!("{glyph} ")),
                span(TEXT, format!("{n} {name}  ")),
            ]
        })
        .collect();

    let content = [
        vec![
            span(BOLD, format!("{:>5.1}% ", used * 100.0)),
            span(
                MUTED,
                format!(
                    "{} of {}",
                    format_memory(memory.used_kib),
                    format_memory(memory.total_kib)
                ),
            ),
        ],
        stacked(&[(used, VIOLET, '█'), (cache, CYAN, '▓')], room),
        vec![
            span(VIOLET, "█ "),
            span(TEXT, "used  "),
            span(CYAN, "▓ "),
            span(TEXT, format!("cache {}", format_memory(memory.cache_kib))),
        ],
        swap,
        stacked(&bar, room),
        legend,
    ];
    panel("Memory · Tasks", &content, columns)
}

/// Adds up the memory of all processes running the same program.
fn top_programs(processes: &[Process]) -> Vec<(String, usize, u64)> {
    let mut programs: HashMap<String, (usize, u64)> = HashMap::new();
    for p in processes.iter().filter(|p| p.rss_kib > 0) {
        let entry = programs.entry(program_name(&p.command)).or_default();
        entry.0 += 1;
        entry.1 += p.rss_kib;
    }
    let mut top: Vec<_> = programs
        .into_iter()
        .map(|(name, (count, kib))| (name, count, kib))
        .collect();
    top.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    top.truncate(PANEL_LINES);
    top
}

/// A horizontal bar chart of the programs using the most memory.
fn top_panel(processes: &[Process], columns: usize) -> Vec<Line> {
    let room = columns.saturating_sub(4);
    let name_width = (room / 2).clamp(10, 20);
    let bar_width = room.saturating_sub(name_width + 10);
    let top = top_programs(processes);
    let largest = top.first().map_or(1, |(_, _, kib)| *kib);

    let mut content: Vec<Line> = top
        .iter()
        .map(|(name, count, kib)| {
            let suffix = if *count > 1 {
                format!(" ×{count}")
            } else {
                String::new()
            };
            let name = truncate(name, name_width.saturating_sub(suffix.chars().count()));
            let used = name.chars().count() + suffix.chars().count();
            let mut line = vec![
                span(TEXT, narrow(&name)),
                span(MUTED, suffix),
                span(TEXT, " ".repeat(name_width - used + 1)),
            ];
            line.extend(meter(*kib as f64 / largest as f64, bar_width, BLUE));
            line.push(span(TEXT, format!(" {:>8}", format_memory(*kib))));
            line
        })
        .collect();
    content.resize(PANEL_LINES, Line::new());
    panel("Top memory", &content, columns)
}

/// How much of the time tasks were waiting for CPU, memory or disk.
fn pressure_panel(pressure: &Pressure, columns: usize) -> Vec<Line> {
    let each = columns.saturating_sub(4) / 3;
    let mut content = Line::new();
    for (name, percent) in [
        ("CPU", pressure.cpu),
        ("Memory", pressure.memory),
        ("Disk I/O", pressure.io),
    ] {
        let style = match percent {
            p if p >= 25.0 => BAD,
            p if p >= 10.0 => WARN,
            _ => GOOD,
        };
        let mut part = vec![span(TEXT, format!("{name:<9}"))];
        part.extend(meter(percent / 100.0, each.saturating_sub(18), style));
        part.push(span(style, format!(" {percent:>5.1}%")));
        content.extend(fit(&part, each));
    }
    panel(
        "Pressure · time spent waiting, last 10 s",
        &[content],
        columns,
    )
}

/// Puts panels of equal height next to each other.
fn side_by_side(panels: Vec<Vec<Line>>) -> Vec<Line> {
    let mut panels = panels.into_iter();
    let mut lines = panels.next().unwrap_or_default();
    for panel in panels {
        for (line, mut right) in lines.iter_mut().zip(panel) {
            line.append(&mut right);
        }
    }
    lines
}

/// The title line and the panels, or nothing in a narrow terminal.
/// `processes` should be all processes, not only the listed ones.
pub fn render(
    snapshot: &Snapshot,
    history: &[f64],
    processes: &[Process],
    columns: usize,
) -> Vec<Line> {
    if columns < MIN_WIDTH {
        return Vec::new();
    }
    let title = vec![
        span(TITLE, " ◆ neops  "),
        span(BOLD, narrow(&snapshot.hostname)),
        span(MUTED, "  up "),
        span(TEXT, format_uptime(snapshot.uptime_seconds)),
        span(MUTED, "  load "),
        span(TEXT, snapshot.load.clone()),
    ];

    // The last panel takes the columns left over by the division.
    let count = if columns >= WIDE { 3 } else { 2 };
    let each = columns / count;
    let last = columns - each * (count - 1);
    let mut panels = vec![cpu_panel(snapshot, history, each)];
    if count == 3 {
        panels.push(memory_panel(snapshot, processes, each));
        panels.push(top_panel(processes, last));
    } else {
        panels.push(memory_panel(snapshot, processes, last));
    }

    let mut lines = vec![title];
    lines.extend(side_by_side(panels));
    if let Some(pressure) = &snapshot.pressure {
        lines.extend(pressure_panel(pressure, columns));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Memory;

    #[test]
    fn fills_the_width_exactly() {
        let snapshot = Snapshot {
            hostname: "host".to_string(),
            uptime_seconds: 4000,
            load: "1 2 3".to_string(),
            cpu_total: 40.0,
            cpu_cores: vec![10.0; 20],
            memory: Memory::default(),
            pressure: Some(Pressure {
                cpu: 30.0,
                memory: 0.0,
                io: 100.0,
            }),
        };
        let processes = [crate::tree::tests::process(1, 0)];
        for columns in [72, 100, 113, 200] {
            for history in [vec![], vec![50.0; 500]] {
                let lines = render(&snapshot, &history, &processes, columns);
                assert_eq!(lines.len(), PANEL_LINES + 6);
                for line in &lines[1..] {
                    assert_eq!(width(line), columns, "{}", paint(line, false));
                }
            }
        }
        assert!(render(&snapshot, &[], &processes, 60).is_empty());
    }
}
