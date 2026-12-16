//! The live web: the whole machine as a moving graph. Dots travel along its
//! lines whenever data is moved, work is done or a signal is sent.

mod braille;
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
    places: Vec<(Key, usize, usize)>,
    last: Instant,
}

/// The node reached from the selected one with an arrow key.
fn neighbour(
    places: &[(Key, usize, usize)],
    from: Option<&Key>,
    direction: (f64, f64),
) -> Option<Key> {
    let Some(&(_, x, y)) = places.iter().find(|(k, ..)| Some(k) == from) else {
        // Start with the most important one.
        return places.first().map(|p| p.0.clone());
    };
    places
        .iter()
        .filter_map(|(key, column, row)| {
            // A character cell is about twice as tall as it is wide.
            let dx = (*column as f64 - x as f64) / 2.0;
            let dy = *row as f64 - y as f64;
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
            places: Vec::new(),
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

    pub fn click(&mut self, key: Key) -> bool {
        let again = self.selected.as_ref() == Some(&key);
        self.selected = Some(key);
        again
    }

    pub fn key(&mut self, press: Press) {
        let layers = &mut self.world.layers;
        let direction = match press {
            Press::Left => (-1.0, 0.0),
            Press::Right => (1.0, 0.0),
            Press::Up => (0.0, -1.0),
            Press::Down => (0.0, 1.0),
            Press::Char('f') => return layers.files = !layers.files,
            Press::Char('w') => return layers.network = !layers.network,
            Press::Char('c') => return layers.cpu = !layers.cpu,
            Press::Char('i') => return layers.idle = !layers.idle,
            Press::Char('l') => return layers.links = !layers.links,
            _ => return,
        };
        self.selected = neighbour(&self.places, self.selected.as_ref(), direction);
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
        if !paused {
            // After a slow frame, do not jump.
            let step = away.min(Duration::from_millis(200));
            self.world.advance(step.as_secs_f64());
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
    ) -> (Vec<Line>, Vec<(Rect, Key)>) {
        self.update(paused);
        if columns < 60 || rows < 14 {
            let text = "  The web needs a window of at least 60×18.";
            return (vec![Line::new(), vec![span(WARN, text)]], Vec::new());
        }
        let log_rows = if rows >= 30 { 5 } else { 2 };
        let web_rows = rows - 1 - log_rows - 1;

        let room = (columns * web_rows / 80).clamp(20, 90);
        let shown = scene::visible(&self.world, self.selected.as_ref(), room);
        if !paused {
            let size = (columns as f64 * 2.0, web_rows as f64 * 4.0);
            scene::arrange(&mut self.world, &shown, size.0, size.1);
        }
        let selected = self.selected.as_ref();
        let picture = scene::draw(&self.world, &shown, selected, columns, web_rows);
        self.places = picture.places;

        let mut lines = vec![self.legend(columns)];
        lines.extend(picture.lines);
        // What is selected, or else a title for what just happened.
        let title = match &self.selected {
            Some(key) => span(TITLE, scene::describe(&self.world, key)),
            None => span(MUTED, "what just happened · arrows select a node"),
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
        let clicks = picture
            .clicks
            .into_iter()
            .map(|(mut area, key)| {
                area.y += 1;
                (area, key)
            })
            .collect();
        (lines, clicks)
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
