//! The full-screen task manager.
//!
//! Navigation works the same everywhere: Enter goes into what is selected,
//! Esc goes back the way you came, and the path bar shows both.

mod dialog;
mod explore;
mod graph;
mod input;
mod nav;
mod performance;
mod sampler;
pub mod terminal;
mod treemap;
mod web;

use std::collections::HashMap;
use std::io::{self, IsTerminal, Read, Write};
use std::ops::Range;
use std::time::{Duration, Instant};

use crate::actions::{self, Signal, Target};
use crate::canvas::Rect;
use crate::detail::{self, Subject};
use crate::display::{self, format_uptime, program_name};
use crate::process::{self, Process};
use crate::services;
use crate::sockets::Owner;
use crate::table::Tree;
use crate::ui::{self, span, Line};
use crate::{dashboard, Options, Sort};

use dialog::{Dialog, Outcome};
use explore::{Goto, Level};
use input::Key;
use nav::{Cursor, ListPage, Nav, Page, TABS, WEB};
use sampler::Sampler;
use treemap::Measure;

/// The refresh intervals in milliseconds that `+` and `-` step through.
const INTERVALS: [u64; 4] = [500, 1000, 2000, 5000];
/// The dashboard is hidden if the list would get fewer rows than this.
const MIN_LIST_ROWS: usize = 5;
/// Time between pictures when something moves.
const FRAME: Duration = Duration::from_millis(200);
/// The web moves faster than the rest.
const WEB_FRAME: Duration = Duration::from_millis(80);
/// How long a message stays in the bottom line.
const MESSAGE_TIME: Duration = Duration::from_secs(4);
/// The tab bar and the path bar.
const HEADER_ROWS: usize = 2;

/// What a click on a part of the screen does.
#[derive(Debug, Clone, PartialEq)]
enum Action {
    Tab(usize),
    /// Back to the page at this depth of the path.
    Back(usize),
    Select(u32),
    Focus(u32),
    Tile(String),
    Explore(explore::Click),
    SortBy(Sort),
    /// Act like this key was pressed.
    Press(Key),
}

/// Which rows of a list of `total` are visible in `space` lines. Scrolls just
/// far enough to show the row `selected`, and keeps the last page full.
fn window(total: usize, space: usize, selected: usize, scroll: &mut usize) -> Range<usize> {
    if selected < *scroll {
        *scroll = selected;
    } else if selected >= *scroll + space {
        *scroll = (selected + 1).saturating_sub(space);
    }
    *scroll = (*scroll).min(total.saturating_sub(space));
    *scroll..(*scroll + space).min(total)
}

/// Keeps the processes matching the search. In a tree their parents stay too,
/// so that the branches still make sense.
fn filter(processes: &mut Vec<Process>, users: &HashMap<u32, String>, query: &str, tree: bool) {
    if query.is_empty() {
        return;
    }
    let query = query.to_lowercase();
    let parents: HashMap<u32, u32> = processes.iter().map(|p| (p.pid, p.ppid)).collect();
    let mut keep: Vec<u32> = processes
        .iter()
        .filter(|p| {
            p.command.to_lowercase().contains(&query)
                || p.pid.to_string() == query
                || users
                    .get(&p.uid)
                    .is_some_and(|u| u.to_lowercase().contains(&query))
        })
        .map(|p| p.pid)
        .collect();
    if tree {
        let mut i = 0;
        while i < keep.len() {
            if let Some(&parent) = parents.get(&keep[i]) {
                if parents.contains_key(&parent) && !keep.contains(&parent) {
                    keep.push(parent);
                }
            }
            i += 1;
        }
    }
    processes.retain(|p| keep.contains(&p.pid));
}

/// The characters of a line from column `from` up to `to`, keeping the styles.
fn slice(line: &Line, from: usize, to: usize) -> Line {
    let mut at = 0;
    let mut part = Line::new();
    for (style, text) in line {
        let length = text.chars().count();
        let skip = from.saturating_sub(at);
        let take = to.saturating_sub(at).min(length).saturating_sub(skip);
        if take > 0 {
            part.push(span(
                style,
                text.chars().skip(skip).take(take).collect::<String>(),
            ));
        }
        at += length;
    }
    part
}

/// Draws `top` over `base`, starting at column `x`.
fn overlay(base: &Line, top: &Line, x: usize, columns: usize) -> Line {
    let base = ui::fit(base, columns);
    let mut line = slice(&base, 0, x);
    line.extend(top.iter().cloned());
    line.extend(slice(&base, x + ui::width(top), columns));
    line
}

struct Screen {
    lines: Vec<Line>,
    /// Later entries are on top of earlier ones.
    clicks: Vec<(Rect, Action)>,
}

/// Everything that stays the same whichever page is shown.
struct App {
    options: Options,
    users: HashMap<u32, String>,
    /// neops and the processes it runs inside of.
    ancestors: Vec<u32>,
    sampler: Sampler,
    nav: Nav,
    dialog: Option<Dialog>,
    message: Option<(String, &'static str, Instant)>,
    paused: bool,
    interval: usize,
    /// Set after an action, to show its effect soon.
    refresh_at: Option<Instant>,
    /// Whether the search text is being typed.
    searching: bool,
    measure: Measure,
    started: Instant,

    // What was last drawn, which key presses refer to.
    listed: Vec<u32>,
    page_rows: usize,
    programs: Vec<treemap::Item>,
    tiles: Vec<(usize, Rect)>,
    items: Vec<explore::Item>,

    /// Running only while its tab is shown.
    web: Option<web::Web>,
}

impl App {
    fn new(options: Options, sampler: Sampler) -> Self {
        let parents: HashMap<u32, u32> =
            sampler.processes.iter().map(|p| (p.pid, p.ppid)).collect();
        let mut ancestors = vec![std::process::id()];
        while let Some(&parent) = ancestors.last().and_then(|pid| parents.get(pid)) {
            if parent == 0 || ancestors.contains(&parent) {
                break;
            }
            ancestors.push(parent);
        }
        App {
            options,
            users: process::user_names(),
            ancestors,
            sampler,
            nav: Nav::default(),
            dialog: None,
            message: None,
            paused: false,
            interval: 1,
            refresh_at: None,
            searching: false,
            measure: Measure::Memory,
            started: Instant::now(),
            listed: Vec::new(),
            page_rows: 1,
            programs: Vec::new(),
            tiles: Vec::new(),
            items: Vec::new(),
            web: None,
        }
    }

    fn find(&self, pid: u32) -> Option<&Process> {
        self.sampler.processes.iter().find(|p| p.pid == pid)
    }

    fn name_of(&self, pid: u32) -> String {
        self.find(pid).map_or(format!("PID {pid}"), |p| {
            format!("{} {pid}", ui::narrow(&program_name(&p.command)))
        })
    }

    fn say(&mut self, style: &'static str, text: String) {
        self.message = Some((text, style, Instant::now()));
    }

    /// The time between pictures, if the shown page moves.
    fn frame_time(&self) -> Option<Duration> {
        match self.nav.page() {
            Page::System(frame) if frame.level == Level::Overview => Some(FRAME),
            Page::Web => Some(WEB_FRAME),
            _ => None,
        }
    }

    // Where we are and where we can go.

    /// The name of a page in the path. `before` is the page it was reached from.
    fn label(&self, page: &Page, before: Option<&Page>) -> String {
        // Do not repeat the name of a process whose details we came from.
        let came_from = |pid: u32| matches!(before, Some(Page::List(l)) if l.detail && l.cursor.pid == Some(pid));
        match page {
            Page::List(list) => match list.cursor.pid.filter(|_| list.detail) {
                Some(pid) => self.name_of(pid),
                None if list.search.is_empty() => TABS[0].to_string(),
                None => format!("{} “{}”", TABS[0], list.search),
            },
            Page::Graph { focus, .. } => match focus.filter(|_| before.is_some()) {
                Some(pid) if came_from(pid) => "its family".to_string(),
                Some(pid) => format!("family of {}", self.name_of(pid)),
                None => TABS[1].to_string(),
            },
            Page::Map { .. } => TABS[2].to_string(),
            Page::Performance => TABS[3].to_string(),
            Page::Web => TABS[WEB].to_string(),
            Page::System(frame) => match &frame.level {
                Level::Overview => TABS[4].to_string(),
                Level::Memory => "Memory".to_string(),
                Level::Program(name) => ui::narrow(name),
                Level::Space(pid) if came_from(*pid) => "its memory".to_string(),
                Level::Space(pid) => format!("memory of {}", self.name_of(*pid)),
                Level::Network => "Network".to_string(),
                Level::Sockets(Owner::Process(pid)) if came_from(*pid) => {
                    "its connections".to_string()
                }
                Level::Sockets(owner) => self.sockets_of(*owner),
                Level::Files => "Files".to_string(),
                Level::Mount(path) => ui::narrow(path),
                Level::OpenFiles(pid, _) => format!("files of {}", self.name_of(*pid)),
                Level::Services => "Services".to_string(),
                Level::Service(path) => ui::narrow(&services::name(path)),
            },
        }
    }

    /// What Enter would open.
    fn ahead(&self) -> Option<String> {
        match self.nav.page() {
            Page::List(list) if list.detail => list
                .cursor
                .pid
                .filter(|&pid| self.find(pid).is_some())
                .map(|pid| format!("memory of {}", self.name_of(pid))),
            Page::List(list) => self
                .listed
                .get(list.cursor.row)
                .map(|&pid| format!("details of {}", self.name_of(pid))),
            Page::Graph { focus, .. } => {
                focus.map(|pid| format!("details of {}", self.name_of(pid)))
            }
            Page::Map { tile } => tile
                .as_ref()
                .filter(|name| *name != treemap::OTHERS)
                .map(|name| format!("processes of {}", ui::narrow(name))),
            Page::Performance => None,
            Page::Web => {
                let name = self.web.as_ref()?.program()?;
                Some(format!("processes of {}", ui::narrow(name)))
            }
            Page::System(frame) => match &frame.selected(&self.items)?.goto {
                Goto::Level(Level::Overview) | Goto::Nothing => None,
                Goto::Level(Level::Memory) => Some("where the RAM goes".to_string()),
                Goto::Level(Level::Program(name)) => {
                    Some(format!("processes of {}", ui::narrow(name)))
                }
                Goto::Level(Level::Space(pid)) => Some(format!("memory of {}", self.name_of(*pid))),
                Goto::Level(Level::Network) => Some("who uses the network".to_string()),
                Goto::Level(Level::Sockets(owner)) => Some(self.sockets_of(*owner)),
                Goto::Level(Level::Files) => Some("the filesystems".to_string()),
                Goto::Level(Level::Mount(path)) => Some(format!("who uses {}", ui::narrow(path))),
                Goto::Level(Level::OpenFiles(pid, _)) => {
                    Some(format!("files of {}", self.name_of(*pid)))
                }
                Goto::Level(Level::Services) => Some("services and applications".to_string()),
                Goto::Level(Level::Service(path)) => Some(format!(
                    "processes of {}",
                    ui::narrow(&services::name(path))
                )),
                Goto::Performance => Some("performance charts".to_string()),
                Goto::Details(pid) => Some(format!("details of {}", self.name_of(*pid))),
            },
        }
    }

    fn sockets_of(&self, owner: Owner) -> String {
        match owner {
            Owner::Process(pid) => format!("connections of {}", self.name_of(pid)),
            Owner::User(uid) => match self.users.get(&uid) {
                Some(user) => format!("sockets of {user}"),
                None => format!("sockets of user {uid}"),
            },
            Owner::Nobody => "closing connections".to_string(),
        }
    }

    /// The details of a process, as a page to go to.
    fn details_of(&mut self, pid: u32) -> Page {
        // It may run on another terminal.
        self.options.select.all = true;
        Page::List(ListPage {
            cursor: Cursor::on(pid),
            detail: true,
            ..ListPage::default()
        })
    }

    fn space_of(pid: u32) -> Page {
        Page::System(explore::Frame::new(Level::Space(pid)))
    }

    /// Goes into what is selected.
    fn enter(&mut self) {
        let next = match self.nav.page().clone() {
            Page::List(list) if list.detail => list
                .cursor
                .pid
                .filter(|&pid| self.find(pid).is_some())
                .map(Self::space_of),
            Page::List(mut list) => self.listed.get(list.cursor.row).map(|&pid| {
                list.cursor.pid = Some(pid);
                // Coming back will find the same line selected.
                *self.nav.page_mut() = Page::List(list.clone());
                list.detail = true;
                Page::List(list)
            }),
            Page::Graph { focus, .. } => focus.map(|pid| self.details_of(pid)),
            Page::Map { tile } => tile
                .filter(|name| name != treemap::OTHERS)
                .map(|name| Page::System(explore::Frame::new(Level::Program(name)))),
            Page::Performance => None,
            Page::Web => self.web.as_ref().and_then(|web| web.program()).map(|name| {
                let level = Level::Program(name.to_string());
                Page::System(explore::Frame::new(level))
            }),
            Page::System(frame) => {
                match frame.selected(&self.items).map(|item| item.goto.clone()) {
                    Some(Goto::Level(level)) => Some(Page::System(explore::Frame::new(level))),
                    Some(Goto::Performance) => Some(Page::Performance),
                    Some(Goto::Details(pid)) => Some(self.details_of(pid)),
                    Some(Goto::Nothing) | None => None,
                }
            }
        };
        if let Some(page) = next {
            self.nav.push(page);
            // What was drawn belongs to the page we left.
            self.items.clear();
        }
    }

    /// Undoes the last step: a search, an explanation or a page.
    fn back(&mut self) {
        match self.nav.page_mut() {
            Page::List(list) if !list.detail && !list.search.is_empty() => {
                list.search.clear();
                list.cursor = Cursor::default();
            }
            Page::System(frame) if frame.explain => frame.explain = false,
            Page::Web if self.web.as_ref().is_some_and(|w| w.selected.is_some()) => {
                if let Some(web) = &mut self.web {
                    web.selected = None;
                }
            }
            _ => {
                self.nav.back();
                self.items.clear();
            }
        }
    }

    fn can_go_back(&self) -> bool {
        self.nav.trail().len() > 1
            || matches!(self.nav.page(), Page::List(l) if !l.search.is_empty())
    }

    // Drawing.

    fn draw(&mut self, columns: usize, rows: usize) -> Screen {
        let body_rows = rows.saturating_sub(HEADER_ROWS + 1);
        let mut body = match self.nav.page().clone() {
            Page::List(list) => self.draw_list(list, columns, body_rows),
            Page::Graph { focus, parent } => self.draw_graph(focus, parent, columns, body_rows),
            Page::Map { tile } => self.draw_map(tile, columns, body_rows),
            Page::Performance => Screen {
                lines: performance::render(
                    &self.sampler.snapshot,
                    &self.sampler.series,
                    columns,
                    body_rows,
                ),
                clicks: Vec::new(),
            },
            Page::System(frame) => self.draw_system(frame, columns, body_rows),
            Page::Web => self.draw_web(columns, body_rows),
        };
        // Its threads are stopped when another tab is chosen.
        if self.nav.tab() != WEB {
            self.web = None;
        }
        body.lines.resize(body_rows, Line::new());

        // The path names what is selected, so it is drawn after the page.
        let (tabs, mut clicks) = self.tab_bar(columns);
        let (path, path_clicks) = self.path_bar(columns);
        clicks.extend(path_clicks);
        clicks.extend(body.clicks.into_iter().map(|(mut area, action)| {
            area.y += HEADER_ROWS;
            (area, action)
        }));
        let mut lines = vec![tabs, path];
        lines.append(&mut body.lines);
        lines.push(self.bottom_bar(columns));

        if let Some(dialog) = &self.dialog {
            let drawing = dialog.render(columns);
            let width = drawing.lines.first().map_or(0, |l| ui::width(l));
            let x = columns.saturating_sub(width) / 2;
            let y = rows.saturating_sub(drawing.lines.len()) / 2;
            for (i, top) in drawing.lines.iter().enumerate() {
                if let Some(line) = lines.get_mut(y + i) {
                    *line = overlay(line, top, x, columns);
                }
            }
            // Nothing behind a dialog can be clicked.
            clicks = drawing
                .buttons
                .into_iter()
                .map(|(mut area, key)| {
                    area.x += x;
                    area.y += y;
                    (area, Action::Press(key))
                })
                .collect();
        }
        lines.truncate(rows);
        Screen { lines, clicks }
    }

    fn tab_bar(&self, columns: usize) -> (Line, Vec<(Rect, Action)>) {
        let mut line = vec![span(ui::TITLE, " ◆ neops  ")];
        let mut clicks = Vec::new();
        for (tab, name) in TABS.iter().enumerate() {
            let active = tab == self.nav.tab();
            // A tab that was left somewhere below its top says so.
            let deeper = if self.nav.is_deep(tab) { "›" } else { "" };
            // The brackets show the active tab without color.
            let text = if active {
                format!("[{} {name}{deeper}]", tab + 1)
            } else {
                format!(" {} {name}{deeper} ", tab + 1)
            };
            let area = Rect {
                x: ui::width(&line),
                y: 0,
                w: text.chars().count(),
                h: 1,
            };
            clicks.push((area, Action::Tab(tab)));
            let style = if active {
                "1;38;5;255;48;5;24"
            } else {
                ui::MUTED
            };
            line.push(span(style, text));
        }
        let snapshot = &self.sampler.snapshot;
        let host = format!(
            "{}  up {} ",
            ui::narrow(&snapshot.hostname),
            format_uptime(snapshot.uptime_seconds)
        );
        let used = ui::width(&line) + host.chars().count();
        if used < columns {
            line.push(span(ui::TEXT, " ".repeat(columns - used)));
            line.push(span(ui::MUTED, host));
        }
        (ui::fit(&line, columns), clicks)
    }

    /// The way here on the left, the way on to the right.
    fn path_bar(&self, columns: usize) -> (Line, Vec<(Rect, Action)>) {
        let trail = self.nav.trail();
        let names: Vec<String> = trail
            .iter()
            .enumerate()
            .map(|(i, page)| self.label(page, i.checked_sub(1).map(|b| &trail[b])))
            .collect();
        let hint = match self.ahead() {
            Some(place) => format!("⏎ {place} "),
            None if matches!(self.nav.page(), Page::System(f) if matches!(f.level, Level::Space(_))) => {
                "deepest level ".to_string()
            }
            None => String::new(),
        };

        // Steps in the middle make way if the path gets too long.
        let room = columns.saturating_sub(hint.chars().count() + 9);
        let mut hidden = 0;
        let length = |hidden: usize| {
            let kept: usize = names
                .iter()
                .enumerate()
                .filter(|(i, _)| *i == 0 || *i > hidden)
                .map(|(_, name)| name.chars().count() + 3)
                .sum();
            kept + if hidden > 0 { 4 } else { 0 }
        };
        while hidden + 2 < names.len() && length(hidden) > room {
            hidden += 1;
        }

        let mut clicks = Vec::new();
        let mut line = if self.can_go_back() {
            let area = Rect {
                x: 1,
                y: 1,
                w: 7,
                h: 1,
            };
            clicks.push((area, Action::Press(Key::Escape)));
            vec![
                span(ui::TEXT, " "),
                span("1;38;5;255;48;5;238", " ‹ esc "),
                span(ui::TEXT, " "),
            ]
        } else {
            vec![span(ui::TEXT, " ")]
        };
        for (depth, name) in names.iter().enumerate() {
            if depth > 0 && depth <= hidden {
                if depth == 1 {
                    line.push(span(ui::FAINT, " › …"));
                }
                continue;
            }
            if depth > 0 {
                line.push(span(ui::FAINT, " › "));
            }
            let area = Rect {
                x: ui::width(&line),
                y: 1,
                w: name.chars().count(),
                h: 1,
            };
            clicks.push((area, Action::Back(depth)));
            let here = depth + 1 == names.len();
            line.push(span(if here { ui::TITLE } else { ui::MUTED }, name.clone()));
        }

        let used = ui::width(&line);
        let space = columns.saturating_sub(used + 2);
        let hint = ui::truncate(&hint, space);
        let gap = columns.saturating_sub(used + hint.chars().count());
        line.push(span(ui::TEXT, " ".repeat(gap)));
        if !hint.is_empty() {
            let area = Rect {
                x: used + gap,
                y: 1,
                w: hint.chars().count(),
                h: 1,
            };
            if hint.starts_with('⏎') {
                clicks.push((area, Action::Press(Key::Enter)));
            }
            line.push(span(ui::CYAN, hint));
        }
        (ui::fit(&line, columns), clicks)
    }

    fn bottom_bar(&self, columns: usize) -> Line {
        let mut line = vec![if self.paused {
            span("1;38;5;16;48;5;221", " PAUSED ")
        } else {
            span("1;38;5;16;48;5;114", " LIVE ")
        }];
        if self.searching {
            let text = match self.nav.page() {
                Page::List(list) => list.search.as_str(),
                _ => "",
            };
            line.push(span(ui::TITLE, "  search: "));
            line.push(span(ui::BOLD, format!("{text}█")));
            line.push(span(ui::MUTED, "   enter keep   esc clear"));
            return ui::fit(&line, columns);
        }
        match &self.message {
            Some((text, style, since)) if since.elapsed() < MESSAGE_TIME => {
                line.push(span(style, format!("  {text}")));
            }
            _ => {
                let keys: &[(&str, &str)] = match self.nav.page() {
                    Page::List(list) if list.detail => &[
                        ("↑↓", "other process"),
                        ("g", "family"),
                        ("k", "end"),
                        ("n", "priority"),
                        ("s", "signal"),
                    ],
                    Page::List(_) => &[
                        ("↑↓", "select"),
                        ("/", "search"),
                        ("k", "end"),
                        ("g", "family"),
                        ("v", "memory"),
                        ("t", "tree"),
                        ("c m p", "sort"),
                    ],
                    Page::Graph { .. } => &[
                        ("←→", "parent, child"),
                        ("↑↓", "sibling"),
                        ("k", "end"),
                        ("v", "memory"),
                    ],
                    Page::Map { .. } => &[("←↑↓→", "select"), ("m", "memory"), ("c", "cpu")],
                    Page::Performance => &[("+ -", "speed")],
                    Page::Web => &[
                        ("←↑↓→", "select"),
                        ("+ -", "zoom"),
                        ("⇧←↑↓→", "pan"),
                        ("0", "fit"),
                        ("o", "center"),
                        ("p u", "pin"),
                        ("space", "freeze"),
                        ("f w c i l", "layers"),
                    ],
                    Page::System(frame) if frame.level == Level::Overview => {
                        &[("←↑↓→", "select"), ("e", "explain")]
                    }
                    // Some lines stand for a process, which can be acted on.
                    Page::System(frame) if frame.selected_pid(&self.items).is_some() => &[
                        ("↑↓", "select"),
                        ("k", "end"),
                        ("g", "family"),
                        ("v", "memory"),
                        ("e", "explain"),
                    ],
                    Page::System(_) => &[("↑↓", "select"), ("e", "explain")],
                };
                for (key, action) in [("?", "help"), ("q", "quit")].iter().chain(keys) {
                    line.push(span(ui::TEXT, " "));
                    line.push(span("1;38;5;255;48;5;238", format!(" {key} ")));
                    line.push(span(ui::MUTED, format!(" {action}")));
                }
            }
        }
        ui::fit(&line, columns)
    }

    fn draw_list(&mut self, mut list: ListPage, columns: usize, rows: usize) -> Screen {
        let all = &self.sampler.processes;
        let mut processes = all.clone();
        self.options.select.apply(&mut processes);
        let tree = self.options.tree != Tree::None;
        filter(&mut processes, &self.users, &list.search, tree);
        crate::sort(&mut processes, self.options.sorting());
        let view = display::list(&processes, &self.users, tree, Some(columns));
        let selected = list.cursor.locate(&view.pids);
        // The footer takes one line besides the head of the list.
        let fixed = view.head.len() + 1;

        // The detail panel takes the place of the dashboard.
        let subject = list
            .cursor
            .pid
            .filter(|_| list.detail)
            .and_then(|pid| self.find(pid));
        let mut lines = match subject {
            Some(p) => {
                let subject = Subject {
                    process: p,
                    details: process::read_details(p.pid),
                    user: self
                        .users
                        .get(&p.uid)
                        .cloned()
                        .unwrap_or_else(|| p.uid.to_string()),
                    samples: self.sampler.history.of(p),
                };
                let full = detail::render(&subject, all, columns, false);
                if full.len() + fixed + MIN_LIST_ROWS <= rows {
                    full
                } else {
                    detail::render(&subject, all, columns, true)
                }
            }
            None if list.detail => ui::panel(
                "Details",
                &[vec![span(ui::WARN, "This process has exited.")]],
                columns,
            ),
            None if self.options.compact => Vec::new(),
            None => {
                let cpu: Vec<f64> = self.sampler.series.cpu.iter().copied().collect();
                let mut dashboard = dashboard::render(&self.sampler.snapshot, &cpu, all, columns);
                // The tab bar already has the title line.
                if !dashboard.is_empty() {
                    dashboard.remove(0);
                }
                if dashboard.len() + fixed + MIN_LIST_ROWS <= rows {
                    dashboard
                } else {
                    Vec::new()
                }
            }
        };

        let space = rows.saturating_sub(lines.len() + fixed);
        let visible = window(view.body.len(), space, selected, &mut list.scroll);
        let range = format!(
            "rows {}-{} of {}",
            (visible.start + 1).min(view.body.len()),
            visible.end,
            view.body.len()
        );

        let mut clicks = Vec::new();
        // In a very short terminal the panel gets the whole screen.
        if space > 0 || !list.detail {
            let top = lines.len();
            // Clicking a column title sorts by that column.
            if let Some(header) = view.head.last() {
                let text = ui::paint(header, false);
                for (title, sort) in [
                    ("PID", Sort::Pid),
                    ("CPU %", Sort::Cpu),
                    ("MEMORY", Sort::Memory),
                ] {
                    if let Some(at) = text.find(title) {
                        let area = Rect {
                            x: text[..at].chars().count(),
                            y: top + view.head.len() - 1,
                            w: title.len(),
                            h: 1,
                        };
                        clicks.push((area, Action::SortBy(sort)));
                    }
                }
            }
            lines.extend(view.head);
            for row in visible {
                let area = Rect {
                    x: 0,
                    y: lines.len(),
                    w: columns,
                    h: 1,
                };
                clicks.push((area, Action::Select(view.pids[row])));
                lines.push(if row == selected {
                    display::highlight(&view.body[row])
                } else {
                    view.body[row].clone()
                });
            }
            lines.push(display::footer(&processes, Some(range), view.width));
        }
        self.page_rows = space.max(1);
        self.listed = view.pids;
        *self.nav.page_mut() = Page::List(list);
        Screen { lines, clicks }
    }

    fn draw_graph(
        &mut self,
        focus: Option<u32>,
        parent: Option<u32>,
        columns: usize,
        rows: usize,
    ) -> Screen {
        // Go to the parent if the focused process has exited.
        let alive = |pid: Option<u32>| pid.filter(|&pid| self.find(pid).is_some());
        let focus = alive(focus)
            .or_else(|| alive(parent))
            .or_else(|| self.sampler.processes.iter().map(|p| p.pid).min())
            .unwrap_or(1);
        *self.nav.page_mut() = Page::Graph {
            focus: Some(focus),
            parent: self.find(focus).map(|p| p.ppid),
        };

        let drawing = graph::render(
            &self.sampler.processes,
            focus,
            &self.sampler.history,
            columns,
            rows,
        );
        let clicks = drawing
            .boxes
            .into_iter()
            .map(|(area, pid)| (area, Action::Focus(pid)))
            .collect();
        Screen {
            lines: drawing.lines,
            clicks,
        }
    }

    fn draw_map(&mut self, tile: Option<String>, columns: usize, rows: usize) -> Screen {
        // The selection stays with its program while sizes change.
        self.programs = treemap::programs(&self.sampler.processes, self.measure);
        let mut selected = tile
            .and_then(|name| self.programs.iter().position(|i| i.name == name))
            .unwrap_or(0);
        let mut drawing = treemap::render(&self.programs, selected, self.measure, columns, rows);
        if !drawing.tiles.iter().any(|(i, _)| *i == selected) {
            // Its tile became too small to show.
            selected = 0;
            drawing = treemap::render(&self.programs, selected, self.measure, columns, rows);
        }
        *self.nav.page_mut() = Page::Map {
            tile: self.programs.get(selected).map(|i| i.name.clone()),
        };
        let clicks = drawing
            .tiles
            .iter()
            .map(|&(i, area)| (area, Action::Tile(self.programs[i].name.clone())))
            .collect();
        self.tiles = drawing.tiles;
        Screen {
            lines: drawing.lines,
            clicks,
        }
    }

    fn draw_system(&mut self, mut frame: explore::Frame, columns: usize, rows: usize) -> Screen {
        let sampler = &self.sampler;
        let (drawing, items) = frame.render(explore::Context {
            processes: &sampler.processes,
            users: &self.users,
            history: &sampler.history,
            snapshot: &sampler.snapshot,
            series: &sampler.series,
            physical: sampler.physical,
            mounts: &sampler.mounts,
            connections: sampler.connections,
            faults: &sampler.faults,
            columns,
            rows,
            tick: (self.started.elapsed().as_millis() / FRAME.as_millis()) as usize,
        });
        self.items = items;
        *self.nav.page_mut() = Page::System(frame);
        Screen {
            lines: drawing.lines,
            clicks: drawing
                .clicks
                .into_iter()
                .map(|(area, click)| (area, Action::Explore(click)))
                .collect(),
        }
    }

    fn draw_web(&mut self, columns: usize, rows: usize) -> Screen {
        let web = self.web.get_or_insert_with(web::Web::new);
        let (lines, clicks) = web.render(columns, rows, self.paused);
        Screen {
            lines,
            clicks: clicks
                .into_iter()
                .map(|(area, key)| (area, Action::Press(Key::Char(key))))
                .collect(),
        }
    }

    // Input.

    /// The process that actions apply to.
    fn target(&mut self) -> Option<Target> {
        let pid = match self.nav.page().clone() {
            // With the panel open, act on the process it shows. Otherwise on
            // the highlighted line, and keep the selection on it.
            Page::List(mut list) => {
                let shown = list
                    .cursor
                    .pid
                    .filter(|&pid| list.detail && self.find(pid).is_some());
                if shown.is_none() {
                    list.cursor.move_to(list.cursor.row, &self.listed);
                }
                let pid = list.cursor.pid;
                *self.nav.page_mut() = Page::List(list);
                pid
            }
            Page::Graph { focus, .. } => focus,
            Page::System(frame) => frame.selected_pid(&self.items),
            // Only if the program is a single process is it clear which is meant.
            Page::Web => {
                let name = self.web.as_ref().and_then(|w| w.program())?;
                let mut members = self
                    .sampler
                    .processes
                    .iter()
                    .filter(|p| program_name(&p.command) == name);
                members
                    .next()
                    .map(|p| p.pid)
                    .filter(|_| members.next().is_none())
            }
            Page::Map { .. } | Page::Performance => None,
        }?;
        self.find(pid).map(|p| Target {
            pid,
            start_time: p.start_time,
            name: program_name(&p.command),
        })
    }

    fn warning(&self, pid: u32) -> Option<&'static str> {
        if pid == 1 {
            Some("This is the first process; the system depends on it.")
        } else if self.ancestors.contains(&pid) {
            Some("neops runs inside this process and may close with it.")
        } else {
            None
        }
    }

    fn open_signal(&mut self, signal: Option<Signal>) {
        let Some(target) = self.target() else {
            return;
        };
        let warning = self.warning(target.pid);
        self.dialog = Some(match signal {
            Some(signal) => Dialog::Confirm {
                target,
                signal,
                warning,
            },
            None => Dialog::Signals {
                target,
                selected: 0,
                warning,
            },
        });
    }

    /// Returns `false` to quit.
    fn click(&mut self, action: Action) -> bool {
        match action {
            Action::Press(key) => return self.key(key),
            Action::Tab(tab) => self.switch(tab),
            Action::Back(depth) => {
                self.nav.back_to(depth);
                self.items.clear();
            }
            // A click selects; a click on the selection opens it.
            Action::Select(pid) => {
                if let Page::List(list) = self.nav.page_mut() {
                    if self.listed.get(list.cursor.row) == Some(&pid) {
                        self.enter();
                    } else {
                        list.cursor.pid = Some(pid);
                    }
                }
            }
            Action::Focus(pid) => {
                if let Page::Graph { focus, .. } = self.nav.page_mut() {
                    if *focus == Some(pid) {
                        self.enter();
                    } else {
                        *focus = Some(pid);
                    }
                }
            }
            Action::Tile(name) => {
                if let Page::Map { tile } = self.nav.page_mut() {
                    if tile.as_deref() == Some(&name) {
                        self.enter();
                    } else {
                        *tile = Some(name);
                    }
                }
            }
            Action::Explore(click) => {
                if let Page::System(frame) = self.nav.page_mut() {
                    if frame.click(&self.items, click) {
                        self.enter();
                    }
                }
            }
            Action::SortBy(sort) => self.options.sort = Some(sort),
        }
        true
    }

    fn switch(&mut self, tab: usize) {
        self.nav.switch(tab);
        self.items.clear();
    }

    /// The mouse on a part of the screen that is not a button.
    fn mouse(&mut self, event: Key) {
        if !matches!(self.nav.page(), Page::Web) {
            return;
        }
        let Some(web) = &mut self.web else {
            return;
        };
        let below = |row: usize| row.saturating_sub(HEADER_ROWS);
        match event {
            Key::Click { column, row } if row >= HEADER_ROWS => web.press(column, below(row)),
            Key::Drag { column, row } => web.drag(column, below(row)),
            Key::Pointer { column, row } => web.point(column, below(row)),
            // A second click on a node opens it.
            Key::Release { .. } if web.release() => self.enter(),
            _ => {}
        }
    }

    /// Handles a key press. Returns `false` to quit.
    fn key(&mut self, key: Key) -> bool {
        if key == Key::CtrlC {
            return false;
        }
        // Only the web follows the mouse while the button is held.
        if matches!(
            key,
            Key::Drag { .. } | Key::Release { .. } | Key::Pointer { .. }
        ) {
            if self.dialog.is_none() {
                self.mouse(key);
            }
            return true;
        }
        if let Some(dialog) = &mut self.dialog {
            match dialog.handle(key) {
                Outcome::Stay => {}
                Outcome::Close => self.dialog = None,
                Outcome::Send(target, signal) => {
                    self.dialog = None;
                    let what = format!("{} to {} ({})", signal.name(), target.name, target.pid);
                    match actions::send(&target, signal) {
                        Ok(()) => self.say(ui::GOOD, format!("sent {what}")),
                        Err(e) => self.say(ui::BAD, format!("could not send {what}: {e}")),
                    }
                    self.refresh_at = Some(Instant::now() + Duration::from_millis(300));
                }
                Outcome::Renice(target, nice) => {
                    self.dialog = None;
                    let what = format!("{} ({})", target.name, target.pid);
                    match actions::set_nice(&target, nice) {
                        Ok(()) => self.say(ui::GOOD, format!("{what} now has nice {nice}")),
                        Err(e) => self.say(ui::BAD, format!("could not change {what}: {e}")),
                    }
                    self.refresh_at = Some(Instant::now() + Duration::from_millis(300));
                }
            }
            return true;
        }
        if self.searching {
            self.search_key(key);
            return true;
        }

        // In the web these zoom instead of changing the speed.
        if matches!(self.nav.page(), Page::Web) && matches!(key, Key::Char('+' | '-')) {
            self.page_key(key);
            return true;
        }

        // Going back and going in work the same everywhere. The arrows left and
        // right do so too, except in pictures where they move around.
        let (list_like, sideways_free) = match self.nav.page() {
            Page::List(_) => (true, true),
            Page::System(frame) => {
                let below = frame.level != Level::Overview;
                (below, below)
            }
            Page::Performance => (false, true),
            Page::Graph { .. } | Page::Map { .. } | Page::Web => (false, false),
        };
        match key {
            Key::Escape | Key::Backspace => self.back(),
            Key::Left if sideways_free => self.back(),
            Key::Enter => self.enter(),
            Key::Right if list_like => self.enter(),
            Key::Char('q') => return false,
            Key::Char('?') => self.dialog = Some(Dialog::Help),
            Key::Char(digit @ '1'..='6') => self.switch(digit as usize - '1' as usize),
            Key::Tab => self.switch((self.nav.tab() + 1) % TABS.len()),
            Key::Char(' ') => self.paused = !self.paused,
            Key::Char('+') => self.interval = self.interval.saturating_sub(1),
            Key::Char('-') => self.interval = (self.interval + 1).min(INTERVALS.len() - 1),
            Key::Char('k') => self.open_signal(Some(Signal::Terminate)),
            Key::Char('K') => self.open_signal(Some(Signal::Kill)),
            Key::Char('s') => self.open_signal(None),
            Key::Char('z') => {
                let stopped = self
                    .target()
                    .and_then(|t| self.find(t.pid))
                    .is_some_and(|p| p.state == 'T');
                let signal = if stopped {
                    Signal::Continue
                } else {
                    Signal::Stop
                };
                self.open_signal(Some(signal));
            }
            Key::Char('g') if !matches!(self.nav.page(), Page::Graph { .. }) => {
                if let Some(target) = self.target() {
                    self.nav.push(Page::Graph {
                        focus: Some(target.pid),
                        parent: None,
                    });
                }
            }
            Key::Char('v') => {
                let there = matches!(self.nav.page(), Page::System(f) if matches!(f.level, Level::Space(_)));
                if let Some(target) = self.target().filter(|_| !there) {
                    self.nav.push(Self::space_of(target.pid));
                    self.items.clear();
                }
            }
            Key::Char('n') => {
                if let Some(target) = self.target() {
                    let nice = self.find(target.pid).map_or(0, |p| p.nice);
                    self.dialog = Some(Dialog::Priority { target, nice });
                }
            }
            key => self.page_key(key),
        }
        true
    }

    fn search_key(&mut self, key: Key) {
        let Page::List(list) = self.nav.page_mut() else {
            self.searching = false;
            return;
        };
        match key {
            Key::Char(c) => list.search.push(c),
            Key::Backspace => {
                list.search.pop();
            }
            Key::Enter => self.searching = false,
            Key::Escape => {
                list.search.clear();
                self.searching = false;
            }
            Key::Up => list
                .cursor
                .move_to(list.cursor.row.saturating_sub(1), &self.listed),
            Key::Down => list.cursor.move_to(list.cursor.row + 1, &self.listed),
            _ => {}
        }
        // Show the best matches from the top.
        if matches!(key, Key::Char(_) | Key::Backspace) {
            list.cursor = Cursor::default();
        }
    }

    /// Keys that only mean something on one kind of page.
    fn page_key(&mut self, key: Key) {
        match self.nav.page_mut() {
            Page::List(list) => {
                let row = list.cursor.row;
                let page = self.page_rows;
                let to = match key {
                    Key::Char('/') if !list.detail => {
                        self.searching = true;
                        None
                    }
                    Key::Char('c') => {
                        self.options.sort = Some(Sort::Cpu);
                        None
                    }
                    Key::Char('m') => {
                        self.options.sort = Some(Sort::Memory);
                        None
                    }
                    Key::Char('p') => {
                        self.options.sort = Some(Sort::Pid);
                        None
                    }
                    Key::Char('t') => {
                        self.options.tree = match self.options.tree {
                            Tree::None => Tree::Branches,
                            _ => Tree::None,
                        };
                        None
                    }
                    Key::Char('a') => {
                        self.options.select.all = !self.options.select.all;
                        None
                    }
                    Key::Char('d') => {
                        self.options.compact = !self.options.compact;
                        None
                    }
                    Key::Up => Some(row.saturating_sub(1)),
                    Key::Down => Some(row + 1),
                    Key::ScrollUp => Some(row.saturating_sub(3)),
                    Key::ScrollDown => Some(row + 3),
                    Key::PageUp => Some(row.saturating_sub(page)),
                    Key::PageDown => Some(row + page),
                    Key::End => Some(usize::MAX),
                    Key::Home => {
                        list.cursor = Cursor::default();
                        // With the panel open it must still name a process.
                        list.detail.then_some(0)
                    }
                    _ => None,
                };
                if let Some(row) = to {
                    list.cursor.move_to(row, &self.listed);
                }
            }
            Page::Graph { focus, .. } => {
                let step = match key {
                    Key::Left => graph::Step::Parent,
                    Key::Right => graph::Step::Child,
                    Key::Up | Key::ScrollUp => graph::Step::Previous,
                    Key::Down | Key::ScrollDown => graph::Step::Next,
                    _ => return,
                };
                if let Some(at) = *focus {
                    let next = graph::step(&self.sampler.processes, at, step);
                    *focus = next.or(*focus);
                }
            }
            Page::Map { tile } => {
                let direction = match key {
                    Key::Left => (-1.0, 0.0),
                    Key::Right => (1.0, 0.0),
                    Key::Up => (0.0, -1.0),
                    Key::Down => (0.0, 1.0),
                    Key::Char('m') => return self.measure = Measure::Memory,
                    Key::Char('c') => return self.measure = Measure::Cpu,
                    _ => return,
                };
                let at = self
                    .programs
                    .iter()
                    .position(|i| Some(&i.name) == tile.as_ref());
                let to = treemap::neighbour(&self.tiles, at.unwrap_or(0), direction);
                *tile = self.programs.get(to).map(|i| i.name.clone());
            }
            Page::System(frame) => frame.key(&self.items, key),
            Page::Performance => {}
            Page::Web => {
                if let Some(web) = &mut self.web {
                    web.key(key);
                }
            }
        }
    }
}

/// Tries the sources of the live web and prints what they see.
pub fn check_web() {
    web::check();
}

pub fn run(options: Options) -> io::Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("--live needs a terminal"));
    }
    let color = options.color && std::env::var_os("NO_COLOR").is_none();
    let mouse = !options.no_mouse;

    let sampler = Sampler::new()?;
    terminal::catch_quit_signals();
    let _terminal = terminal::Terminal::enter(mouse)?;
    let mut input = io::stdin().lock();
    // A short first interval so that the first screen appears quickly.
    std::thread::sleep(Duration::from_millis(300));
    let start_in_web = options.web;
    let mut app = App::new(options, sampler);
    if start_in_web {
        app.switch(WEB);
    }
    app.sampler.refresh()?;

    loop {
        let (columns, rows) = crate::terminal_size().unwrap_or((80, 24));
        let screen = app.draw(columns, rows);
        let mut text = String::from("\x1b[H");
        for (i, line) in screen.lines.iter().enumerate() {
            // No line break after the last line, or the screen would scroll.
            if i > 0 {
                text.push('\n');
            }
            text.push_str(&ui::paint(line, color));
            text.push_str("\x1b[K");
        }
        text.push_str("\x1b[J");
        let mut out = io::stdout().lock();
        out.write_all(text.as_bytes())?;
        out.flush()?;

        // Wait for input, the next refresh or a new window size.
        let drawn = Instant::now();
        // The web keeps drawing while paused, so that it can be explored.
        let frame = app
            .frame_time()
            .filter(|_| !app.paused || matches!(app.nav.page(), Page::Web));
        let keys = loop {
            if terminal::quit_requested() {
                return Ok(());
            }
            let mut bytes = [0; 8192];
            let left = frame.map(|frame| frame.saturating_sub(drawn.elapsed()));
            // Reading blocks for a tenth of a second, too long between frames.
            let read = match left {
                Some(left) if !terminal::wait_for_input(left) => 0,
                _ => input.read(&mut bytes)?,
            };
            if read > 0 {
                break input::parse(&bytes[..read]);
            }
            let mut interval = Duration::from_millis(INTERVALS[app.interval]);
            // The web reads for itself; the other views can wait meanwhile.
            if matches!(app.nav.page(), Page::Web) {
                interval = interval.max(Duration::from_secs(5));
            }
            let due = !app.paused && app.sampler.taken.elapsed() >= interval;
            if due || app.refresh_at.is_some_and(|at| Instant::now() >= at) {
                app.refresh_at = None;
                app.sampler.refresh()?;
                break Vec::new();
            }
            if frame.is_some_and(|frame| drawn.elapsed() >= frame) {
                break Vec::new();
            }
            if crate::terminal_size().is_some_and(|size| size != (columns, rows)) {
                break Vec::new();
            }
        };

        for key in keys {
            let go_on = match key {
                Key::Click { column, row } => {
                    let button = screen
                        .clicks
                        .iter()
                        .rev()
                        .find(|(area, _)| area.contains(column, row));
                    match button {
                        Some((_, action)) => app.click(action.clone()),
                        None => {
                            if app.dialog.is_none() {
                                app.mouse(key);
                            }
                            true
                        }
                    }
                }
                key => app.key(key),
            };
            if !go_on {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::process;

    #[test]
    fn scrolling_follows_the_selection() {
        let mut scroll = 0;
        assert_eq!(window(10, 4, 5, &mut scroll), 2..6);
        assert_eq!(window(10, 4, 3, &mut scroll), 2..6);
        assert_eq!(window(10, 4, 0, &mut scroll), 0..4);
        assert_eq!(window(2, 4, 1, &mut scroll), 0..2);
    }

    #[test]
    fn search_keeps_parents_in_a_tree() {
        let list = vec![process(1, 0), process(2, 1), process(3, 2), process(4, 1)];
        let pids = |tree| {
            let mut found = list.clone();
            filter(&mut found, &HashMap::new(), "P3 ", tree);
            found.iter().map(|p| p.pid).collect::<Vec<_>>()
        };
        assert_eq!(pids(false), [3]);
        assert_eq!(pids(true), [1, 2, 3]);
    }

    #[test]
    fn overlays_keep_the_width() {
        let base = vec![span(ui::TEXT, "abcdefghij")];
        let line = overlay(&base, &vec![span(ui::TEXT, "XY")], 3, 10);
        assert_eq!(ui::paint(&line, false), "abcXYfghij");
    }

    /// Presses keys as a user would and returns the path bar afterwards. Only
    /// navigation keys are used here, on the real processes of this machine.
    fn press(app: &mut App, keys: &[Key]) -> String {
        for &key in keys {
            assert!(app.key(key));
            app.draw(120, 36);
        }
        ui::paint(&app.draw(120, 36).lines[1], false)
    }

    fn app() -> App {
        let mut options = Options {
            live: true,
            no_mouse: true,
            color: false,
            port: 0,
            ..Options::default()
        };
        options.select.all = true;
        let mut app = App::new(options, Sampler::new().unwrap());
        app.draw(120, 36);
        app
    }

    #[test]
    fn digging_down_and_back_keeps_the_path() {
        let mut app = app();
        let top = press(&mut app, &[Key::Char('5')]);
        assert!(top.starts_with(" System "), "{top}");
        assert!(top.contains("⏎ where the RAM goes"), "{top}");

        let memory = press(&mut app, &[Key::Enter]);
        assert!(memory.contains("‹ esc  System › Memory "), "{memory}");
        let program = press(&mut app, &[Key::Right]);
        assert!(program.contains("System › Memory › "), "{program}");
        assert_eq!(app.nav.trail().len(), 3);

        assert!(press(&mut app, &[Key::Left]).contains("System › Memory "));
        assert!(press(&mut app, &[Key::Escape]).starts_with(" System "));
        // There is nothing above the top.
        assert!(press(&mut app, &[Key::Escape]).starts_with(" System "));
    }

    #[test]
    fn details_lead_to_memory_and_back() {
        let mut app = app();
        let details = press(&mut app, &[Key::Down, Key::Enter]);
        assert!(details.contains("Processes › "), "{details}");
        assert!(details.contains("⏎ memory of "), "{details}");
        let memory = press(&mut app, &[Key::Enter]);
        assert!(memory.contains("› its memory"), "{memory}");
        assert!(memory.contains("deepest level"), "{memory}");
        // Still in the first tab, although this is a page of the system map.
        assert_eq!(app.nav.tab(), 0);
        press(&mut app, &[Key::Escape, Key::Escape]);
        assert_eq!(app.nav.trail().len(), 1);
    }

    #[test]
    fn network_files_and_services_can_be_dug_into() {
        let mut app = app();
        // From the memory box two to the right is the network.
        let network = press(
            &mut app,
            &[Key::Char('5'), Key::Right, Key::Right, Key::Enter],
        );
        assert!(network.contains("System › Network "), "{network}");
        let files = press(&mut app, &[Key::Escape, Key::Left, Key::Enter]);
        assert!(files.contains("System › Files "), "{files}");
        assert!(files.contains("⏎ who uses /"), "{files}");
        let mount = press(&mut app, &[Key::Enter]);
        assert!(mount.contains("System › Files › /"), "{mount}");
        press(&mut app, &[Key::Escape, Key::Escape, Key::Up]);
        // The services are at the right end of the programs.
        let top = press(&mut app, &[Key::Right; 20]);
        assert!(top.contains("⏎ services and applications"), "{top}");
        let services = press(&mut app, &[Key::Enter]);
        assert!(services.contains("System › Services "), "{services}");
    }

    #[test]
    fn the_web_leads_into_a_program_and_back() {
        let mut app = app();
        press(&mut app, &[Key::Char('6')]);
        // The first readings arrive from another thread.
        std::thread::sleep(Duration::from_millis(1500));
        press(&mut app, &[]);
        let selected = press(&mut app, &[Key::Right]);
        assert!(selected.contains("⏎ processes of "), "{selected}");
        let inside = press(&mut app, &[Key::Enter]);
        assert!(inside.contains("‹ esc  Web › "), "{inside}");
        let back = press(&mut app, &[Key::Escape]);
        assert!(back.starts_with(" Web "), "{back}");
        // Another tab stops the watching.
        press(&mut app, &[Key::Char('1')]);
        assert!(app.web.is_none());
    }

    #[test]
    fn the_web_can_be_zoomed_and_rearranged() {
        let screen = |app: &mut App, keys: &[Key]| {
            press(app, keys);
            // The picture glides to where it was sent.
            std::thread::sleep(Duration::from_millis(150));
            let lines = app.draw(120, 36).lines;
            lines
                .iter()
                .map(|l| ui::paint(l, false) + "\n")
                .collect::<String>()
        };
        let title = |screen: &str| {
            let line = screen.lines().find(|l| l.starts_with("──")).unwrap();
            line.to_string()
        };
        let mut app = app();
        press(&mut app, &[Key::Char('6')]);
        std::thread::sleep(Duration::from_millis(1500));
        let whole = screen(&mut app, &[]);
        assert!(whole.contains("1.0× ") && !whole.contains('╭'), "{whole}");
        // Zoomed in, a small overview shows where one is.
        let zoomed = screen(&mut app, &[Key::Char('+'), Key::Char('+')]);
        assert!(zoomed.contains('╭'), "{zoomed}");
        let fitted = screen(&mut app, &[Key::Char('0')]);
        assert!(!fitted.contains('╭'), "{fitted}");

        let selected = screen(&mut app, &[Key::Right, Key::Char('p')]);
        assert!(title(&selected).contains("pinned"), "{selected}");
        let released = screen(&mut app, &[Key::Char('u')]);
        assert!(!title(&released).contains("pinned"), "{released}");

        // Dragging never opens anything.
        let depth = app.nav.trail().len();
        for event in [
            Key::Click { column: 2, row: 6 },
            Key::Drag { column: 30, row: 9 },
            Key::Release { column: 30, row: 9 },
        ] {
            app.mouse(event);
        }
        assert_eq!(app.nav.trail().len(), depth);
    }

    #[test]
    fn tabs_remember_their_place() {
        let mut app = app();
        press(&mut app, &[Key::Char('5'), Key::Enter]);
        let map = press(&mut app, &[Key::Char('3'), Key::Enter]);
        assert!(map.contains("Memory map › "), "{map}");
        assert!(press(&mut app, &[Key::Char('5')]).contains("System › Memory "));
        // The same number again goes to the top of the tab.
        assert!(press(&mut app, &[Key::Char('5')]).starts_with(" System "));
        assert!(press(&mut app, &[Key::Char('3')]).contains("Memory map › "));
    }

    #[test]
    fn the_path_fits_narrow_windows() {
        let mut app = app();
        press(
            &mut app,
            &[Key::Char('5'), Key::Enter, Key::Right, Key::Right],
        );
        for columns in [72, 80, 200] {
            let screen = app.draw(columns, 24);
            assert_eq!(ui::width(&screen.lines[1]), columns);
            assert_eq!(screen.lines.len(), 24);
        }
    }
}
