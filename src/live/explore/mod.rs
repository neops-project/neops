//! The system map: a picture of the running system that can be dug into.

mod files;
mod findings;
mod network;
mod overview;
mod ram;
mod services;
mod space;

use std::collections::{HashMap, VecDeque};
use std::ops::Range;

use super::input::Key;
use super::sampler::Series;
use crate::canvas::Rect;
use crate::detail::History;
use crate::memory::{self, Mapping, Physical};
use crate::process::Process;
use crate::sockets::Owner;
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
    Network,
    /// The sockets of one program or user.
    Sockets(Owner),
    Files,
    /// The programs using the filesystem mounted here.
    Mount(String),
    /// The files one process has open on a filesystem.
    OpenFiles(u32, String),
    Services,
    /// The processes in one control group.
    Service(String),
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
    /// The process that actions such as ending apply to.
    pid: Option<u32>,
}

impl Item {
    fn new(key: String, goto: Goto, explanation: &'static str) -> Self {
        Item {
            key,
            group: 0,
            goto,
            explanation,
            pid: None,
        }
    }

    fn of(self, pid: Option<u32>) -> Self {
        Item { pid, ..self }
    }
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
    pub users: &'a HashMap<u32, String>,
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

/// A level made of a summary and a list to dig into.
struct Listing {
    title: String,
    summary: Vec<Line>,
    list_title: &'static str,
    /// The names of the columns.
    header: String,
    items: Vec<Item>,
    rows: Vec<Line>,
    /// Said instead of everything else if there is nothing to show.
    gone: Option<&'static str>,
}

impl Listing {
    fn new(title: String, summary: Vec<Line>, list_title: &'static str, header: String) -> Self {
        Listing {
            title,
            summary,
            list_title,
            header,
            items: Vec::new(),
            rows: Vec::new(),
            gone: None,
        }
    }

    fn gone(reason: &'static str) -> Self {
        Listing {
            gone: Some(reason),
            ..Listing::new(String::new(), Vec::new(), "", String::new())
        }
    }

    fn add(&mut self, item: Item, row: Line) {
        self.items.push(item);
        self.rows.push(row);
    }

    fn draw(&self, columns: usize, rows: usize, selected: usize) -> Drawing {
        if let Some(reason) = self.gone {
            return Drawing::message(reason);
        }
        let mut lines = panel(&self.title, &self.summary, columns);
        // A small window shows the list only.
        if lines.len() + 8 > rows {
            lines.clear();
        }
        let mut drawing = Drawing {
            lines,
            clicks: Vec::new(),
        };
        let title = [span(TITLE, self.list_title)];
        drawing.lines.push(edge('╭', '╮', &title, columns));
        let header = [span(MUTED, self.header.clone())];
        drawing.lines.push(boxed(&header, columns));
        let space = rows.saturating_sub(drawing.lines.len() + 1);
        let keys: Vec<String> = self.items.iter().map(|item| item.key.clone()).collect();
        list_rows(&mut drawing, &keys, &self.rows, selected, space, columns);
        if self.rows.is_empty() {
            let nothing = [span(MUTED, "nothing to show")];
            drawing.lines.push(boxed(&nothing, columns));
        }
        drawing.lines.push(edge('╰', '╯', &[], columns));
        drawing
    }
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
            _ => self.selected(items)?.pid,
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
    pub fn render(&mut self, mut context: Context) -> (Drawing, Vec<Item>) {
        let level = self.level.clone();
        let found = match level {
            Level::Overview => findings::find(&context),
            _ => Vec::new(),
        };
        let mappings: Result<Vec<Mapping>, _> = match level {
            Level::Space(pid) => memory::mappings(pid),
            _ => Ok(Vec::new()),
        };
        let mut listing = match &level {
            Level::Network => Some(network::overview(&context)),
            Level::Sockets(owner) => Some(network::of_owner(&context, *owner)),
            Level::Files => Some(files::filesystems(&context)),
            Level::Mount(path) => Some(files::users_of(&context, path)),
            Level::OpenFiles(pid, path) => Some(files::of_process(&context, *pid, path)),
            Level::Services => Some(services::all(&context)),
            Level::Service(path) => Some(services::one(&context, path)),
            Level::Overview | Level::Memory | Level::Program(_) | Level::Space(_) => None,
        };
        let items = match (&level, &mut listing) {
            (_, Some(listing)) => std::mem::take(&mut listing.items),
            (Level::Overview, _) => overview::items(&context, &found),
            (Level::Memory, _) => ram::memory_items(&context),
            (Level::Program(name), _) => ram::program_items(&context, name),
            (Level::Space(_), _) => space::items(mappings.as_deref().unwrap_or_default()),
            _ => Vec::new(),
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

        // Lower levels show the explanation below, so they get less room.
        let below = match explanation {
            Some(text) if level != Level::Overview => {
                let content: Vec<Line> = words(text, context.columns.saturating_sub(4))
                    .into_iter()
                    .map(|line| vec![span(TEXT, line)])
                    .collect();
                panel("What is this?  (e closes)", &content, context.columns)
            }
            _ => Vec::new(),
        };
        let rows = context.rows;
        context.rows = rows.saturating_sub(below.len());

        let mut drawing = match (&level, listing) {
            (_, Some(mut listing)) => {
                // The list was drawn from the items that were just taken out.
                listing.items = items;
                let drawing = listing.draw(context.columns, context.rows, row);
                return (finish(drawing, below, rows), listing.items);
            }
            (Level::Overview, _) => overview::render(
                &context,
                &found,
                selected.map_or("", |item| &item.key),
                explanation,
            ),
            (Level::Memory, _) => ram::memory_level(&context, &items, row),
            (Level::Program(name), _) => ram::program_level(&context, name, row),
            (Level::Space(pid), _) => {
                space::render(&context, *pid, &mappings, row, &mut self.scroll)
            }
            _ => Drawing::message(""),
        };
        drawing = finish(drawing, below, rows);
        (drawing, items)
    }
}

/// Puts the explanation at the bottom of the screen.
fn finish(mut drawing: Drawing, below: Vec<Line>, rows: usize) -> Drawing {
    if !below.is_empty() {
        drawing
            .lines
            .resize(rows.saturating_sub(below.len()), Line::new());
        drawing.lines.extend(below);
    }
    drawing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(groups: &[u8]) -> Vec<Item> {
        groups
            .iter()
            .enumerate()
            .map(|(i, &group)| Item {
                group,
                ..Item::new(i.to_string(), Goto::Nothing, "")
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
    fn long_lists_scroll_to_the_selection() {
        let mut listing = Listing::new("T".to_string(), Vec::new(), "L", "H".to_string());
        for i in 0..40 {
            let item = Item::new(i.to_string(), Goto::Nothing, "");
            listing.add(item, vec![span(TEXT, format!("row{i}."))]);
        }
        let drawing = listing.draw(40, 20, 33);
        let text: Vec<String> = drawing.lines.iter().map(|l| paint(l, false)).collect();
        assert!(text.len() <= 20);
        assert!(text.iter().any(|line| line.contains("row33.")));
        let clicked = Click::Select("33".to_string());
        assert!(drawing.clicks.iter().any(|(_, click)| *click == clicked));
    }

    #[test]
    fn lists_keep_the_selection_visible() {
        assert_eq!(list_window(20, 5, 0), 0..5);
        assert_eq!(list_window(20, 5, 7), 3..8);
        assert_eq!(list_window(3, 5, 2), 0..3);
    }
}
