//! The full-screen task manager.

mod dialog;
mod explore;
mod graph;
mod input;
mod performance;
mod sampler;
mod terminal;
mod treemap;

use std::collections::HashMap;
use std::io::{self, IsTerminal, Read, Write};
use std::ops::Range;
use std::time::{Duration, Instant};

use crate::actions::{self, Signal, Target};
use crate::canvas::Rect;
use crate::detail::{self, Subject};
use crate::display::{self, format_uptime, program_name};
use crate::process::{self, Process};
use crate::ui::{self, span, Line};
use crate::{dashboard, Options, Sort};

use dialog::{Dialog, Outcome};
use input::Key;
use sampler::Sampler;
use treemap::Measure;

/// The refresh intervals in milliseconds that `+` and `-` step through.
const INTERVALS: [u64; 4] = [500, 1000, 2000, 5000];
/// The dashboard is hidden if the list would get fewer rows than this.
const MIN_LIST_ROWS: usize = 5;
/// Time between pictures when something moves.
const FRAME: Duration = Duration::from_millis(200);
/// How long a message stays in the bottom line.
const MESSAGE_TIME: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tab {
    Processes,
    Graph,
    Map,
    Performance,
    System,
}

const TABS: [(Tab, &str); 5] = [
    (Tab::Processes, "1 Processes"),
    (Tab::Graph, "2 Graph"),
    (Tab::Map, "3 Memory map"),
    (Tab::Performance, "4 Performance"),
    (Tab::System, "5 System"),
];

/// What a click on a part of the screen does.
#[derive(Debug, Clone, PartialEq)]
enum Action {
    Show(Tab),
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

/// The selected line of the list. It stays with a process while the list is
/// re-sorted; before the user moves it, it stays at the top.
#[derive(Default)]
struct Cursor {
    pid: Option<u32>,
    row: usize,
}

impl Cursor {
    /// Finds the line to select in a list showing `pids`.
    fn locate(&mut self, pids: &[u32]) -> usize {
        self.row = match self.pid {
            Some(pid) => pids
                .iter()
                .position(|&p| p == pid)
                // The process is gone, so stay where it was.
                .unwrap_or(self.row),
            None => 0,
        };
        self.row = self.row.min(pids.len().saturating_sub(1));
        self.row
    }

    fn move_to(&mut self, row: usize, pids: &[u32]) {
        self.row = row.min(pids.len().saturating_sub(1));
        self.pid = pids.get(self.row).copied();
    }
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

struct App {
    options: Options,
    users: HashMap<u32, String>,
    /// neops and the processes it runs inside of.
    ancestors: Vec<u32>,
    sampler: Sampler,
    tab: Tab,
    dialog: Option<Dialog>,
    message: Option<(String, &'static str, Instant)>,
    paused: bool,
    interval: usize,
    /// Set after an action, to show its effect soon.
    refresh_at: Option<Instant>,

    search: String,
    searching: bool,
    cursor: Cursor,
    scroll: usize,
    detail_open: bool,
    /// The processes in the list as last drawn.
    listed: Vec<u32>,
    page: usize,

    focus: Option<u32>,
    /// The parent of the focus, to go to if the focus exits.
    focus_parent: Option<u32>,

    measure: Measure,
    tile: usize,
    items: Vec<treemap::Item>,
    tiles: Vec<(usize, Rect)>,

    explorer: explore::Explorer,
    started: Instant,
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
            tab: Tab::Processes,
            dialog: None,
            message: None,
            paused: false,
            interval: 1,
            refresh_at: None,
            search: String::new(),
            searching: false,
            cursor: Cursor::default(),
            scroll: 0,
            detail_open: false,
            listed: Vec::new(),
            page: 1,
            focus: None,
            focus_parent: None,
            measure: Measure::Memory,
            tile: 0,
            items: Vec::new(),
            tiles: Vec::new(),
            explorer: explore::Explorer::default(),
            started: Instant::now(),
        }
    }

    fn find(&self, pid: u32) -> Option<&Process> {
        self.sampler.processes.iter().find(|p| p.pid == pid)
    }

    fn say(&mut self, style: &'static str, text: String) {
        self.message = Some((text, style, Instant::now()));
    }

    // Drawing.

    fn draw(&mut self, columns: usize, rows: usize) -> Screen {
        let body_rows = rows.saturating_sub(2);
        let mut body = match self.tab {
            Tab::Processes => self.draw_processes(columns, body_rows),
            Tab::Graph => self.draw_graph(columns, body_rows),
            Tab::Map => self.draw_map(columns, body_rows),
            Tab::System => self.draw_system(columns, body_rows),
            Tab::Performance => Screen {
                lines: performance::render(
                    &self.sampler.snapshot,
                    &self.sampler.series,
                    columns,
                    body_rows,
                ),
                clicks: Vec::new(),
            },
        };
        body.lines.resize(body_rows, Line::new());

        let (tabs, mut clicks) = self.tab_bar(columns);
        // The views are drawn below the tab bar.
        clicks.extend(body.clicks.into_iter().map(|(mut area, action)| {
            area.y += 1;
            (area, action)
        }));
        let mut lines = vec![tabs];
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
        for (tab, name) in TABS {
            let active = tab == self.tab;
            // The brackets show the active tab without color.
            let text = if active {
                format!("[{name}]")
            } else {
                format!(" {name} ")
            };
            let area = Rect {
                x: ui::width(&line),
                y: 0,
                w: text.chars().count(),
                h: 1,
            };
            clicks.push((area, Action::Show(tab)));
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

    fn bottom_bar(&self, columns: usize) -> Line {
        let mut line = vec![if self.paused {
            span("1;38;5;16;48;5;221", " PAUSED ")
        } else {
            span("1;38;5;16;48;5;114", " LIVE ")
        }];
        if self.searching {
            line.push(span(ui::TITLE, "  search: "));
            line.push(span(ui::BOLD, format!("{}█", self.search)));
            line.push(span(ui::MUTED, "   enter keep   esc clear"));
            return ui::fit(&line, columns);
        }
        match &self.message {
            Some((text, style, since)) if since.elapsed() < MESSAGE_TIME => {
                line.push(span(style, format!("  {text}")));
            }
            _ => {
                let keys: &[(&str, &str)] = match self.tab {
                    Tab::Processes => &[
                        ("?", "help"),
                        ("q", "quit"),
                        ("enter", "details"),
                        ("/", "search"),
                        ("k", "end"),
                        ("n", "priority"),
                        ("s", "signal"),
                        ("t", "tree"),
                        ("v", "memory"),
                        ("d", "diagrams"),
                    ],
                    Tab::Graph => &[
                        ("?", "help"),
                        ("q", "quit"),
                        ("enter", "details"),
                        ("k", "end"),
                        ("n", "priority"),
                        ("s", "signal"),
                        ("v", "memory"),
                    ],
                    Tab::Map => &[("?", "help"), ("q", "quit"), ("enter", "open")],
                    Tab::Performance => &[("?", "help"), ("q", "quit"), ("+ -", "speed")],
                    Tab::System => &[
                        ("?", "help"),
                        ("q", "quit"),
                        ("↑↓←→", "select"),
                        ("enter", "dig in"),
                        ("esc", "back"),
                        ("e", "explain"),
                    ],
                };
                for (key, action) in keys {
                    line.push(span(ui::TEXT, " "));
                    line.push(span("1;38;5;255;48;5;238", format!(" {key} ")));
                    line.push(span(ui::MUTED, format!(" {action}")));
                }
                let seconds = INTERVALS[self.interval] as f64 / 1000.0;
                line.push(span(ui::FAINT, format!("   every {seconds} s")));
            }
        }
        ui::fit(&line, columns)
    }

    fn draw_processes(&mut self, columns: usize, rows: usize) -> Screen {
        let all = &self.sampler.processes;
        let mut processes = all.clone();
        crate::select(&mut processes, self.options.all);
        filter(&mut processes, &self.users, &self.search, self.options.tree);
        crate::sort(&mut processes, self.options.sort());
        let view = display::list(&processes, &self.users, self.options.tree, Some(columns));
        let selected = self.cursor.locate(&view.pids);
        // The footer takes one line besides the head of the list.
        let fixed = view.head.len() + 1;

        // The detail panel takes the place of the dashboard.
        let subject = self
            .cursor
            .pid
            .filter(|_| self.detail_open)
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
            None if self.detail_open => ui::panel(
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
        let visible = window(view.body.len(), space, selected, &mut self.scroll);
        let mut range = format!(
            "rows {}-{} of {}",
            (visible.start + 1).min(view.body.len()),
            visible.end,
            view.body.len()
        );
        if !self.search.is_empty() {
            range = format!("search \"{}\" · {range}", self.search);
        }

        let mut clicks = Vec::new();
        // In a very short terminal the panel gets the whole screen.
        if space > 0 || !self.detail_open {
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
        self.page = space.max(1);
        self.listed = view.pids;
        Screen { lines, clicks }
    }

    fn draw_graph(&mut self, columns: usize, rows: usize) -> Screen {
        // Go to the parent if the focused process has exited.
        let alive = self.focus.filter(|&pid| self.find(pid).is_some());
        let focus = alive
            .or(self.focus_parent.filter(|&pid| self.find(pid).is_some()))
            .or_else(|| self.sampler.processes.iter().map(|p| p.pid).min())
            .unwrap_or(1);
        self.focus = Some(focus);
        self.focus_parent = self.find(focus).map(|p| p.ppid);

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

    fn draw_map(&mut self, columns: usize, rows: usize) -> Screen {
        // The selection stays with its program while sizes change.
        let selected = self.items.get(self.tile).map(|item| item.name.clone());
        self.items = treemap::programs(&self.sampler.processes, self.measure);
        self.tile = selected
            .and_then(|name| self.items.iter().position(|i| i.name == name))
            .unwrap_or(0);
        let drawing = treemap::render(&self.items, self.tile, self.measure, columns, rows);
        let clicks = drawing
            .tiles
            .iter()
            .map(|&(i, area)| (area, Action::Tile(self.items[i].name.clone())))
            .collect();
        self.tiles = drawing.tiles;
        if !self.tiles.iter().any(|(i, _)| *i == self.tile) {
            self.tile = 0;
        }
        Screen {
            lines: drawing.lines,
            clicks,
        }
    }

    fn draw_system(&mut self, columns: usize, rows: usize) -> Screen {
        let sampler = &self.sampler;
        let drawing = self.explorer.render(explore::Context {
            processes: &sampler.processes,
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
        Screen {
            lines: drawing.lines,
            clicks: drawing
                .clicks
                .into_iter()
                .map(|(area, click)| (area, Action::Explore(click)))
                .collect(),
        }
    }

    /// Leaves the system map for another view.
    fn leave_system(&mut self, goto: Option<explore::Goto>) {
        match goto {
            Some(explore::Goto::Performance) => self.tab = Tab::Performance,
            Some(explore::Goto::Details(pid)) => self.open_details(pid),
            _ => {}
        }
    }

    // Input.

    /// The process that actions apply to.
    fn target(&mut self) -> Option<Target> {
        let pid = match self.tab {
            Tab::Processes => {
                // With the panel open, act on the process it shows. Otherwise
                // on the highlighted line, and keep the selection on it.
                let shown = self
                    .cursor
                    .pid
                    .filter(|&pid| self.detail_open && self.find(pid).is_some());
                if shown.is_none() {
                    self.cursor.move_to(self.cursor.row, &self.listed);
                }
                self.cursor.pid
            }
            Tab::Graph => self.focus,
            Tab::System => self.explorer.selected_pid(),
            Tab::Map | Tab::Performance => None,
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

    /// Switches views, keeping the same process selected.
    fn show(&mut self, tab: Tab) {
        if tab == Tab::Graph && self.tab == Tab::Processes {
            self.focus = self.cursor.pid.or(self.focus);
        }
        self.tab = tab;
    }

    /// Selects a process in the list and opens its details.
    fn open_details(&mut self, pid: u32) {
        self.tab = Tab::Processes;
        self.options.all = true;
        self.search.clear();
        self.cursor.pid = Some(pid);
        self.detail_open = true;
    }

    /// Lists the processes of one program from the treemap.
    fn open_program(&mut self, name: &str) {
        if name == treemap::OTHERS {
            return;
        }
        self.tab = Tab::Processes;
        self.options.all = true;
        self.options.sort = Some(match self.measure {
            Measure::Memory => Sort::Memory,
            Measure::Cpu => Sort::Cpu,
        });
        self.search = name.to_string();
        self.cursor = Cursor::default();
        self.detail_open = false;
    }

    fn click(&mut self, action: Action) -> bool {
        match action {
            Action::Press(key) => return self.key(key),
            Action::Show(tab) => self.show(tab),
            // A second click on the selection opens it.
            Action::Select(pid) if self.cursor.pid == Some(pid) => {
                self.detail_open = !self.detail_open;
            }
            Action::Select(pid) => self.cursor.pid = Some(pid),
            Action::Focus(pid) if self.focus == Some(pid) => self.open_details(pid),
            Action::Focus(pid) => self.focus = Some(pid),
            Action::Tile(name) => match self.items.iter().position(|i| i.name == name) {
                Some(i) if i == self.tile => self.open_program(&name),
                Some(i) => self.tile = i,
                None => {}
            },
            Action::SortBy(sort) => self.options.sort = Some(sort),
            Action::Explore(click) => {
                let goto = self.explorer.click(click);
                self.leave_system(goto);
            }
        }
        true
    }

    fn move_by(&mut self, delta: isize) {
        let row = self.cursor.row.saturating_add_signed(delta);
        self.cursor.move_to(row, &self.listed);
    }

    /// Handles a key press. Returns `false` to quit.
    fn key(&mut self, key: Key) -> bool {
        if key == Key::CtrlC {
            return false;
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
            match key {
                Key::Char(c) => self.search.push(c),
                Key::Backspace => {
                    self.search.pop();
                }
                Key::Enter => self.searching = false,
                Key::Escape => {
                    self.search.clear();
                    self.searching = false;
                }
                Key::Up => self.move_by(-1),
                Key::Down => self.move_by(1),
                _ => {}
            }
            // Show the best matches from the top.
            if matches!(key, Key::Char(_) | Key::Backspace) {
                self.cursor = Cursor::default();
            }
            return true;
        }

        // Keys that work in every view.
        match key {
            Key::Char('q') => return false,
            Key::Char('?') => self.dialog = Some(Dialog::Help),
            Key::Char(digit @ '1'..='5') => self.show(TABS[digit as usize - '1' as usize].0),
            Key::Tab => {
                let at = TABS.iter().position(|(tab, _)| *tab == self.tab);
                self.show(TABS[(at.unwrap_or(0) + 1) % TABS.len()].0);
            }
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
            Key::Char('v') if self.tab != Tab::System => {
                if let Some(target) = self.target() {
                    self.explorer.open(explore::Level::Space(target.pid));
                    self.tab = Tab::System;
                }
            }
            Key::Char('n') => {
                if let Some(target) = self.target() {
                    let nice = self.find(target.pid).map_or(0, |p| p.nice);
                    self.dialog = Some(Dialog::Priority { target, nice });
                }
            }
            key => match self.tab {
                Tab::Processes => self.processes_key(key),
                Tab::Graph => self.graph_key(key),
                Tab::Map => self.map_key(key),
                Tab::System => {
                    let goto = self.explorer.key(key);
                    self.leave_system(goto);
                }
                Tab::Performance => {}
            },
        }
        true
    }

    fn processes_key(&mut self, key: Key) {
        let page = self.page as isize;
        match key {
            Key::Char('/') => self.searching = true,
            Key::Enter => {
                self.detail_open = !self.detail_open && !self.listed.is_empty();
                if self.detail_open {
                    self.cursor.move_to(self.cursor.row, &self.listed);
                }
            }
            // Escape closes the panel first, then clears the search.
            Key::Escape | Key::Backspace if self.detail_open => self.detail_open = false,
            Key::Escape => self.search.clear(),
            Key::Char('c') => self.options.sort = Some(Sort::Cpu),
            Key::Char('m') => self.options.sort = Some(Sort::Memory),
            Key::Char('p') => self.options.sort = Some(Sort::Pid),
            Key::Char('t') => self.options.tree = !self.options.tree,
            Key::Char('a') => self.options.all = !self.options.all,
            Key::Char('d') => self.options.compact = !self.options.compact,
            Key::Up => self.move_by(-1),
            Key::Down => self.move_by(1),
            Key::ScrollUp => self.move_by(-3),
            Key::ScrollDown => self.move_by(3),
            Key::PageUp => self.move_by(-page),
            Key::PageDown => self.move_by(page),
            Key::Home => {
                self.cursor = Cursor::default();
                // With the panel open it must still name a process.
                if self.detail_open {
                    self.cursor.move_to(0, &self.listed);
                }
            }
            Key::End => self.cursor.move_to(usize::MAX, &self.listed),
            _ => {}
        }
    }

    fn graph_key(&mut self, key: Key) {
        let Some(focus) = self.focus else {
            return;
        };
        let step = match key {
            Key::Left => graph::Step::Parent,
            Key::Right => graph::Step::Child,
            Key::Up | Key::ScrollUp => graph::Step::Previous,
            Key::Down | Key::ScrollDown => graph::Step::Next,
            Key::Enter => return self.open_details(focus),
            _ => return,
        };
        if let Some(next) = graph::step(&self.sampler.processes, focus, step) {
            self.focus = Some(next);
            // Returning to the list selects the same process.
            self.cursor.pid = Some(next);
        }
    }

    fn map_key(&mut self, key: Key) {
        let direction = match key {
            Key::Left => (-1.0, 0.0),
            Key::Right => (1.0, 0.0),
            Key::Up => (0.0, -1.0),
            Key::Down => (0.0, 1.0),
            Key::Char('m') => return self.measure = Measure::Memory,
            Key::Char('c') => return self.measure = Measure::Cpu,
            Key::Enter => {
                if let Some(name) = self.items.get(self.tile).map(|i| i.name.clone()) {
                    self.open_program(&name);
                }
                return;
            }
            _ => return,
        };
        self.tile = treemap::neighbour(&self.tiles, self.tile, direction);
    }
}

pub fn run(options: Options) -> io::Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other("--live needs a terminal"));
    }
    let color = options.color && std::env::var_os("NO_COLOR").is_none();
    let mouse = !options.no_mouse;

    let sampler = Sampler::new()?;
    let _terminal = terminal::Terminal::enter(mouse)?;
    let mut input = io::stdin().lock();
    // A short first interval so that the first screen appears quickly.
    std::thread::sleep(Duration::from_millis(300));
    let mut app = App::new(options, sampler);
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
        let animated = app.tab == Tab::System && app.explorer.animates() && !app.paused;
        let keys = loop {
            let mut bytes = [0; 1024];
            let read = input.read(&mut bytes)?;
            if read > 0 {
                break input::parse(&bytes[..read]);
            }
            let interval = Duration::from_millis(INTERVALS[app.interval]);
            let due = !app.paused && app.sampler.taken.elapsed() >= interval;
            if due || app.refresh_at.is_some_and(|at| Instant::now() >= at) {
                app.refresh_at = None;
                app.sampler.refresh()?;
                break Vec::new();
            }
            if animated && drawn.elapsed() >= FRAME {
                break Vec::new();
            }
            if crate::terminal_size().is_some_and(|size| size != (columns, rows)) {
                break Vec::new();
            }
        };

        for key in keys {
            let go_on = match key {
                Key::Click { column, row } => screen
                    .clicks
                    .iter()
                    .rev()
                    .find(|(area, _)| area.contains(column, row))
                    .is_none_or(|(_, action)| app.click(action.clone())),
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
    fn cursor_stays_with_its_process() {
        let mut cursor = Cursor::default();
        assert_eq!(cursor.locate(&[5, 6, 7]), 0);
        cursor.move_to(1, &[5, 6, 7]);
        assert_eq!(cursor.locate(&[6, 7, 5]), 0);
        // Process 6 exits: the cursor stays on the same line.
        assert_eq!(cursor.locate(&[7, 5]), 0);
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
}
