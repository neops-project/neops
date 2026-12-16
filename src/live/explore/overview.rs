//! The top level: programs, kernel and hardware as one picture.

use super::findings::{Finding, Severity};
use super::{Click, Context, Drawing, Goto, Item, Level, SELECTED};
use crate::canvas::{Canvas, Rect};
use crate::display::format_memory;
use crate::live::performance::format_rate;
use crate::live::treemap::{programs, Measure};
use crate::ui::*;

const MIN_WIDTH: usize = 72;
const PROGRAMS: usize = 12;
/// Leads to the services, at the right end of the programs.
const SERVICES: &str = "[services ›]";

/// The rows of the picture, used to move between them with the arrows.
const GROUP_PROGRAMS: u8 = 0;
const GROUP_KERNEL: u8 = 1;
pub const GROUP_FINDINGS: u8 = 2;

fn chip(name: &str, count: usize) -> String {
    let name = truncate(&narrow(name), 14);
    if count > 1 {
        format!("{name} ×{count}")
    } else {
        name
    }
}

/// The programs that fit in the top box, and how many do not.
fn shown_programs(context: &Context) -> (Vec<(String, String)>, usize) {
    let all = programs(context.processes, Measure::Memory);
    let room = context.columns.saturating_sub(16 + SERVICES.len());
    let mut used = 0;
    let mut shown = Vec::new();
    for item in all.iter().take(PROGRAMS) {
        let label = chip(&item.name, item.count);
        used += label.chars().count() + 3;
        if used > room {
            break;
        }
        shown.push((item.name.clone(), label));
    }
    let more = all.len() - shown.len();
    (shown, more)
}

pub fn items(context: &Context, findings: &[Finding]) -> Vec<Item> {
    if context.columns < MIN_WIDTH {
        return Vec::new();
    }
    let mut items: Vec<Item> = shown_programs(context)
        .0
        .into_iter()
        .map(|(name, _)| Item {
            group: GROUP_PROGRAMS,
            ..Item::new(
                format!("program {name}"),
                Goto::Level(Level::Program(name)),
                "A program can run as several processes, each with its own address \
                 space. Libraries are loaded once and mapped into all of them.",
            )
        })
        .collect();
    items.push(Item {
        group: GROUP_PROGRAMS,
        ..Item::new(
            "services".to_string(),
            Goto::Level(Level::Services),
            "A service is a program that systemd starts and watches, usually without a \
             window. Its processes are kept together in a control group.",
        )
    });
    for (key, goto, explanation) in [
        (
            "scheduler",
            Goto::Performance,
            "The scheduler decides which task runs on which core and for how long. The \
             others wait: for input, the disk, a timer or their turn.",
        ),
        (
            "memory",
            Goto::Level(Level::Memory),
            "Each process gets virtual memory, mapped to RAM when touched. Spare RAM \
             caches files and is given back when needed.",
        ),
        (
            "files",
            Goto::Level(Level::Files),
            "A filesystem turns the blocks of a disk into files and folders. Recently \
             used blocks stay in RAM, the page cache.",
        ),
        (
            "network",
            Goto::Level(Level::Network),
            "Programs talk through sockets. The kernel handles TCP: ordering, resending \
             and flow control.",
        ),
    ] {
        items.push(Item {
            group: GROUP_KERNEL,
            ..Item::new(key.to_string(), goto, explanation)
        });
    }
    items.extend(findings.iter().map(|f| Item {
        group: GROUP_FINDINGS,
        ..Item::new(format!("finding {}", f.key), f.goto.clone(), f.explanation)
    }));
    items
}

/// A connection with a dot moving along it; the busier, the faster.
fn link(canvas: &mut Canvas, x: usize, top: usize, length: usize, speed: usize, tick: usize) {
    for y in top..top + length {
        canvas.put(x, y, '│', FAINT);
    }
    if speed > 0 {
        let at = tick * speed / 3 % length.max(1);
        let style = [GOOD, GOOD, WARN, BAD][speed.min(3)];
        canvas.put(x, top + at, '●', style);
    }
}

/// 0 for nothing, then 1 to 3, one step for each factor of `step`.
fn speed(value: f64, smallest: f64, step: f64) -> usize {
    match value {
        v if v < smallest => 0,
        v if v < smallest * step => 1,
        v if v < smallest * step * step => 2,
        _ => 3,
    }
}

fn boxed_text(canvas: &mut Canvas, area: Rect, title: &str, rows: &[Line], selected: bool) {
    let border = if selected { TITLE } else { FAINT };
    canvas.frame(area, border, selected);
    let marker = if selected { "▶ " } else { " " };
    canvas.text(
        area.x + 2,
        area.y,
        &format!("{marker}{title} "),
        if selected { SELECTED } else { TITLE },
    );
    for (i, row) in rows.iter().take(area.h.saturating_sub(2)).enumerate() {
        canvas.line(
            area.x + 2,
            area.y + 1 + i,
            &fit(row, area.w.saturating_sub(4)),
        );
    }
}

fn latest(series: &std::collections::VecDeque<f64>) -> f64 {
    series.back().copied().unwrap_or(0.0)
}

pub fn render(
    context: &Context,
    findings: &[Finding],
    selected: &str,
    explanation: Option<&str>,
) -> Drawing {
    let (columns, rows) = (context.columns, context.rows);
    if columns < MIN_WIDTH || rows < 16 {
        return Drawing::message("The system map needs a window of at least 72×20.");
    }
    let mut canvas = Canvas::new(columns, rows);
    let mut clicks = Vec::new();
    let tall = rows >= 24;

    // Programs.
    let area = Rect {
        x: 0,
        y: 0,
        w: columns,
        h: 3,
    };
    canvas.frame(area, FAINT, false);
    canvas.text(2, 0, " Programs ", TITLE);
    let (shown, more) = shown_programs(context);
    let mut x = 2;
    for (name, label) in shown {
        let key = format!("program {name}");
        let marked = key == selected;
        let text = if marked {
            format!("▶{label} ")
        } else {
            format!("[{label}]")
        };
        let width = text.chars().count();
        canvas.text(x, 1, &text, if marked { SELECTED } else { TEXT });
        let area = Rect {
            x,
            y: 1,
            w: width,
            h: 1,
        };
        clicks.push((area, Click::Select(key)));
        x += width + 1;
    }
    if more > 0 {
        canvas.text(x, 1, &format!("+{more} more"), MUTED);
    }
    let marked = selected == "services";
    let text = if marked { "▶services ›" } else { SERVICES };
    let width = SERVICES.chars().count();
    let x = columns - width - 2;
    canvas.text(x, 1, text, if marked { SELECTED } else { CYAN });
    let area = Rect {
        x,
        y: 1,
        w: width,
        h: 1,
    };
    clicks.push((area, Click::Select("services".to_string())));

    // Where the four columns of the picture are.
    let each = columns / 4;
    let column = |i: usize| Rect {
        x: i * each,
        y: 0,
        w: if i == 3 { columns - 3 * each } else { each },
        h: 0,
    };

    let memory = &context.physical;
    let total = memory.total.max(1) as f64;
    let available = (memory.free + memory.cache) as f64;
    let used_percent = (total - available) / total * 100.0;
    let faults = latest(context.faults);
    let disk = latest(&context.series.read) + latest(&context.series.written);
    let network = latest(&context.series.received) + latest(&context.series.sent);
    let cpu = context.snapshot.cpu_total;
    let links = [
        (speed(cpu, 1.0, 6.0), format!("{cpu:.0}% CPU")),
        (
            speed(faults, 100.0, 20.0),
            if faults >= 1000.0 {
                format!("{:.1}k faults/s", faults / 1000.0)
            } else {
                format!("{faults:.0} faults/s")
            },
        ),
        (speed(disk, 1024.0, 100.0), format_rate(disk)),
        (speed(network, 1024.0, 100.0), format_rate(network)),
    ];

    let upper = if tall { 3 } else { 1 };
    for (i, (pace, label)) in links.iter().enumerate() {
        let x = column(i).x + column(i).w / 2;
        link(&mut canvas, x, 3, upper, *pace, context.tick);
        canvas.text(x + 2, 3 + upper / 2, label, MUTED);
    }

    // The kernel.
    let kernel_top = 3 + upper;
    let count = |state: char| {
        context
            .processes
            .iter()
            .filter(|p| p.state == state)
            .count()
    };
    let inner = |i: usize| column(i).w.saturating_sub(5);
    let mut scheduler_meter = meter(cpu / 100.0, inner(0), heat(cpu));
    scheduler_meter.truncate(2);

    let memory_bar = stacked(
        &[
            (memory.private as f64 / total, VIOLET, '█'),
            (memory.shared as f64 / total, BLUE, '▒'),
            ((memory.kernel + memory.other) as f64 / total, WARN, '▓'),
            (memory.cache as f64 / total, CYAN, '▓'),
        ],
        inner(1),
    );
    let root = context
        .mounts
        .iter()
        .find(|m| m.path == "/")
        .or_else(|| context.mounts.first());
    let files: Vec<Line> = match root {
        Some(mount) => vec![
            vec![span(
                TEXT,
                format!("{} {:.0}% full", mount.path, mount.used_percent),
            )],
            meter(
                mount.used_percent / 100.0,
                inner(2),
                heat(mount.used_percent),
            ),
            vec![span(MUTED, format!("{} filesystems", context.mounts.len()))],
        ],
        None => vec![vec![span(MUTED, "no disks found")]],
    };
    let (established, listening) = context.connections;
    let boxes: [(&str, &str, Vec<Line>); 4] = [
        (
            "scheduler",
            "Scheduler",
            vec![
                vec![span(
                    TEXT,
                    format!("{} run · {} wait", count('R'), count('S') + count('D')),
                )],
                scheduler_meter,
                vec![span(
                    MUTED,
                    format!("{} processes", context.processes.len()),
                )],
            ],
        ),
        (
            "memory",
            "Memory",
            vec![
                vec![span(TEXT, format!("{used_percent:.0}% used"))],
                memory_bar,
                vec![span(
                    MUTED,
                    format!("{} cache", format_memory(memory.cache)),
                )],
            ],
        ),
        ("files", "Files", files),
        (
            "network",
            "Network",
            vec![
                vec![span(TEXT, format!("{established} connected"))],
                vec![span(TEXT, format!("{listening} listening"))],
                vec![span(MUTED, "TCP sockets")],
            ],
        ),
    ];
    for (i, (key, title, content)) in boxes.iter().enumerate() {
        let area = Rect {
            y: kernel_top,
            h: 5,
            ..column(i)
        };
        boxed_text(&mut canvas, area, title, content, *key == selected);
        clicks.push((area, Click::Select(key.to_string())));
    }
    let mut next = kernel_top + 5;

    // The hardware, if there is room for it.
    let lower = if tall { 2 } else { 1 };
    if rows >= next + lower + 4 + 4 {
        for (i, (pace, _)) in links.iter().enumerate() {
            let x = column(i).x + column(i).w / 2;
            link(&mut canvas, x, next, lower, *pace, context.tick);
        }
        next += lower;
        let cores: String = context
            .snapshot
            .cpu_cores
            .iter()
            .map(|&load| column_glyph(load))
            .collect();
        let rate =
            |label: &str, value: f64| vec![span(TEXT, format!("{label} {}", format_rate(value)))];
        let hardware: [(String, Vec<Line>); 4] = [
            (
                format!("{} CPU cores", context.snapshot.cpu_cores.len()),
                vec![vec![span(heat(cpu), cores)]],
            ),
            (
                format!("RAM {}", format_memory(memory.total)),
                vec![vec![span(
                    TEXT,
                    format!("swap {}", format_memory(memory.swap_used)),
                )]],
            ),
            (
                "Disks".to_string(),
                vec![
                    rate("read ", latest(&context.series.read)),
                    rate("write", latest(&context.series.written)),
                ],
            ),
            (
                "Network cards".to_string(),
                vec![
                    rate("↓", latest(&context.series.received)),
                    rate("↑", latest(&context.series.sent)),
                ],
            ),
        ];
        for (i, (title, content)) in hardware.iter().enumerate() {
            let area = Rect {
                y: next,
                h: 4,
                ..column(i)
            };
            canvas.frame(area, MUTED, false);
            canvas.text(area.x + 2, area.y, &format!(" {title} "), BOLD);
            for (row, line) in content.iter().enumerate() {
                canvas.line(
                    area.x + 2,
                    area.y + 1 + row,
                    &fit(line, area.w.saturating_sub(4)),
                );
            }
        }
        next += 4;
    }

    // What was found, or the explanation of the selection.
    let area = Rect {
        x: 0,
        y: next,
        w: columns,
        h: rows - next,
    };
    canvas.frame(area, FAINT, false);
    let room = area.h.saturating_sub(2);
    if let Some(explanation) = explanation {
        canvas.text(2, area.y, " What is this?  (e closes) ", TITLE);
        for (i, line) in words(explanation, columns - 4)
            .iter()
            .take(room)
            .enumerate()
        {
            canvas.text(2, area.y + 1 + i, line, TEXT);
        }
    } else {
        canvas.text(2, area.y, " Findings ", TITLE);
        let at = findings
            .iter()
            .position(|f| format!("finding {}", f.key) == selected)
            .unwrap_or(0);
        let start = at.saturating_sub(room.saturating_sub(1));
        for (row, f) in findings.iter().skip(start).take(room).enumerate() {
            let key = format!("finding {}", f.key);
            let marked = key == selected;
            let (symbol, style) = match f.severity {
                Severity::Warning => ("⚠", WARN),
                Severity::Note => ("•", BLUE),
                Severity::Good => ("✓", GOOD),
            };
            let y = area.y + 1 + row;
            canvas.text(2, y, if marked { "▶" } else { " " }, TITLE);
            canvas.text(4, y, symbol, style);
            let text = truncate(&narrow(&f.text), columns.saturating_sub(9));
            canvas.text(6, y, &text, if marked { SELECTED } else { TEXT });
            let line = Rect {
                x: 1,
                y,
                w: columns - 2,
                h: 1,
            };
            clicks.push((line, Click::Select(key)));
        }
    }

    Drawing {
        lines: canvas.lines(),
        clicks,
    }
}

fn column_glyph(load: f64) -> char {
    crate::ui::column(load)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faster_links_for_more_traffic() {
        assert_eq!(speed(0.0, 1024.0, 100.0), 0);
        assert_eq!(speed(5000.0, 1024.0, 100.0), 1);
        assert_eq!(speed(500_000.0, 1024.0, 100.0), 2);
        assert_eq!(speed(50_000_000.0, 1024.0, 100.0), 3);
    }
}
