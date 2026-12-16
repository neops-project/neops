//! Digging into memory: first all of RAM, then the processes of one program.

use super::{list_window, Click, Context, Drawing, Goto, Item, Level};
use crate::canvas::Rect;
use crate::display::{format_memory, program_name};
use crate::live::treemap::{programs, Measure};
use crate::memory;
use crate::process::Process;
use crate::ui::*;

pub fn memory_items(context: &Context) -> Vec<Item> {
    programs(context.processes, Measure::Memory)
        .into_iter()
        .filter(|item| item.name != crate::live::treemap::OTHERS)
        .map(|item| Item {
            key: format!("program {}", item.name),
            group: 0,
            goto: Goto::Level(Level::Program(item.name)),
            explanation: "Resident memory counts a shared page in every process that uses \
                          it, so the sum of a program is an upper bound.",
        })
        .collect()
}

/// Adds rows of a list to `lines`, each clickable and one of them selected.
fn list_rows(
    drawing: &mut Drawing,
    keys: &[String],
    rows: &[Line],
    selected: usize,
    space: usize,
    columns: usize,
) {
    for i in list_window(rows.len(), space, selected) {
        let area = Rect {
            x: 0,
            y: drawing.lines.len(),
            w: columns,
            h: 1,
        };
        drawing.clicks.push((area, Click::Select(keys[i].clone())));
        let mut line = boxed(&rows[i], columns);
        if i == selected {
            line = crate::display::highlight(&line);
        }
        drawing.lines.push(line);
    }
}

pub fn memory_level(context: &Context, items: &[Item], selected: usize) -> Drawing {
    let columns = context.columns;
    let room = columns.saturating_sub(4);
    let m = &context.physical;
    let total = m.total.max(1) as f64;
    let parts = [
        (
            m.private,
            VIOLET,
            '█',
            "programs",
            "their own data, lost if they end",
        ),
        (
            m.shared,
            BLUE,
            '▒',
            "shared",
            "used by several processes at once",
        ),
        (
            m.kernel,
            WARN,
            '▓',
            "kernel",
            "object caches, stacks, page tables",
        ),
        (m.other, BAD, '▚', "other", "drivers, graphics and the rest"),
        (
            m.cache,
            CYAN,
            '▞',
            "file cache",
            "given back as soon as it is needed",
        ),
        (m.free, FAINT, '░', "free", "not used for anything yet"),
    ];
    let bar = stacked(
        &parts[..5]
            .iter()
            .map(|&(kib, style, glyph, ..)| (kib as f64 / total, style, glyph))
            .collect::<Vec<_>>(),
        room,
    );
    // A thick bar is easier to read.
    let mut content = vec![bar.clone(), bar];
    for (kib, style, glyph, name, what) in parts {
        content.push(vec![
            span(style, format!("{glyph}{glyph} ")),
            span(BOLD, format!("{name:<11}")),
            span(
                TEXT,
                format!(
                    "{:>9} {:>5.1}%  ",
                    format_memory(kib),
                    kib as f64 / total * 100.0
                ),
            ),
            span(MUTED, what),
        ]);
    }
    let faults = context.faults.back().copied().unwrap_or(0.0);
    content.push(vec![
        span(MUTED, "swap "),
        span(
            TEXT,
            format!(
                "{} of {}",
                format_memory(m.swap_used),
                format_memory(m.swap_total)
            ),
        ),
        span(MUTED, "   page faults "),
        span(TEXT, format!("{faults:.0}/s")),
    ]);

    let mut drawing = Drawing {
        lines: panel(
            &format!("Physical memory · {}", format_memory(m.total)),
            &content,
            columns,
        ),
        clicks: Vec::new(),
    };

    // The programs below, as far as they fit.
    let space = context.rows.saturating_sub(drawing.lines.len() + 2);
    let all = programs(context.processes, Measure::Memory);
    let largest = all.first().map_or(1.0, |p| p.value);
    let mut keys = Vec::new();
    let mut rows = Vec::new();
    for item in items {
        let Goto::Level(Level::Program(name)) = &item.goto else {
            continue;
        };
        let Some(program) = all.iter().find(|p| &p.name == name) else {
            continue;
        };
        let mut row = vec![span(
            TEXT,
            format!(
                "{:<24} {:>4} proc  ",
                truncate(&narrow(name), 24),
                program.count
            ),
        )];
        row.extend(meter(
            program.value / largest,
            room.saturating_sub(48).min(50),
            BLUE,
        ));
        row.push(span(
            TEXT,
            format!(" {:>9}", format_memory(program.value as u64)),
        ));
        keys.push(item.key.clone());
        rows.push(row);
    }
    drawing.lines.push(edge(
        '╭',
        '╮',
        &[span(TITLE, "Programs · enter to look inside")],
        columns,
    ));
    list_rows(&mut drawing, &keys, &rows, selected, space, columns);
    drawing.lines.push(edge('╰', '╯', &[], columns));
    drawing
}

fn members<'a>(context: &Context<'a>, name: &str) -> Vec<&'a Process> {
    let mut members: Vec<&Process> = context
        .processes
        .iter()
        .filter(|p| program_name(&p.command) == name)
        .collect();
    members.sort_by(|a, b| b.rss_kib.cmp(&a.rss_kib).then(a.pid.cmp(&b.pid)));
    members
}

pub fn program_items(context: &Context, name: &str) -> Vec<Item> {
    members(context, name)
        .into_iter()
        .map(|p| Item {
            key: p.pid.to_string(),
            group: 0,
            goto: Goto::Level(Level::Space(p.pid)),
            explanation: "RSS is all memory of the process that is in RAM. PSS divides each \
                          shared page by the number of processes using it, so it adds up.",
        })
        .collect()
}

pub fn program_level(context: &Context, name: &str, selected: usize) -> Drawing {
    let columns = context.columns;
    let room = columns.saturating_sub(4);
    let members = members(context, name);
    if members.is_empty() {
        return Drawing::message("This program is no longer running.");
    }
    let shares: Vec<Option<u64>> = members
        .iter()
        .map(|p| memory::proportional_kib(p.pid))
        .collect();
    let resident: u64 = members.iter().map(|p| p.rss_kib).sum();
    let known: Vec<(u64, u64)> = members
        .iter()
        .zip(&shares)
        .filter_map(|(p, share)| Some((p.rss_kib, (*share)?)))
        .collect();
    let proportional: u64 = known.iter().map(|(_, pss)| pss).sum();
    let known_resident: u64 = known.iter().map(|(rss, _)| rss).sum();

    let bar_room = room.saturating_sub(34);
    let compare = |label: &str, value: u64, style| {
        let mut line = vec![span(MUTED, format!("{label:<22}"))];
        line.extend(meter(
            value as f64 / resident.max(1) as f64,
            bar_room,
            style,
        ));
        line.push(span(TEXT, format!(" {:>9}", format_memory(value))));
        line
    };
    let mut content = vec![compare("sum of resident (RSS)", resident, BLUE)];
    if known.is_empty() {
        content.push(vec![span(
            MUTED,
            "The real share (PSS) is only visible for your own processes.",
        )]);
    } else {
        content.push(compare("real share (PSS)", proportional, VIOLET));
        content.push(vec![span(
            MUTED,
            format!(
                "{} of shared pages were counted more than once{}",
                format_memory(known_resident.saturating_sub(proportional)),
                if known.len() < members.len() {
                    " (some processes are hidden from us)"
                } else {
                    ""
                }
            ),
        )]);
    }

    let mut drawing = Drawing {
        lines: panel(
            &format!("{} · {} processes", narrow(name), members.len()),
            &content,
            columns,
        ),
        clicks: Vec::new(),
    };
    let header = vec![span(
        MUTED,
        format!(
            "{:>7}  {:>5}  {:>9}  {:>9}  WHAT IT IS DOING",
            "PID", "CPU%", "RSS", "PSS"
        ),
    )];
    drawing.lines.push(edge(
        '╭',
        '╮',
        &[span(TITLE, "Processes · enter for the address space")],
        columns,
    ));
    drawing.lines.push(boxed(&header, columns));

    let space = context.rows.saturating_sub(drawing.lines.len() + 1);
    let mut keys = Vec::new();
    let mut rows = Vec::new();
    for (p, share) in members.iter().zip(&shares) {
        // Programs such as browsers name the role of a process in `--type=`.
        let role = p
            .command
            .split_whitespace()
            .find_map(|word| word.strip_prefix("--type="))
            .map_or_else(|| p.command.clone(), str::to_string);
        rows.push(vec![
            span(CYAN, format!("{:>7}  ", p.pid)),
            span(heat(p.cpu_percent), format!("{:>5.1}  ", p.cpu_percent)),
            span(TEXT, format!("{:>9}  ", format_memory(p.rss_kib))),
            span(
                VIOLET,
                format!("{:>9}  ", share.map_or("hidden".to_string(), format_memory)),
            ),
            span(TEXT, narrow(&role)),
        ]);
        keys.push(p.pid.to_string());
    }
    list_rows(&mut drawing, &keys, &rows, selected, space, columns);
    drawing.lines.push(edge('╰', '╯', &[], columns));
    drawing
}
