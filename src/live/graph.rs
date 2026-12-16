//! The interactive family graph: parent, siblings and children of one process.

use std::collections::HashMap;

use crate::canvas::{Canvas, Rect};
use crate::detail::History;
use crate::display::{format_memory, program_name};
use crate::process::Process;
use crate::ui::*;

const BOX_HEIGHT: usize = 4;
const GAP: usize = 7;
const MAX_BOX_WIDTH: usize = 34;
const MIN_WIDTH: usize = 66;
/// How many readings the small chart in each box shows.
const SPARK: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Parent,
    Child,
    Previous,
    Next,
}

struct Family<'a> {
    by_pid: HashMap<u32, &'a Process>,
    children: HashMap<u32, Vec<u32>>,
    roots: Vec<u32>,
}

impl<'a> Family<'a> {
    fn new(processes: &'a [Process]) -> Self {
        let by_pid: HashMap<u32, &Process> = processes.iter().map(|p| (p.pid, p)).collect();
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut roots = Vec::new();
        for p in processes {
            if p.ppid != p.pid && by_pid.contains_key(&p.ppid) {
                children.entry(p.ppid).or_default().push(p.pid);
            } else {
                roots.push(p.pid);
            }
        }
        roots.sort_unstable();
        children.values_mut().for_each(|pids| pids.sort_unstable());
        Family {
            by_pid,
            children,
            roots,
        }
    }

    fn parent(&self, pid: u32) -> Option<u32> {
        let parent = self.by_pid.get(&pid)?.ppid;
        (parent != pid && self.by_pid.contains_key(&parent)).then_some(parent)
    }

    fn siblings(&self, pid: u32) -> &[u32] {
        self.parent(pid)
            .and_then(|parent| self.children.get(&parent))
            .unwrap_or(&self.roots)
    }

    fn children(&self, pid: u32) -> &[u32] {
        self.children.get(&pid).map_or(&[], Vec::as_slice)
    }
}

/// The process reached from `focus` with an arrow key, if there is one.
pub fn step(processes: &[Process], focus: u32, step: Step) -> Option<u32> {
    let family = Family::new(processes);
    let siblings = family.siblings(focus);
    let at = siblings.iter().position(|&pid| pid == focus)?;
    match step {
        Step::Parent => family.parent(focus),
        Step::Child => family.children(focus).first().copied(),
        Step::Previous => at.checked_sub(1).map(|i| siblings[i]),
        Step::Next => siblings.get(at + 1).copied(),
    }
}

/// The part of a column of `count` boxes that is shown, keeping `at` in view.
fn visible(count: usize, at: usize, slots: usize) -> std::ops::Range<usize> {
    let start = at
        .saturating_sub(slots / 2)
        .min(count.saturating_sub(slots));
    start..(start + slots).min(count)
}

fn draw_box(
    canvas: &mut Canvas,
    area: Rect,
    p: &Process,
    kids: usize,
    history: &History,
    focused: bool,
) {
    let border = if focused {
        TITLE
    } else if p.cpu_percent >= 10.0 {
        heat(p.cpu_percent)
    } else {
        FAINT
    };
    canvas.fill(area, TEXT);
    canvas.frame(area, border, focused);
    let room = area.w.saturating_sub(4);

    let count = if kids > 0 {
        format!(" ▸{kids}")
    } else {
        String::new()
    };
    let name = narrow(&program_name(&p.command));
    let name = truncate(&name, room.saturating_sub(count.chars().count()));
    let name_style = match p.state {
        'Z' => BAD,
        'R' => GOOD,
        _ => BOLD,
    };
    canvas.text(area.x + 2, area.y + 1, &name, name_style);
    canvas.text(
        area.x + 2 + room - count.chars().count(),
        area.y + 1,
        &count,
        VIOLET,
    );

    // Narrow boxes get a shorter chart, so that the numbers stay whole.
    let bars = room.saturating_sub(15).clamp(2, SPARK);
    let samples = history.of(p);
    let recent = &samples[samples.len().saturating_sub(bars)..];
    let spark: String = recent.iter().map(|s| column(s.cpu)).collect();
    canvas.line(
        area.x + 2,
        area.y + 2,
        &fit(
            &[
                span(CYAN, format!("{spark:·>bars$}")),
                span(heat(p.cpu_percent), format!(" {:>5.1}%", p.cpu_percent)),
                span(MUTED, format!(" {}", format_memory(p.rss_kib))),
            ],
            room,
        ),
    );
    // The pid sits in the lower border.
    let pid = format!(" {} ", p.pid);
    canvas.text(
        area.x + area.w.saturating_sub(pid.len() + 2),
        area.y + 3,
        &pid,
        MUTED,
    );
}

/// Connects the right edge of one box with the left edges of others.
fn connect(canvas: &mut Canvas, from: Rect, to: &[Rect]) {
    if to.is_empty() {
        return;
    }
    let start = from.x + from.w;
    let trunk = start + GAP / 2;
    let source = from.y + 1;
    canvas.across(start, trunk, source, BLUE);
    let rows = to.iter().map(|area| area.y + 1);
    let top = rows.clone().min().unwrap_or(source).min(source);
    let bottom = rows.max().unwrap_or(source).max(source);
    canvas.down(trunk, top, bottom, BLUE);
    for area in to {
        canvas.across(trunk, area.x - 1, area.y + 1, BLUE);
        canvas.put(area.x - 1, area.y + 1, '▶', BLUE);
    }
}

pub struct Drawing {
    pub lines: Vec<Line>,
    /// Where each process is drawn, for clicks.
    pub boxes: Vec<(Rect, u32)>,
}

fn message(text: &str) -> Drawing {
    Drawing {
        lines: vec![vec![span(WARN, format!("  {text}"))]],
        boxes: Vec::new(),
    }
}

pub fn render(
    processes: &[Process],
    focus: u32,
    history: &History,
    columns: usize,
    rows: usize,
) -> Drawing {
    let family = Family::new(processes);
    let Some(&process) = family.by_pid.get(&focus) else {
        return message("No process selected.");
    };
    // Two lines above and below the graph are used for text.
    let height = rows.saturating_sub(3);
    if columns < MIN_WIDTH || height < BOX_HEIGHT + 2 {
        return message("The graph needs a larger window.");
    }

    let width = ((columns - 2 * GAP) / 3).min(MAX_BOX_WIDTH);
    let left = (columns - 3 * width - 2 * GAP) / 2;
    let x = |i: usize| left + i * (width + GAP);
    // The first and last line stay free for "more" hints.
    let slots = ((height - 2) / BOX_HEIGHT).max(1);
    let mut canvas = Canvas::new(columns, height);
    let mut boxes = Vec::new();

    let place = |canvas: &mut Canvas, column: usize, pids: &[u32], at: usize, top: usize| {
        let shown = visible(pids.len(), at, slots);
        let areas: Vec<(Rect, u32)> = shown
            .clone()
            .enumerate()
            .map(|(row, i)| {
                let area = Rect {
                    x: x(column),
                    y: top + row * BOX_HEIGHT,
                    w: width,
                    h: BOX_HEIGHT,
                };
                (area, pids[i])
            })
            .collect();
        if shown.start > 0 {
            let hint = format!("▲ {} more", shown.start);
            canvas.text(x(column) + 2, top.saturating_sub(1), &hint, MUTED);
        }
        if shown.end < pids.len() {
            let hint = format!("▼ {} more", pids.len() - shown.end);
            canvas.text(x(column) + 2, top + shown.len() * BOX_HEIGHT, &hint, MUTED);
        }
        areas
    };

    let siblings = family.siblings(focus);
    let at = siblings.iter().position(|&pid| pid == focus).unwrap_or(0);
    let middle = place(&mut canvas, 1, siblings, at, 1);
    let focused = middle
        .iter()
        .find(|(_, pid)| *pid == focus)
        .map_or(middle[0].0, |(area, _)| *area);

    let kids = family.children(focus);
    let kid_count = kids.len().min(slots);
    // Start level with the focused box if everything still fits below it.
    let kid_top = focused.y.min(1 + (slots - kid_count) * BOX_HEIGHT);
    let right = place(&mut canvas, 2, kids, 0, kid_top);

    let parent: Vec<u32> = family.parent(focus).into_iter().collect();
    let first = place(&mut canvas, 0, &parent, 0, focused.y);

    if let Some((area, _)) = first.first() {
        let targets: Vec<Rect> = middle.iter().map(|(area, _)| *area).collect();
        connect(&mut canvas, *area, &targets);
    }
    let targets: Vec<Rect> = right.iter().map(|(area, _)| *area).collect();
    connect(&mut canvas, focused, &targets);

    for (area, pid) in first.into_iter().chain(middle).chain(right) {
        let p = family.by_pid[&pid];
        draw_box(
            &mut canvas,
            area,
            p,
            family.children(pid).len(),
            history,
            pid == focus,
        );
        boxes.push((area, pid));
    }

    // The chain of parents above the graph.
    let mut chain = vec![narrow(&program_name(&process.command))];
    let mut pid = focus;
    while let Some(parent) = family.parent(pid).filter(|_| chain.len() < 16) {
        chain.push(narrow(&program_name(&family.by_pid[&parent].command)));
        pid = parent;
    }
    chain.reverse();
    let focus_name = chain.pop().unwrap_or_default();
    let mut breadcrumb = vec![span(MUTED, "  ")];
    for name in chain {
        breadcrumb.push(span(MUTED, format!("{name} › ")));
    }
    breadcrumb.push(span(TITLE, focus_name));

    let mut lines = vec![breadcrumb];
    lines.extend(canvas.lines());
    lines.push(vec![
        span(MUTED, "  command "),
        span(TEXT, narrow(&process.command)),
    ]);
    lines.push(vec![span(
        FAINT,
        "  ← parent   → child   ↑↓ sibling   enter details   click a box",
    )]);
    // The canvas starts below the breadcrumb.
    boxes.iter_mut().for_each(|(area, _)| area.y += 1);
    Drawing { lines, boxes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::process;

    #[test]
    fn walks_the_family() {
        let list = [process(1, 0), process(2, 1), process(3, 1), process(4, 2)];
        assert_eq!(step(&list, 2, Step::Parent), Some(1));
        assert_eq!(step(&list, 2, Step::Child), Some(4));
        assert_eq!(step(&list, 2, Step::Next), Some(3));
        assert_eq!(step(&list, 3, Step::Previous), Some(2));
        assert_eq!(step(&list, 3, Step::Next), None);
        assert_eq!(step(&list, 1, Step::Parent), None);
    }

    #[test]
    fn draws_parent_siblings_and_children() {
        let list = [process(1, 0), process(2, 1), process(3, 1), process(4, 2)];
        let drawing = render(&list, 2, &History::default(), 100, 30);
        let pids: Vec<u32> = drawing.boxes.iter().map(|(_, pid)| *pid).collect();
        assert_eq!(pids, [1, 2, 3, 4]);
        for line in &drawing.lines {
            assert!(width(line) <= 100);
        }
    }

    #[test]
    fn keeps_the_focus_visible() {
        assert_eq!(visible(20, 0, 5), 0..5);
        assert_eq!(visible(20, 10, 5), 8..13);
        assert_eq!(visible(20, 19, 5), 15..20);
        assert_eq!(visible(2, 1, 5), 0..2);
    }
}
