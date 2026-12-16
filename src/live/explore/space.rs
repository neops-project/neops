//! The deepest level: the address space of one process, drawn as a tower.

use super::{list_window, Click, Context, Drawing, Goto, Item};
use crate::canvas::{Canvas, Rect};
use crate::display::{format_memory, program_name};
use crate::memory::{Kind, Mapping};
use crate::ui::*;

/// Width of the solid block in front of each label.
const BLOCK: usize = 8;

struct Region {
    kind: Kind,
    size_kib: u64,
    resident_kib: u64,
    mappings: usize,
}

/// Adds up the mappings of each kind, in the order of a typical layout.
fn regions(mappings: &[Mapping]) -> Vec<Region> {
    Kind::ALL
        .iter()
        .filter_map(|&kind| {
            let own = mappings.iter().filter(|m| m.kind == kind);
            let count = own.clone().count();
            (count > 0).then(|| Region {
                kind,
                size_kib: own.clone().map(|m| m.size_kib).sum(),
                resident_kib: own.map(|m| m.resident_kib).sum(),
                mappings: count,
            })
        })
        .collect()
}

/// Heights for the blocks: at least 2 lines each, the rest by the square root
/// of the resident size, so that small regions stay visible.
fn heights(sizes: &[u64], room: usize) -> Vec<usize> {
    let least = if room >= sizes.len() * 2 { 2 } else { 1 };
    let spare = room.saturating_sub(sizes.len() * least);
    let total: f64 = sizes.iter().map(|&s| (s as f64).sqrt()).sum();
    sizes
        .iter()
        .map(|&s| {
            let share = (s as f64).sqrt() / total.max(1.0);
            least + (share * spare as f64).floor() as usize
        })
        .collect()
}

fn color(kind: Kind) -> &'static str {
    match kind {
        Kind::Kernel => MUTED,
        Kind::Stack => WARN,
        Kind::Libraries => CYAN,
        Kind::Files => BLUE,
        Kind::Shared => GOOD,
        Kind::Anonymous => VIOLET,
        Kind::Heap => BAD,
        Kind::Data => BLUE,
        Kind::Code => GOOD,
    }
}

fn glyph(kind: Kind) -> char {
    match kind {
        Kind::Kernel => '░',
        Kind::Stack | Kind::Heap | Kind::Anonymous => '█',
        Kind::Libraries | Kind::Code => '▓',
        Kind::Files | Kind::Shared | Kind::Data => '▒',
    }
}

pub fn items(mappings: &[Mapping]) -> Vec<Item> {
    regions(mappings)
        .iter()
        .map(|region| Item {
            key: region.kind.name().to_string(),
            group: 0,
            goto: Goto::Nothing,
            explanation: region.kind.explanation(),
        })
        .collect()
}

pub fn render(
    context: &Context,
    pid: u32,
    mappings: &Result<Vec<Mapping>, &'static str>,
    selected: usize,
    scroll: &mut usize,
) -> Drawing {
    let Some(process) = context.processes.iter().find(|p| p.pid == pid) else {
        return Drawing::message("This process has exited.");
    };
    let mappings = match mappings {
        Ok(mappings) => mappings,
        Err(reason) => return Drawing::message(reason),
    };
    if mappings.is_empty() {
        return Drawing::message(
            "A kernel thread has no address space of its own; it lives in kernel memory.",
        );
    }
    let (columns, rows) = (context.columns, context.rows);
    if columns < 72 || rows < 14 {
        return Drawing::message("The address space needs a window of at least 72×18.");
    }

    let regions = regions(mappings);
    let mut canvas = Canvas::new(columns, rows);
    let mut clicks = Vec::new();
    let left = (columns * 2 / 5).clamp(36, 54);

    let reserved: u64 = regions.iter().map(|r| r.size_kib).sum();
    canvas.line(
        1,
        0,
        &[
            span(TITLE, narrow(&program_name(&process.command))),
            span(MUTED, format!("  PID {pid}   in RAM ")),
            span(BOLD, format_memory(process.rss_kib)),
            span(MUTED, "   reserved "),
            span(TEXT, format_memory(reserved)),
            span(MUTED, format!("   {} mappings", mappings.len())),
        ],
    );

    canvas.text(1, 1, "high addresses", FAINT);
    // Lines for the two labels and the gap below the stack.
    let room = rows.saturating_sub(5);
    let sizes: Vec<u64> = regions.iter().map(|r| r.resident_kib.max(1)).collect();
    let mut y = 2;
    for (i, (region, height)) in regions.iter().zip(heights(&sizes, room)).enumerate() {
        let marked = i == selected;
        for row in 0..height.min(rows.saturating_sub(y + 1)) {
            let block = glyph(region.kind).to_string().repeat(BLOCK);
            canvas.text(2, y + row, &block, color(region.kind));
        }
        if marked {
            canvas.text(0, y, "▶", TITLE);
        }
        let style = if marked { super::SELECTED } else { BOLD };
        canvas.text(BLOCK + 4, y, region.kind.name(), style);
        let numbers = format!(
            "{} of {}",
            format_memory(region.resident_kib),
            format_memory(region.size_kib)
        );
        if height >= 2 {
            canvas.text(BLOCK + 4, y + 1, &numbers, MUTED);
        } else {
            let used = format_memory(region.resident_kib);
            canvas.text(left.saturating_sub(used.len() + 2), y, &used, MUTED);
        }
        let area = Rect {
            x: 0,
            y,
            w: left,
            h: height,
        };
        clicks.push((area, Click::Select(region.kind.name().to_string())));
        y += height;
        // Most of the address space is not used at all.
        if region.kind == Kind::Stack && y < rows.saturating_sub(1) {
            canvas.text(2, y, "┊  ┊   unused addresses", FAINT);
            y += 1;
        }
    }
    canvas.text(1, y.min(rows - 1), "low addresses", FAINT);

    // The mappings of the selected region.
    if let Some(region) = regions.get(selected) {
        let area = Rect {
            x: left,
            y: 1,
            w: columns - left,
            h: rows - 1,
        };
        canvas.frame(area, FAINT, false);
        let inner = area.w.saturating_sub(4);
        let title = format!(" {} · {} mappings ", region.kind.name(), region.mappings);
        canvas.text(left + 2, 1, &title, TITLE);

        let explanation = words(region.kind.explanation(), inner);
        let mut line = 2;
        for text in &explanation {
            canvas.text(left + 2, line, text, TEXT);
            line += 1;
        }
        let header = format!("{:>8} {:>8} {:<4} NAME", "IN RAM", "SIZE", "PERM");
        canvas.text(left + 2, line + 1, &header, MUTED);
        line += 2;

        let mut own: Vec<&Mapping> = mappings.iter().filter(|m| m.kind == region.kind).collect();
        own.sort_by_key(|m| std::cmp::Reverse(m.resident_kib));
        let space = (rows - 1).saturating_sub(line);
        *scroll = (*scroll).min(own.len().saturating_sub(space));
        let shown = list_window(own.len(), space, *scroll + space.saturating_sub(1));
        for mapping in &own[shown.clone()] {
            let name = mapping.name.rsplit('/').next().unwrap_or("");
            let name = if name.is_empty() { "(no name)" } else { name };
            canvas.line(
                left + 2,
                line,
                &fit(
                    &[
                        span(TEXT, format!("{:>8} ", format_memory(mapping.resident_kib))),
                        span(MUTED, format!("{:>8} ", format_memory(mapping.size_kib))),
                        span(CYAN, format!("{:<4} ", mapping.permissions)),
                        span(TEXT, narrow(name)),
                    ],
                    inner,
                ),
            );
            line += 1;
        }
        if own.len() > space {
            let hint = format!(" {}-{} · PgDn/PgUp ", shown.start + 1, shown.end);
            canvas.text(left + 2, rows - 1, &hint, MUTED);
        }
    }

    Drawing {
        lines: canvas.lines(),
        clicks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_fit_and_grow_with_size() {
        let sizes = [4, 100_000, 400];
        let tall = heights(&sizes, 30);
        assert!(tall.iter().sum::<usize>() <= 30);
        assert!(tall[1] > tall[2] && tall[2] >= 2);
        assert_eq!(heights(&sizes, 3), [1, 1, 1]);
    }
}
