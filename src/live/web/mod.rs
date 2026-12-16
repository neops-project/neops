//! The live web: the whole machine as a moving graph. Dots travel along its
//! lines whenever data is moved, work is done or a signal is sent.

mod braille;
mod camera;
mod collect;
mod events;
mod kernel;
mod netlink;
mod scene;
mod world;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::input::Key as Press;
use crate::canvas::Rect;
use crate::ui::*;
use camera::Camera;
use events::Message;
pub use world::Key;
use world::{Flow, World};

pub struct Web {
    world: World,
    receiver: Receiver<Message>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    files: kernel::Status,
    signals: kernel::Status,
    pub selected: Option<Key>,
    camera: Camera,
    /// What was last drawn, which keys and the mouse refer to.
    size: (usize, usize),
    places: Vec<(Key, i64, i64)>,
    hits: Vec<(Rect, Key)>,
    map: Option<Rect>,
    /// What the mouse button is held on.
    grab: Option<Grab>,
    pointer: (usize, usize),
    last: Instant,
}

/// The canvas starts below the legend.
const CANVAS_TOP: usize = 1;
/// How much one step of the wheel or one press of a key zooms.
const WHEEL: f64 = 1.25;
const STEP: f64 = 1.5;

enum Held {
    Node(Key),
    Background,
    Map,
}

struct Grab {
    held: Held,
    /// The cell last seen under the pointer.
    at: (usize, usize),
    moved: bool,
    /// The node was selected before, so a click on it opens it.
    again: bool,
}

/// The node at a cell, or else one right next to it.
fn hit(hits: &[(Rect, Key)], column: usize, row: usize) -> Option<&Key> {
    let exact = hits.iter().find(|(area, _)| area.contains(column, row));
    let near = || {
        hits.iter()
            .filter(|(area, _)| area.w == 1)
            .filter(|(area, _)| area.x.abs_diff(column) <= 2 && area.y.abs_diff(row) <= 1)
            .min_by_key(|(area, _)| area.x.abs_diff(column) + 2 * area.y.abs_diff(row))
    };
    exact.or_else(near).map(|(_, key)| key)
}

/// The node reached from the selected one with an arrow key.
fn neighbour(
    places: &[(Key, i64, i64)],
    size: (usize, usize),
    from: Option<&Key>,
    direction: (f64, f64),
) -> Option<Key> {
    let Some(&(_, x, y)) = places.iter().find(|(k, ..)| Some(k) == from) else {
        // Start with the most important one on screen.
        let on_screen = |&&(_, x, y): &&(Key, i64, i64)| {
            (0..size.0 as i64).contains(&x) && (0..size.1 as i64).contains(&y)
        };
        let first = places.iter().find(on_screen).or_else(|| places.first());
        return first.map(|p| p.0.clone());
    };
    places
        .iter()
        .filter_map(|(key, column, row)| {
            // A character cell is about twice as tall as it is wide.
            let dx = (column - x) as f64 / 2.0;
            let dy = (row - y) as f64;
            let along = dx * direction.0 + dy * direction.1;
            let across = (dx * direction.1 - dy * direction.0).abs();
            (along > 0.0).then_some((along + 2.0 * across, key))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, key)| key.clone())
        .or_else(|| from.cloned())
}

impl Web {
    pub fn new() -> Self {
        let (sender, receiver) = sync_channel(4096);
        let stop = Arc::new(AtomicBool::new(false));
        let kernel = kernel::start(&sender, &stop);
        let mut threads = kernel.threads;
        let collector = collect::Collector::new();
        let stopping = stop.clone();
        threads.push(thread::spawn(move || {
            collect::run(collector, sender, stopping)
        }));
        Web {
            world: World::new(kernel.signals.is_ok()),
            receiver,
            stop,
            threads,
            files: kernel.files,
            signals: kernel.signals,
            selected: None,
            camera: Camera::default(),
            size: (0, 0),
            places: Vec::new(),
            hits: Vec::new(),
            map: None,
            grab: None,
            pointer: (0, 0),
            last: Instant::now(),
        }
    }

    /// The program the selection stands for, if it is one.
    pub fn program(&self) -> Option<&str> {
        match &self.selected {
            Some(Key::Program(name)) if name != collect::KERNEL => Some(name),
            _ => None,
        }
    }

    /// The size of the picture in dots.
    fn dots(&self) -> (f64, f64) {
        ((self.size.0 * 2) as f64, (self.size.1 * 4) as f64)
    }

    /// The dot in the middle of a cell of the picture.
    fn dot(column: usize, row: usize) -> (f64, f64) {
        ((column * 2) as f64 + 1.0, (row * 4) as f64 + 2.0)
    }

    /// The cell of the picture under a cell of the view.
    fn canvas(&self, column: usize, row: usize) -> Option<(usize, usize)> {
        let row = row.checked_sub(CANVAS_TOP)?;
        (column < self.size.0 && row < self.size.1).then_some((column, row))
    }

    fn selected_at(&self) -> Option<(f64, f64)> {
        let node = self.world.nodes.get(self.selected.as_ref()?)?;
        Some((node.x, node.y))
    }

    /// The left button was pressed.
    pub fn press(&mut self, column: usize, row: usize) {
        self.grab = None;
        let Some((column, row)) = self.canvas(column, row) else {
            return;
        };
        let map = self.map.filter(|map| map.contains(column, row));
        let (held, again) = if let Some(map) = map {
            let zoom = self.camera.zoom_target();
            self.camera
                .center_on(scene::map_place(map, column, row), zoom);
            (Held::Map, false)
        } else if let Some(key) = hit(&self.hits, column, row).cloned() {
            let again = self.selected.as_ref() == Some(&key);
            self.selected = Some(key.clone());
            (Held::Node(key), again)
        } else {
            (Held::Background, false)
        };
        self.grab = Some(Grab {
            held,
            at: (column, row),
            moved: false,
            again,
        });
    }

    /// The mouse moved with the button held: moves the node that was pressed,
    /// or the whole picture.
    pub fn drag(&mut self, column: usize, row: usize) {
        let size = self.dots();
        let column = column.min(self.size.0.saturating_sub(1));
        let row = row.saturating_sub(CANVAS_TOP);
        let row = row.min(self.size.1.saturating_sub(1));
        let Some(grab) = &mut self.grab else {
            return;
        };
        if (column, row) == grab.at {
            return;
        }
        let from = Self::dot(grab.at.0, grab.at.1);
        let to = Self::dot(column, row);
        grab.at = (column, row);
        grab.moved = true;
        match &grab.held {
            Held::Node(key) => {
                if let Some(node) = self.world.nodes.get_mut(key) {
                    (node.x, node.y) = self.camera.unproject(to, size);
                    node.pinned = true;
                }
            }
            Held::Background => self.camera.drag((to.0 - from.0, to.1 - from.1), size),
            Held::Map => {
                if let Some(map) = self.map {
                    let zoom = self.camera.zoom_target();
                    self.camera
                        .center_on(scene::map_place(map, column, row), zoom);
                }
            }
        }
    }

    /// The button was let go. Returns `true` to open the selected node.
    pub fn release(&mut self) -> bool {
        match self.grab.take() {
            Some(Grab {
                held: Held::Node(_),
                moved: false,
                again,
                ..
            }) => again,
            Some(Grab {
                held: Held::Background,
                moved: false,
                ..
            }) => {
                self.selected = None;
                false
            }
            _ => false,
        }
    }

    /// Where the wheel is about to be turned.
    pub fn point(&mut self, column: usize, row: usize) {
        self.pointer = (column, row);
    }

    /// Zooms around the selection if it is on screen, else around the middle.
    fn zoom_by_key(&mut self, factor: f64) {
        let size = self.dots();
        let middle = (size.0 / 2.0, size.1 / 2.0);
        let dot = self
            .selected_at()
            .map(|at| self.camera.project(at, size))
            .filter(|d| d.0 >= 0.0 && d.1 >= 0.0 && d.0 < size.0 && d.1 < size.1);
        self.camera.zoom_at(factor, dot.unwrap_or(middle), size);
    }

    pub fn key(&mut self, press: Press) {
        let size = self.dots();
        let pan = |x: f64, y: f64| (x * size.0 / 6.0, y * size.1 / 6.0);
        let layers = &mut self.world.layers;
        let direction = match press {
            Press::Left => (-1.0, 0.0),
            Press::Right => (1.0, 0.0),
            Press::Up => (0.0, -1.0),
            Press::Down => (0.0, 1.0),
            // The picture moves against the direction of looking.
            Press::ShiftLeft => return self.camera.drag(pan(1.0, 0.0), size),
            Press::ShiftRight => return self.camera.drag(pan(-1.0, 0.0), size),
            Press::ShiftUp => return self.camera.drag(pan(0.0, 1.0), size),
            Press::ShiftDown => return self.camera.drag(pan(0.0, -1.0), size),
            Press::ScrollUp | Press::ScrollDown => {
                let factor = if press == Press::ScrollUp {
                    WHEEL
                } else {
                    1.0 / WHEEL
                };
                let (column, row) = self.pointer;
                return match self.canvas(column, row) {
                    Some((column, row)) => {
                        self.camera.zoom_at(factor, Self::dot(column, row), size)
                    }
                    None => self.zoom_by_key(factor),
                };
            }
            Press::Char('+' | '=') => return self.zoom_by_key(STEP),
            Press::Char('-') => return self.zoom_by_key(1.0 / STEP),
            Press::Char('0') | Press::Home => return self.camera.reset(),
            Press::Char('o') => {
                if let Some(at) = self.selected_at() {
                    self.camera
                        .center_on(at, self.camera.zoom_target().max(3.0));
                }
                return;
            }
            Press::Char('p') => {
                let selected = self.selected.as_ref();
                if let Some(node) = selected.and_then(|key| self.world.nodes.get_mut(key)) {
                    node.pinned = !node.pinned;
                }
                return;
            }
            Press::Char('u') => {
                return self.world.nodes.values_mut().for_each(|n| n.pinned = false)
            }
            Press::Char('f') => return layers.files = !layers.files,
            Press::Char('w') => return layers.network = !layers.network,
            Press::Char('c') => return layers.cpu = !layers.cpu,
            Press::Char('i') => return layers.idle = !layers.idle,
            Press::Char('l') => return layers.links = !layers.links,
            _ => return,
        };
        self.selected = neighbour(&self.places, self.size, self.selected.as_ref(), direction);
        // Follow the selection when it leaves the screen.
        if let Some(at) = self.selected_at() {
            self.camera.keep_visible(at);
        }
    }

    /// Takes in what has happened and moves everything on.
    fn update(&mut self, paused: bool) {
        let now = Instant::now();
        let away = now.duration_since(self.last);
        self.last = now;
        // After looking elsewhere, old events would all appear at once.
        let stale = away > Duration::from_secs(1);
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                _ if paused => {}
                Message::Census(census) => self.world.census(census),
                Message::Event(_) if stale => {}
                Message::Event(event) => self.world.event(event),
            }
        }
        // After a slow frame, do not jump.
        let step = away.min(Duration::from_millis(200)).as_secs_f64();
        // Looking around works in a frozen picture too.
        self.camera.advance(step);
        if !paused {
            self.world.advance(step);
        }
    }

    /// The colors of the dots, which also shows what is switched on.
    fn legend(&self, columns: usize) -> Line {
        let layers = self.world.layers;
        let mut line = vec![span(TEXT, " ")];
        let parts = [
            (Flow::Read, "read", "f", layers.files),
            (Flow::Write, "write", "f", layers.files),
            (Flow::Received, "in", "w", layers.network),
            (Flow::Sent, "out", "w", layers.network),
            (Flow::Talk, "between programs", "", true),
            (Flow::Cpu, "cpu", "c", layers.cpu),
        ];
        for (flow, name, _, on) in parts {
            let style = if on { scene::flow_style(flow) } else { FAINT };
            line.push(span(style, "• "));
            line.push(span(if on { TEXT } else { FAINT }, format!("{name}  ")));
        }
        let signals = scene::flow_style(Flow::Signal(0));
        match &self.signals {
            Ok(()) => line.push(span(signals, "✦ signals")),
            Err(reason) => line.push(span(FAINT, format!("✦ signals: {reason}"))),
        }
        let files = match &self.files {
            Ok(()) => span(GOOD, "  files: all processes"),
            Err(_) => span(MUTED, "  files: yours only"),
        };
        line.push(files);
        fit(&line, columns)
    }

    pub fn render(
        &mut self,
        columns: usize,
        rows: usize,
        paused: bool,
    ) -> (Vec<Line>, Vec<(Rect, char)>) {
        self.update(paused);
        if columns < 60 || rows < 14 {
            let text = "  The web needs a window of at least 60×18.";
            return (vec![Line::new(), vec![span(WARN, text)]], Vec::new());
        }
        let log_rows = if rows >= 30 { 5 } else { 2 };
        let web_rows = rows - 1 - log_rows - 1;

        let room = (columns * web_rows / 80).clamp(20, 90);
        let selected = self.selected.as_ref();
        let base = scene::visible(&self.world, selected, room, false);
        // Zoomed in, fewer nodes share the screen, so more of them fit.
        let zoom = self.camera.zoom_target();
        let shown = if zoom > 1.0 {
            let room = (room as f64 * zoom * zoom) as usize;
            scene::visible(&self.world, selected, room, zoom >= 2.0)
        } else {
            base.clone()
        };
        self.size = (columns, web_rows);
        if !paused {
            let (width, height) = self.dots();
            scene::arrange(&mut self.world, &shown, &base, width, height);
        }
        let selected = self.selected.as_ref();
        let picture = scene::draw(
            &self.world,
            &shown,
            selected,
            &self.camera,
            columns,
            web_rows,
        );
        self.places = picture.places;
        self.hits = picture.hits;
        self.map = picture.map;

        let mut lines = vec![self.legend(columns)];
        lines.extend(picture.lines);
        // What is selected, or else a title for what just happened.
        let title = match &self.selected {
            Some(key) => span(TITLE, scene::describe(&self.world, key)),
            None => span(
                MUTED,
                "what just happened · drag to look around, wheel to zoom",
            ),
        };
        lines.push(edge('─', '─', &[title], columns));
        let log = &self.world.log;
        for i in 0..log_rows {
            let entry = log.len().checked_sub(log_rows - i).map(|at| &log[at]);
            lines.push(match entry {
                Some(entry) => {
                    let mut line = vec![
                        span(scene::flow_style(entry.flow), " • "),
                        span(TEXT, narrow(&entry.text)),
                    ];
                    if entry.count > 1 {
                        line.push(span(MUTED, format!("  ×{}", entry.count)));
                    }
                    fit(&line, columns)
                }
                None => Line::new(),
            });
        }
        let buttons = picture
            .buttons
            .into_iter()
            .map(|(mut area, key)| {
                area.y += CANVAS_TOP;
                (area, key)
            })
            .collect();
        (lines, buttons)
    }
}

impl Drop for Web {
    /// Waits for the threads, so that the kernel tracing is removed again.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// Tries the sources for a few seconds and prints what they report.
pub fn check() {
    use events::Event;
    let (sender, receiver) = sync_channel(100_000);
    let stop = Arc::new(AtomicBool::new(false));
    let kernel = kernel::start(&sender, &stop);
    let show = |status: &kernel::Status| match status {
        Ok(()) => "started".to_string(),
        Err(reason) => format!("NOT available: {reason}"),
    };
    println!("file access (fanotify): {}", show(&kernel.files));
    println!("signals and processes (tracing): {}", show(&kernel.signals));
    if kernel.threads.is_empty() {
        return;
    }

    // Make something happen: a program that reads a file, and one that is ended.
    thread::sleep(Duration::from_millis(300));
    let read = std::process::Command::new("cat")
        .arg("/etc/hostname")
        .stdout(std::process::Stdio::null())
        .status();
    let ended = std::process::Command::new("sleep")
        .arg("5")
        .spawn()
        .and_then(|mut child| {
            thread::sleep(Duration::from_millis(100));
            child.kill()?;
            child.wait()?;
            Ok(child.id())
        });
    thread::sleep(Duration::from_secs(1));
    stop.store(true, Ordering::Relaxed);
    for thread in kernel.threads {
        let _ = thread.join();
    }

    let events: Vec<Event> = receiver
        .try_iter()
        .filter_map(|message| match message {
            Message::Event(event) => Some(event),
            Message::Census(_) => None,
        })
        .collect();
    let count = |wanted: fn(&Event) -> bool| events.iter().filter(|e| wanted(e)).count();
    println!(
        "seen: {} file accesses, {} signals, {} programs started, {} ended",
        count(|e| matches!(e, Event::File { .. })),
        count(|e| matches!(e, Event::Signal { .. })),
        count(|e| matches!(e, Event::Exec { .. })),
        count(|e| matches!(e, Event::Exit { .. })),
    );
    let yes = |found: bool| if found { "yes" } else { "NO" };
    let saw_read = events
        .iter()
        .any(|e| matches!(e, Event::File { path, .. } if path.ends_with("/hostname")));
    let saw_kill = events.iter().any(|e| {
        matches!(e, Event::Signal { to, signal: 9, .. } if Some(to.pid) == ended.as_ref().ok().copied())
    });
    let saw_start = events
        .iter()
        .any(|e| matches!(e, Event::Exec { who } if who.name == "cat"));
    println!(
        "  cat reading /etc/hostname: {}",
        yes(saw_read && read.is_ok())
    );
    println!("  SIGKILL sent to a test sleep: {}", yes(saw_kill));
    println!("  cat being started: {}", yes(saw_start));
}
