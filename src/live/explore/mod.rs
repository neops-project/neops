//! The system map: a picture of the running system that can be dug into.

mod findings;
mod overview;
mod ram;
mod space;

use std::collections::VecDeque;
use std::ops::Range;

use super::input::Key;
use super::sampler::Series;
use crate::canvas::Rect;
use crate::detail::History;
use crate::display::program_name;
use crate::memory::{self, Mapping, Physical};
use crate::process::Process;
use crate::system::{Mount, Snapshot};
use crate::ui::*;

const SELECTED: &str = "1;38;5;255;48;5;24";

#[derive(Debug, Clone, PartialEq)]
pub enum Level {
    Overview,
    Memory,
    /// The processes of one program.
    Program(String),
    /// The address space of one process.
    Space(u32),
}

/// Where Enter on a selected thing leads.
#[derive(Debug, Clone, PartialEq)]
pub enum Goto {
    Level(Level),
    /// Leave for the performance charts.
    Performance,
    /// Leave for the process list with this process open.
    Details(u32),
    Nothing,
}

/// Something that can be selected on the current level.
pub struct Item {
    key: String,
    /// Items of one group are next to each other on screen.
    group: u8,
    goto: Goto,
    explanation: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Click {
    Select(String),
    /// Back to the level at this depth.
    Crumb(usize),
}

pub struct Drawing {
    pub lines: Vec<Line>,
    pub clicks: Vec<(Rect, Click)>,
}

impl Drawing {
    fn message(text: &str) -> Self {
        Drawing {
            lines: vec![Line::new(), vec![span(WARN, format!("  {text}"))]],
            clicks: Vec::new(),
        }
    }
}

/// Everything about the system that the levels draw from.
pub struct Context<'a> {
    pub processes: &'a [Process],
    pub history: &'a History,
    pub snapshot: &'a Snapshot,
    pub series: &'a Series,
    pub physical: Physical,
    pub mounts: &'a [Mount],
    /// Established and listening TCP sockets.
    pub connections: (usize, usize),
    /// Page faults per second.
    pub faults: &'a VecDeque<f64>,
    pub columns: usize,
    pub rows: usize,
    /// Counts up to animate the connections.
    pub tick: usize,
}

/// The part of a list shown in `space` lines so that `selected` is visible.
fn list_window(total: usize, space: usize, selected: usize) -> Range<usize> {
    let start = selected
        .saturating_sub(space.saturating_sub(1))
        .min(total.saturating_sub(space));
    start..(start + space).min(total)
}

/// One level with what is selected on it.
struct Frame {
    level: Level,
    key: Option<String>,
    row: usize,
}

impl Frame {
    fn new(level: Level) -> Self {
        Frame {
            level,
            key: None,
            row: 0,
        }
    }
}

pub struct Explorer {
    /// The way down from the overview; the last entry is shown.
    stack: Vec<Frame>,
    explain: bool,
    /// Scrolls the list of mappings.
    scroll: usize,
    /// What could be selected when last drawn.
    items: Vec<Item>,
}

impl Default for Explorer {
    fn default() -> Self {
        Explorer {
            stack: vec![Frame::new(Level::Overview)],
            explain: false,
            scroll: 0,
            items: Vec::new(),
        }
    }
}

/// The item reached with an arrow key.
fn neighbour(items: &[Item], at: usize, key: Key) -> usize {
    let Some(current) = items.get(at) else {
        return 0;
    };
    let group = current.group;
    let members: Vec<usize> = (0..items.len())
        .filter(|&i| items[i].group == group)
        .collect();
    let position = members.iter().position(|&i| i == at).unwrap_or(0);
    let step = |delta: isize| {
        let to = position.saturating_add_signed(delta);
        members[to.min(members.len() - 1)]
    };
    // Lists run downwards; the other groups run sideways.
    let single = items.iter().all(|item| item.group == group);
    let list = single || group == overview::GROUP_FINDINGS;
    match key {
        Key::Up if list && position > 0 => step(-1),
        Key::Down if list => step(1),
        Key::Left if !list => step(-1),
        Key::Right if !list => step(1),
        Key::Up | Key::Down if !single => {
            let to = if key == Key::Up {
                group.checked_sub(1)
            } else {
                Some(group + 1)
            };
            let others: Vec<usize> = (0..items.len())
                .filter(|&i| Some(items[i].group) == to)
                .collect();
            // Land at about the same place from left to right.
            let along = position * others.len() / members.len();
            others
                .get(along.min(others.len().saturating_sub(1)))
                .copied()
                .unwrap_or(at)
        }
        _ => at,
    }
}

impl Explorer {
    fn frame(&self) -> &Frame {
        &self.stack[self.stack.len() - 1]
    }

    fn frame_mut(&mut self) -> &mut Frame {
        let last = self.stack.len() - 1;
        &mut self.stack[last]
    }

    /// Whether the picture moves and needs frequent redraws.
    pub fn animates(&self) -> bool {
        self.frame().level == Level::Overview
    }

    /// Goes straight to a level, keeping the way back to the overview.
    pub fn open(&mut self, level: Level) {
        self.stack.truncate(1);
        self.stack.push(Frame::new(level));
        self.scroll = 0;
    }

    pub fn back(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
            self.scroll = 0;
        }
    }

    /// The process that actions such as ending would apply to.
    pub fn selected_pid(&self) -> Option<u32> {
        match self.frame().level {
            Level::Space(pid) => Some(pid),
            Level::Program(_) => self.items.get(self.frame().row)?.key.parse().ok(),
            _ => None,
        }
    }

    fn select(&mut self, row: usize) {
        if let Some(item) = self.items.get(row) {
            let key = item.key.clone();
            let frame = self.frame_mut();
            (frame.row, frame.key) = (row, Some(key));
            self.scroll = 0;
        }
    }

    /// Follows the selected item. Returns where to go outside of this view.
    fn activate(&mut self) -> Option<Goto> {
        match self.items.get(self.frame().row)?.goto.clone() {
            Goto::Level(level) => {
                self.stack.push(Frame::new(level));
                self.scroll = 0;
                None
            }
            Goto::Nothing => None,
            outside => Some(outside),
        }
    }

    pub fn click(&mut self, click: Click) -> Option<Goto> {
        match click {
            Click::Crumb(depth) => self.stack.truncate(depth + 1),
            Click::Select(key) => {
                let row = self.items.iter().position(|item| item.key == key)?;
                // A second click on the selection opens it.
                if self.frame().key.as_deref() == Some(&key) {
                    return self.activate();
                }
                self.select(row);
            }
        }
        None
    }

    pub fn key(&mut self, key: Key) -> Option<Goto> {
        let row = self.frame().row;
        let in_space = matches!(self.frame().level, Level::Space(_));
        match key {
            Key::Enter => return self.activate(),
            Key::Escape | Key::Backspace => self.back(),
            Key::Char('e') => self.explain = !self.explain,
            Key::Up | Key::Down | Key::Left | Key::Right => {
                self.select(neighbour(&self.items, row, key));
            }
            Key::PageDown | Key::ScrollDown if in_space => self.scroll += 5,
            Key::PageUp | Key::ScrollUp if in_space => self.scroll = self.scroll.saturating_sub(5),
            Key::PageDown => self.select((row + 10).min(self.items.len().saturating_sub(1))),
            Key::PageUp => self.select(row.saturating_sub(10)),
            Key::ScrollDown => self.select(neighbour(&self.items, row, Key::Down)),
            Key::ScrollUp => self.select(neighbour(&self.items, row, Key::Up)),
            _ => {}
        }
        None
    }

    /// The path to the current level; each part can be clicked.
    fn breadcrumb(&self, processes: &[Process]) -> (Line, Vec<(Rect, Click)>) {
        let mut line = vec![span(TEXT, " ")];
        let mut clicks = Vec::new();
        for (depth, frame) in self.stack.iter().enumerate() {
            let name = match &frame.level {
                Level::Overview => "System".to_string(),
                Level::Memory => "Memory".to_string(),
                Level::Program(name) => narrow(name),
                Level::Space(pid) => processes
                    .iter()
                    .find(|p| p.pid == *pid)
                    .map_or(format!("PID {pid}"), |p| {
                        format!("{} {pid}", narrow(&program_name(&p.command)))
                    }),
            };
            if depth > 0 {
                line.push(span(FAINT, " › "));
            }
            let area = Rect {
                x: width(&line),
                y: 0,
                w: name.chars().count(),
                h: 1,
            };
            clicks.push((area, Click::Crumb(depth)));
            let last = depth + 1 == self.stack.len();
            line.push(span(if last { TITLE } else { MUTED }, name));
        }
        if self.stack.len() > 1 {
            line.push(span(FAINT, "    esc goes back"));
        } else {
            line.push(span(FAINT, "    enter digs deeper · e explains"));
        }
        (line, clicks)
    }

    pub fn render(&mut self, mut context: Context) -> Drawing {
        // The first line is the breadcrumb.
        context.rows = context.rows.saturating_sub(1);
        let level = self.frame().level.clone();

        let found = match level {
            Level::Overview => findings::find(&context),
            _ => Vec::new(),
        };
        let mappings: Result<Vec<Mapping>, _> = match level {
            Level::Space(pid) => memory::mappings(pid),
            _ => Ok(Vec::new()),
        };
        self.items = match &level {
            Level::Overview => overview::items(&context, &found),
            Level::Memory => ram::memory_items(&context),
            Level::Program(name) => ram::program_items(&context, name),
            Level::Space(_) => space::items(mappings.as_deref().unwrap_or_default()),
        };

        // Keep the selection on the same thing although lists are re-sorted.
        let explain = self.explain;
        let items = &self.items;
        let last = self.stack.len() - 1;
        let frame = &mut self.stack[last];
        frame.row = match &frame.key {
            Some(key) => items
                .iter()
                .position(|item| &item.key == key)
                .unwrap_or(frame.row),
            // The memory box is the most interesting place to start.
            None => items.iter().position(|i| i.key == "memory").unwrap_or(0),
        }
        .min(items.len().saturating_sub(1));
        let row = frame.row;
        let selected = items.get(row);
        let explanation = selected.filter(|_| explain).map(|item| item.explanation);

        let mut drawing = match &level {
            Level::Overview => overview::render(
                &context,
                &found,
                selected.map_or("", |item| &item.key),
                explanation,
            ),
            Level::Memory => ram::memory_level(&context, items, row),
            Level::Program(name) => ram::program_level(&context, name, row),
            Level::Space(pid) => space::render(&context, *pid, &mappings, row, &mut self.scroll),
        };

        // Lower levels show the explanation below the picture.
        if let (Some(text), false) = (explanation, level == Level::Overview) {
            let content: Vec<Line> = words(text, context.columns.saturating_sub(4))
                .into_iter()
                .map(|line| vec![span(TEXT, line)])
                .collect();
            let box_lines = panel("What is this?  (e closes)", &content, context.columns);
            drawing
                .lines
                .resize(context.rows.saturating_sub(box_lines.len()), Line::new());
            drawing.lines.extend(box_lines);
        }

        let (crumbs, mut clicks) = self.breadcrumb(context.processes);
        clicks.extend(drawing.clicks.into_iter().map(|(mut area, click)| {
            area.y += 1;
            (area, click)
        }));
        let mut lines = vec![crumbs];
        lines.append(&mut drawing.lines);
        Drawing { lines, clicks }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(groups: &[u8]) -> Vec<Item> {
        groups
            .iter()
            .enumerate()
            .map(|(i, &group)| Item {
                key: i.to_string(),
                group,
                goto: Goto::Nothing,
                explanation: "",
            })
            .collect()
    }

    #[test]
    fn arrows_move_within_and_between_rows() {
        // Three programs, four kernel boxes, two findings.
        let map = items(&[0, 0, 0, 1, 1, 1, 1, 2, 2]);
        assert_eq!(neighbour(&map, 0, Key::Right), 1);
        assert_eq!(neighbour(&map, 2, Key::Right), 2);
        assert_eq!(neighbour(&map, 2, Key::Down), 5);
        assert_eq!(neighbour(&map, 5, Key::Down), 8);
        assert_eq!(neighbour(&map, 8, Key::Up), 7);
        assert_eq!(neighbour(&map, 7, Key::Up), 3);
        // A single list moves up and down.
        let list = items(&[0, 0, 0]);
        assert_eq!(neighbour(&list, 0, Key::Down), 1);
        assert_eq!(neighbour(&list, 0, Key::Up), 0);
    }

    #[test]
    fn digs_down_and_comes_back() {
        let mut explorer = Explorer {
            items: vec![Item {
                key: "memory".to_string(),
                group: 1,
                goto: Goto::Level(Level::Memory),
                explanation: "",
            }],
            ..Explorer::default()
        };
        assert_eq!(explorer.key(Key::Enter), None);
        assert_eq!(explorer.frame().level, Level::Memory);
        assert!(!explorer.animates());
        explorer.key(Key::Escape);
        explorer.key(Key::Escape);
        assert_eq!(explorer.frame().level, Level::Overview);
    }

    #[test]
    fn lists_keep_the_selection_visible() {
        assert_eq!(list_window(20, 5, 0), 0..5);
        assert_eq!(list_window(20, 5, 7), 3..8);
        assert_eq!(list_window(3, 5, 2), 0..3);
    }
}
