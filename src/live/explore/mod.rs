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
    /// The performance charts.
    Performance,
    /// The process list with the details of this process.
    Details(u32),
    Nothing,
}

/// Something that can be selected on the current level.
pub struct Item {
    key: String,
    /// Items of one group are next to each other on screen.
    group: u8,
    pub goto: Goto,
    explanation: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Click {
    Select(String),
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
#[derive(Clone)]
pub struct Frame {
    pub level: Level,
    key: Option<String>,
    row: usize,
    /// Scrolls the list of mappings.
    scroll: usize,
    pub explain: bool,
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

impl Frame {
    pub fn new(level: Level) -> Self {
        Frame {
            level,
            key: None,
            row: 0,
            scroll: 0,
            explain: false,
        }
    }

    pub fn selected<'a>(&self, items: &'a [Item]) -> Option<&'a Item> {
        items.get(self.row)
    }

    /// The process that actions such as ending would apply to.
    pub fn selected_pid(&self, items: &[Item]) -> Option<u32> {
        match self.level {
            Level::Space(pid) => Some(pid),
            Level::Program(_) => self.selected(items)?.key.parse().ok(),
            _ => None,
        }
    }

    fn select(&mut self, items: &[Item], row: usize) {
        if let Some(item) = items.get(row) {
            (self.row, self.key) = (row, Some(item.key.clone()));
            self.scroll = 0;
        }
    }

    /// Selects what was clicked. Returns `true` if it already was selected,
    /// which means it should be opened.
    pub fn click(&mut self, items: &[Item], click: Click) -> bool {
        let Click::Select(key) = click;
        let Some(row) = items.iter().position(|item| item.key == key) else {
            return false;
        };
        let again = row == self.row;
        self.select(items, row);
        again
    }

    pub fn key(&mut self, items: &[Item], key: Key) {
        let row = self.row;
        let in_space = matches!(self.level, Level::Space(_));
        match key {
            Key::Char('e') => self.explain = !self.explain,
            Key::Up | Key::Down | Key::Left | Key::Right => {
                self.select(items, neighbour(items, row, key));
            }
            Key::PageDown | Key::ScrollDown if in_space => self.scroll += 5,
            Key::PageUp | Key::ScrollUp if in_space => self.scroll = self.scroll.saturating_sub(5),
            Key::PageDown => self.select(items, (row + 10).min(items.len().saturating_sub(1))),
            Key::PageUp => self.select(items, row.saturating_sub(10)),
            Key::ScrollDown => self.select(items, neighbour(items, row, Key::Down)),
            Key::ScrollUp => self.select(items, neighbour(items, row, Key::Up)),
            _ => {}
        }
    }

    /// Draws the level and returns what can be selected on it.
    pub fn render(&mut self, context: Context) -> (Drawing, Vec<Item>) {
        let level = self.level.clone();
        let found = match level {
            Level::Overview => findings::find(&context),
            _ => Vec::new(),
        };
        let mappings: Result<Vec<Mapping>, _> = match level {
            Level::Space(pid) => memory::mappings(pid),
            _ => Ok(Vec::new()),
        };
        let items = match &level {
            Level::Overview => overview::items(&context, &found),
            Level::Memory => ram::memory_items(&context),
            Level::Program(name) => ram::program_items(&context, name),
            Level::Space(_) => space::items(mappings.as_deref().unwrap_or_default()),
        };

        // Keep the selection on the same thing although lists are re-sorted.
        self.row = match &self.key {
            Some(key) => items
                .iter()
                .position(|item| &item.key == key)
                .unwrap_or(self.row),
            // The memory box is the most interesting place to start.
            None => items.iter().position(|i| i.key == "memory").unwrap_or(0),
        }
        .min(items.len().saturating_sub(1));
        let row = self.row;
        let selected = items.get(row);
        let explanation = selected
            .filter(|_| self.explain)
            .map(|item| item.explanation);

        let mut drawing = match &level {
            Level::Overview => overview::render(
                &context,
                &found,
                selected.map_or("", |item| &item.key),
                explanation,
            ),
            Level::Memory => ram::memory_level(&context, &items, row),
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
        (drawing, items)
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
    fn a_second_click_opens() {
        let list = items(&[0, 0]);
        let mut frame = Frame::new(Level::Memory);
        assert!(!frame.click(&list, Click::Select("1".to_string())));
        assert!(frame.click(&list, Click::Select("1".to_string())));
    }

    #[test]
    fn lists_keep_the_selection_visible() {
        assert_eq!(list_window(20, 5, 0), 0..5);
        assert_eq!(list_window(20, 5, 7), 3..8);
        assert_eq!(list_window(3, 5, 2), 0..3);
    }
}
