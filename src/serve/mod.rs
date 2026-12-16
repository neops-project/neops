//! The machine as a city in a web browser. The server only listens on this
//! computer, and its readings are only given to who has the key from the
//! terminal. It cannot change anything.

mod detail;
mod feed;
mod hardware;
mod history;
mod http;
mod json;
mod kmsg;

use std::fs::File;
use std::io::{self, Read};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::live::terminal;
use crate::process;
use crate::watch::events::Message;
use crate::watch::{collect, kernel};
use feed::Feed;
use history::{History, Kind};

pub const DEFAULT_PORT: u16 = 7420;
/// Connections served at the same time.
const CONNECTIONS: usize = 32;
/// How often collected events are sent on.
const PULSE: Duration = Duration::from_millis(200);

/// What the connections need.
pub struct Shared {
    port: u16,
    token: String,
    feed: Mutex<Feed>,
    history: Mutex<History>,
    started: Instant,
    /// Which sources work, and the latest state of the machine.
    latest: Mutex<(Arc<str>, Option<Arc<str>>)>,
    viewers: Mutex<Vec<SyncSender<Arc<str>>>>,
}

/// A thread that panicked while holding a lock must not stop the others.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One message of an event stream.
fn framed(name: &str, data: &str) -> Arc<str> {
    format!("event: {name}\ndata: {data}\n\n").into()
}

impl Shared {
    /// Adds a viewer and returns what it needs to start with.
    fn join(&self, viewer: SyncSender<Arc<str>>) -> Vec<Arc<str>> {
        let latest = lock(&self.latest);
        lock(&self.viewers).push(viewer);
        [Some(latest.0.clone()), latest.1.clone()]
            .into_iter()
            .flatten()
            .collect()
    }

    fn members(&self, program: &str) -> Vec<u32> {
        lock(&self.feed).members(program)
    }

    /// Milliseconds since the server started.
    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn timeline(&self, after: u64) -> String {
        lock(&self.history).timeline(self.now(), after)
    }

    fn replay(&self, from: u64, to: u64) -> String {
        lock(&self.history).replay(from, to)
    }

    fn broadcast(&self, message: &Arc<str>) {
        lock(&self.viewers).retain(|viewer| {
            // A slow viewer misses a message instead of holding up the rest.
            !matches!(
                viewer.try_send(message.clone()),
                Err(TrySendError::Disconnected(_))
            )
        });
    }
}

/// Passes on what the sources report.
fn distribute(shared: &Shared, receiver: Receiver<Message>, stop: &AtomicBool) {
    let mut sent = Instant::now();
    // The history keeps one state a second.
    let mut kept = None;
    while !stop.load(Ordering::Relaxed) {
        match receiver.recv_timeout(PULSE) {
            Ok(Message::Census(census)) => {
                let at = shared.now();
                let (state, point) = lock(&shared.feed).census(census, at);
                let message = framed("state", &state);
                if kept.is_none_or(|k| at >= k + 900) {
                    kept = Some(at);
                    let mut history = lock(&shared.history);
                    history.add(at, Kind::State, state.into());
                    history.point(point);
                }
                lock(&shared.latest).1 = Some(message.clone());
                shared.broadcast(&message);
            }
            Ok(Message::Event(event)) => lock(&shared.feed).event(event),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if sent.elapsed() >= PULSE {
            sent = Instant::now();
            let at = shared.now();
            let events = lock(&shared.feed).events(at);
            if let Some(events) = events {
                shared.broadcast(&framed("events", &events));
                lock(&shared.history).add(at, Kind::Events, events.into());
            }
        }
    }
}

/// A key that cannot be guessed.
fn token() -> io::Result<String> {
    let mut bytes = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Who uses neops: with `sudo`, the one who called it.
fn person() -> u32 {
    extern "C" {
        fn getuid() -> u32;
    }
    let called_by = std::env::var("SUDO_UID").ok().and_then(|v| v.parse().ok());
    // SAFETY: takes no arguments and cannot fail.
    called_by.unwrap_or_else(|| unsafe { getuid() })
}

/// What the page is told first: the mode, the users and which sources work.
fn greeting(root: bool, uid: u32, sources: &kernel::Kernel) -> String {
    let status = |status: &kernel::Status| match status {
        Ok(()) => "null".to_string(),
        Err(reason) => json::string(reason),
    };
    let users = process::user_names();
    let users = users
        .iter()
        .map(|(id, name)| json::list([id.to_string(), json::string(name)]));
    json::object(&[
        ("root", root.to_string()),
        ("uid", uid.to_string()),
        ("users", json::list(users)),
        ("files", status(&sources.files)),
        ("signals", status(&sources.signals)),
    ])
}

/// Serves until interrupted.
pub fn run(port: u16) -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!("cannot listen on port {port}: {e} (choose another with --port)"),
        )
    })?;
    listener.set_nonblocking(true)?;
    terminal::catch_quit_signals();

    let (sender, receiver) = sync_channel(16384);
    let stop = Arc::new(AtomicBool::new(false));
    let kernel = kernel::start(&sender, &stop);
    let (root, uid) = (kernel::is_root(), person());
    let hello = greeting(root, uid, &kernel);
    let shared = Arc::new(Shared {
        port,
        token: token()?,
        feed: Mutex::new(Feed::new()),
        history: Mutex::default(),
        started: Instant::now(),
        latest: Mutex::new((framed("hello", &hello), None)),
        viewers: Mutex::default(),
    });

    let mut threads = kernel.threads;
    let collector = collect::Collector::new();
    let stopping = stop.clone();
    threads.push(thread::spawn(move || {
        collect::run(collector, sender, stopping)
    }));
    let (hub, stopping) = (shared.clone(), stop.clone());
    threads.push(thread::spawn(move || distribute(&hub, receiver, &stopping)));

    println!("The city is running. Open this address in your browser:\n");
    println!("  http://127.0.0.1:{port}/#{}\n", shared.token);
    if root {
        println!("Root mode: the whole system is shown, with other users' command lines,");
        println!("files and the kernel's messages. Whoever has this address can see them.");
        for (name, status) in [("file access", &kernel.files), ("signals", &kernel.signals)] {
            if let Err(reason) = status {
                println!("  {name}: not fully visible ({reason})");
            }
        }
    } else {
        let name = process::user_names().remove(&uid);
        let name = name.unwrap_or_else(|| uid.to_string());
        println!("User mode ({name}): your programs are shown in full, others only from outside.");
        println!("Start neops with sudo for root mode.");
    }
    println!("\nOnly this computer can reach it. Press Ctrl-C to stop.");

    let open = Arc::new(AtomicUsize::new(0));
    while !terminal::quit_requested() {
        match listener.accept() {
            Ok((stream, _)) => {
                if open.load(Ordering::Relaxed) >= CONNECTIONS {
                    continue;
                }
                open.fetch_add(1, Ordering::Relaxed);
                let (shared, open) = (shared.clone(), open.clone());
                thread::spawn(move || {
                    // Some systems hand down the listener's non-blocking mode.
                    if stream.set_nonblocking(false).is_ok() {
                        // A browser closing its connection is not worth a word.
                        let _ = http::handle(stream, &shared);
                    }
                    open.fetch_sub(1, Ordering::Relaxed);
                });
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(_) => thread::sleep(Duration::from_millis(500)),
        }
    }

    // Waits for the sources, so that the kernel tracing is removed again.
    println!("\nstopping");
    stop.store(true, Ordering::Relaxed);
    for thread in threads {
        let _ = thread.join();
    }
    Ok(())
}
