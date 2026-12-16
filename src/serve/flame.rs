//! Where a process spends its processor time: its stacks are looked at about
//! a hundred times a second while it runs, through `perf_event_open`, and
//! added up. A user may do this with their own processes, and then only sees
//! the program's side; root also sees into the kernel.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::json;
use super::symbols::{self, Elf, Kernel};
use crate::process::{read_lossy, sanitize};

const PAUSE: Duration = Duration::from_millis(50);
const UNASKED: Duration = Duration::from_secs(6);
/// Samples a second on each busy thread. Not a round number, so as not to
/// fall into step with what the program does regularly.
const FREQUENCY: u64 = 99;
const THREADS: usize = 128;
/// Pages of the buffer for each thread, a power of two.
const PAGES: usize = 8;
/// The most different stacks that are kept apart.
const NODES: usize = 30_000;
/// Functions with a smaller share than one in this many are left out.
const SHARE: u64 = 400;
const HOTTEST: usize = 30;

/// Addresses from here on only say whose addresses follow.
const MARKER: u64 = -4095i64 as u64;
const FROM_KERNEL: u64 = -128i64 as u64;

/// `struct perf_event_attr` up to its fifth version.
#[repr(C)]
#[derive(Default)]
struct Attributes {
    kind: u32,
    size: u32,
    config: u64,
    frequency: u64,
    sample_type: u64,
    read_format: u64,
    flags: u64,
    wakeup: u32,
    breakpoint_type: u32,
    breakpoint_address: u64,
    breakpoint_length: u64,
    branch: u64,
    user_registers: u64,
    user_stack: u32,
    clock: i32,
    registers: u64,
    watermark: u32,
    deepest: u16,
    reserved: u16,
}

#[cfg(target_arch = "x86_64")]
const PERF_EVENT_OPEN: Option<i64> = Some(298);
#[cfg(target_arch = "aarch64")]
const PERF_EVENT_OPEN: Option<i64> = Some(241);
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const PERF_EVENT_OPEN: Option<i64> = None;

extern "C" {
    fn syscall(number: i64, ...) -> i64;
    fn getpagesize() -> i32;
    fn mmap(at: *mut u8, length: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut u8;
    fn munmap(at: *mut u8, length: usize) -> i32;
}

fn open(thread: u32, kernel: bool) -> io::Result<OwnedFd> {
    let number = PERF_EVENT_OPEN.ok_or_else(|| io::Error::other("not on this processor"))?;
    let mut attributes = Attributes {
        // A software event, the time a thread runs, which every machine has.
        kind: 1,
        size: std::mem::size_of::<Attributes>() as u32,
        config: 1,
        frequency: FREQUENCY,
        // Where it is, which thread, and the chain of callers.
        sample_type: 1 | 2 | 32,
        // A frequency rather than a period; without the hypervisor.
        flags: 1 << 10 | 1 << 6,
        ..Attributes::default()
    };
    if !kernel {
        attributes.flags |= 1 << 5 | 1 << 21;
    }
    // SAFETY: the attributes live through the call and give their own size.
    let fd = unsafe {
        syscall(
            number,
            &attributes as *const Attributes,
            thread as i32,
            -1i32,
            -1i32,
            8u64,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor was just created and belongs to us.
    Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

/// The buffer that the kernel writes a thread's samples into.
struct Ring {
    base: *mut u8,
    page: usize,
    _fd: OwnedFd,
}

impl Ring {
    fn new(thread: u32, kernel: bool) -> io::Result<Ring> {
        let fd = open(thread, kernel)?;
        // SAFETY: only asks for a number.
        let page = unsafe { getpagesize() } as usize;
        let length = (PAGES + 1) * page;
        // Readable and writable, shared with the kernel.
        // SAFETY: a new mapping at a place of the kernel's choosing.
        let base = unsafe { mmap(std::ptr::null_mut(), length, 3, 1, fd.as_raw_fd(), 0) };
        if base as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(Ring {
            base,
            page,
            _fd: fd,
        })
    }

    /// Gives every record that arrived to `take`.
    fn drain(&mut self, mut take: impl FnMut(u32, &[u8])) {
        // The first page holds where the kernel writes and we read.
        // SAFETY: both are aligned words within the mapping, which lives as
        // long as `self`, and the kernel reads and writes them atomically.
        let (head, tail) = unsafe {
            (
                &*(self.base.add(1024) as *const AtomicU64),
                &*(self.base.add(1032) as *const AtomicU64),
            )
        };
        let size = (PAGES * self.page) as u64;
        let end = head.load(Ordering::Acquire);
        let mut at = tail.load(Ordering::Relaxed);
        let copy = |from: u64, length: u64| -> Vec<u8> {
            (from..from + length)
                .map(|i| {
                    // SAFETY: the position is within the data pages.
                    unsafe {
                        self.base
                            .add(self.page + (i % size) as usize)
                            .read_volatile()
                    }
                })
                .collect()
        };
        while end.wrapping_sub(at) >= 8 && end.wrapping_sub(at) <= size {
            let header = copy(at, 8);
            let kind = u32::from_ne_bytes([header[0], header[1], header[2], header[3]]);
            let length = u64::from(u16::from_ne_bytes([header[6], header[7]]));
            if length < 8 || length > end - at {
                break;
            }
            take(kind, &copy(at + 8, length - 8));
            at += length;
        }
        tail.store(end, Ordering::Release);
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `new`, not used after this.
        unsafe { munmap(self.base, (PAGES + 1) * self.page) };
    }
}

/// The thread and its stack, innermost first, each address with whether it is
/// in the kernel.
fn parse_sample(body: &[u8]) -> Option<(u32, Vec<(u64, bool)>)> {
    let word = |at: usize| Some(u64::from_ne_bytes(body.get(at..at + 8)?.try_into().ok()?));
    let ip = word(0)?;
    let thread = (word(8)? >> 32) as u32;
    let count = word(16)?.min(512) as usize;
    let mut kernel = false;
    let mut chain = Vec::new();
    for i in 0..count {
        let address = word(24 + i * 8)?;
        if address >= MARKER {
            kernel = address == FROM_KERNEL;
        } else {
            chain.push((address, kernel));
        }
    }
    if chain.is_empty() {
        chain.push((ip, ip >> 63 == 1));
    }
    Some((thread, chain))
}

/// Code that a process has in its address space.
struct Code {
    start: u64,
    end: u64,
    offset: u64,
    path: String,
}

fn parse_maps(text: &str) -> Vec<Code> {
    text.lines()
        .filter_map(|line| {
            let mut rest = line;
            let mut fields = [""; 5];
            for field in &mut fields {
                rest = rest.trim_start();
                let end = rest.find(' ').unwrap_or(rest.len());
                (*field, rest) = rest.split_at(end);
            }
            if !fields[1].contains('x') {
                return None;
            }
            let (start, end) = fields[0].split_once('-')?;
            Some(Code {
                start: u64::from_str_radix(start, 16).ok()?,
                end: u64::from_str_radix(end, 16).ok()?,
                offset: u64::from_str_radix(fields[2], 16).ok()?,
                path: rest.trim().to_string(),
            })
        })
        .collect()
}

/// A function, or what is known instead of its name.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Frame {
    name: String,
    module: String,
    /// `thread`, `program`, `library`, `kernel`, `generated` or `unknown`.
    kind: &'static str,
}

#[derive(Default)]
struct Node {
    frame: usize,
    total: u64,
    children: HashMap<usize, usize>,
}

/// The stacks seen, as a tree from the thread down to the innermost function.
struct Tree {
    frames: Vec<Frame>,
    known: HashMap<Frame, usize>,
    nodes: Vec<Node>,
    /// How often each function was the innermost one.
    own: HashMap<usize, u64>,
    lost: u64,
}

impl Default for Tree {
    fn default() -> Self {
        Tree {
            frames: Vec::new(),
            known: HashMap::new(),
            nodes: vec![Node::default()],
            own: HashMap::new(),
            lost: 0,
        }
    }
}

impl Tree {
    /// Counts one stack, outermost first.
    fn add(&mut self, stack: &[Frame]) {
        let mut at = 0;
        self.nodes[0].total += 1;
        let mut innermost = None;
        for frame in stack {
            let id = match self.known.get(frame) {
                Some(&id) => id,
                None => {
                    self.frames.push(frame.clone());
                    self.known.insert(frame.clone(), self.frames.len() - 1);
                    self.frames.len() - 1
                }
            };
            innermost = Some(id);
            at = match self.nodes[at].children.get(&id) {
                Some(&child) => child,
                None if self.nodes.len() < NODES => {
                    let child = self.nodes.len();
                    self.nodes.push(Node {
                        frame: id,
                        ..Node::default()
                    });
                    self.nodes[at].children.insert(id, child);
                    child
                }
                None => break,
            };
            self.nodes[at].total += 1;
        }
        if let Some(id) = innermost {
            *self.own.entry(id).or_default() += 1;
        }
    }

    /// `[frame, samples, [children]]`, and the frames that are used.
    fn json(&self) -> String {
        let samples = self.nodes[0].total;
        let mut used: Vec<usize> = Vec::new();
        let mut places: HashMap<usize, usize> = HashMap::new();
        let mut place = |frame: usize| {
            *places.entry(frame).or_insert_with(|| {
                used.push(frame);
                used.len() - 1
            })
        };
        fn node(
            tree: &Tree,
            at: usize,
            least: u64,
            place: &mut impl FnMut(usize) -> usize,
        ) -> String {
            let this = &tree.nodes[at];
            let mut children: Vec<usize> = this
                .children
                .values()
                .copied()
                .filter(|&c| tree.nodes[c].total >= least)
                .collect();
            children.sort_by(|&a, &b| {
                let name = |c: usize| &tree.frames[tree.nodes[c].frame].name;
                name(a).cmp(name(b)).then(a.cmp(&b))
            });
            let children = json::list(
                children
                    .into_iter()
                    .map(|c| node(tree, c, least, &mut *place)),
            );
            // The root stands for no function.
            let frame = if at == 0 {
                "-1".to_string()
            } else {
                place(this.frame).to_string()
            };
            json::list([frame, this.total.to_string(), children])
        }
        let root = node(self, 0, samples.div_ceil(SHARE), &mut place);
        let mut own: Vec<(usize, u64)> = self.own.iter().map(|(&f, &n)| (f, n)).collect();
        own.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let own = json::list(
            own.into_iter()
                .take(HOTTEST)
                .map(|(frame, n)| json::list([place(frame).to_string(), n.to_string()])),
        );
        let frames = json::list(used.iter().map(|&f| {
            let f = &self.frames[f];
            json::list([
                json::string(&f.name),
                json::string(&f.module),
                json::string(f.kind),
            ])
        }));
        json::object(&[
            ("samples", samples.to_string()),
            ("lost", self.lost.to_string()),
            ("tree", root),
            ("own", own),
            ("frames", frames),
        ])
    }
}

/// Finds the function at an address of a process.
struct Names {
    pid: u32,
    program: String,
    code: Vec<Code>,
    read: Instant,
    files: HashMap<String, Option<Elf>>,
    kernel: Option<Kernel>,
}

impl Names {
    fn new(pid: u32) -> Names {
        let program = fs::read_link(format!("/proc/{pid}/exe"))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut names = Names {
            pid,
            program,
            code: Vec::new(),
            read: Instant::now(),
            files: HashMap::new(),
            kernel: None,
        };
        names.map();
        names
    }

    fn map(&mut self) {
        if let Some(text) = read_lossy(&format!("/proc/{}/maps", self.pid)) {
            self.code = parse_maps(&text);
        }
        self.read = Instant::now();
    }

    fn frame(&mut self, address: u64, kernel: bool) -> Frame {
        let frame = |name: String, module: &str, kind| Frame {
            name: sanitize(&name),
            module: sanitize(module),
            kind,
        };
        if kernel {
            let list = self.kernel.get_or_insert_with(Kernel::read);
            let name = list.at(address).unwrap_or_default().to_string();
            return frame(name, "kernel", "kernel");
        }
        let inside = |c: &&Code| address >= c.start && address < c.end;
        // Something may have been loaded since we looked.
        if !self.code.iter().any(|c| inside(&c)) && self.read.elapsed() > Duration::from_millis(500)
        {
            self.map();
        }
        let Some(code) = self.code.iter().find(inside) else {
            return frame(String::new(), "unknown place", "unknown");
        };
        if !code.path.starts_with('/') {
            return if code.path.is_empty() || code.path.starts_with("[anon") {
                frame(String::new(), "generated code", "generated")
            } else {
                frame(String::new(), &code.path, "kernel")
            };
        }
        let module = code.path.rsplit('/').next().unwrap_or(&code.path);
        let kind = if code.path == self.program {
            "program"
        } else {
            "library"
        };
        // As the process sees it, which may be inside a container.
        let path = format!("/proc/{}/root{}", self.pid, code.path);
        let elf = self
            .files
            .entry(code.path.clone())
            .or_insert_with(|| symbols::load(&path));
        let name = elf
            .as_ref()
            .and_then(|e| e.at(address - code.start + code.offset));
        frame(name.unwrap_or_default(), module, kind)
    }
}

/// The threads of a process, those that have run the most first.
fn threads(pid: u32) -> Vec<(u32, String)> {
    let mut found: Vec<(u64, u32, String)> = fs::read_dir(format!("/proc/{pid}/task"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let id: u32 = entry.file_name().to_str()?.parse().ok()?;
            let stat = read_lossy(&format!("/proc/{pid}/task/{id}/stat"))?;
            let (open, close) = (stat.find('(')?, stat.rfind(')')?);
            let fields: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
            let ticks: u64 = fields.get(11)?.parse().ok()?;
            let more: u64 = fields.get(12)?.parse().ok()?;
            Some((ticks + more, id, sanitize(stat.get(open + 1..close)?)))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    found.into_iter().map(|(_, id, name)| (id, name)).collect()
}

#[derive(Default)]
struct Watched {
    rings: HashMap<u32, (Ring, String)>,
}

impl Watched {
    /// Opens the new threads and forgets the ended ones.
    fn update(&mut self, pid: u32, kernel: bool) -> (usize, io::Result<()>) {
        let found = threads(pid);
        let alive: HashSet<u32> = found.iter().map(|t| t.0).collect();
        self.rings.retain(|id, _| alive.contains(id));
        let count = found.len();
        let mut result = Ok(());
        for (id, name) in found {
            if let Some(ring) = self.rings.get_mut(&id) {
                ring.1 = name;
            } else if self.rings.len() < THREADS {
                match Ring::new(id, kernel) {
                    Ok(ring) => {
                        self.rings.insert(id, (ring, name));
                    }
                    Err(e) => result = Err(e),
                }
            }
        }
        (count, result)
    }
}

#[derive(Default)]
struct State {
    tree: Tree,
    threads: usize,
    watched: usize,
}

fn follow(pid: u32, kernel: bool, state: &Mutex<State>, asked: &Mutex<Instant>, stop: &AtomicBool) {
    let mut names = Names::new(pid);
    let mut watched = Watched::default();
    let mut updated: Option<Instant> = None;
    let idle = || {
        asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .elapsed()
            > UNASKED
    };
    while !stop.load(Ordering::Relaxed) && !idle() {
        if updated.is_none_or(|at| at.elapsed() > Duration::from_millis(500)) {
            updated = Some(Instant::now());
            let (count, _) = watched.update(pid, kernel);
            if count == 0 {
                break;
            }
            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
            (state.threads, state.watched) = (count, watched.rings.len());
        }
        thread::sleep(PAUSE);
        for (ring, thread_name) in watched.rings.values_mut() {
            let mut stacks = Vec::new();
            let mut lost = 0;
            ring.drain(|kind, body| match kind {
                // Samples, and word that some did not fit.
                9 => stacks.extend(parse_sample(body)),
                2 => {
                    lost += body
                        .get(8..16)
                        .and_then(|b| b.try_into().ok())
                        .map_or(0, u64::from_ne_bytes);
                }
                _ => {}
            });
            if stacks.is_empty() && lost == 0 {
                continue;
            }
            let thread = Frame {
                name: thread_name.clone(),
                module: "thread".to_string(),
                kind: "thread",
            };
            let resolved: Vec<Vec<Frame>> = stacks
                .into_iter()
                .map(|(_, chain)| {
                    let mut stack = vec![thread.clone()];
                    for (depth, &(address, kernel)) in chain.iter().enumerate().rev() {
                        // Callers are given where they continue, one past
                        // the call.
                        let address = address - u64::from(depth > 0 && address > 0);
                        stack.push(names.frame(address, kernel));
                    }
                    stack
                })
                .collect();
            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
            state.tree.lost += lost;
            for stack in &resolved {
                state.tree.add(stack);
            }
        }
    }
}

/// The sampling of one process, on a thread of its own.
pub struct Flame {
    pub pid: u32,
    kernel: bool,
    state: Arc<Mutex<State>>,
    asked: Arc<Mutex<Instant>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    started: Instant,
}

impl Flame {
    /// `kernel` asks for the kernel's side too, which needs root; where even
    /// root is refused that, the program's side is sampled alone.
    pub fn start(pid: u32, mut kernel: bool) -> io::Result<Flame> {
        // Says now whether it is allowed at all.
        if let Err(error) = Ring::new(pid, kernel) {
            if !kernel {
                return Err(error);
            }
            kernel = false;
            Ring::new(pid, kernel)?;
        }
        let state = Arc::new(Mutex::new(State::default()));
        let asked = Arc::new(Mutex::new(Instant::now()));
        let stop = Arc::new(AtomicBool::new(false));
        let shared = (state.clone(), asked.clone(), stop.clone());
        let thread = thread::spawn(move || {
            follow(pid, kernel, &shared.0, &shared.1, &shared.2);
        });
        Ok(Flame {
            pid,
            kernel,
            state,
            asked,
            stop,
            thread: Some(thread),
            started: Instant::now(),
        })
    }

    pub fn running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Everything counted since it started.
    pub fn read(&self) -> String {
        *self.asked.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let fields = state.tree.json();
        // Adds what is known about the sampling itself.
        let about = format!(
            "\"seconds\":{},\"kernel\":{},\"threads\":{},\"watched\":{}",
            json::number(self.started.elapsed().as_secs_f64()),
            self.kernel,
            state.threads,
            state.watched
        );
        format!("{{{about},{}", &fields[1..])
    }
}

/// Why sampling could not start, in words.
pub fn refusal(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::PermissionDenied => "The kernel does not let you sample this process. \
             It may belong to another user; root mode can."
            .to_string(),
        _ => format!("Sampling is not possible: {error}."),
    }
}

impl Drop for Flame {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(name: &str) -> Frame {
        Frame {
            name: name.to_string(),
            module: "m".to_string(),
            kind: "program",
        }
    }

    #[test]
    fn adds_up_stacks() {
        let mut tree = Tree::default();
        tree.add(&[frame("main"), frame("a")]);
        tree.add(&[frame("main"), frame("a")]);
        tree.add(&[frame("main")]);
        let json = tree.json();
        // Frames are numbered from the innermost out.
        assert!(
            json.contains(r#""tree":[-1,3,[[1,3,[[0,2,[]]]]]]"#),
            "{json}"
        );
        assert!(json.contains(r#""own":[[0,2],[1,1]]"#), "{json}");
    }

    #[test]
    fn reads_samples() {
        let words = [
            0x10u64,
            5 << 32 | 4,
            5,
            FROM_KERNEL,
            0x20,
            -512i64 as u64,
            0x30,
            0x40,
        ];
        let body: Vec<u8> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
        assert_eq!(
            parse_sample(&body),
            Some((5, vec![(0x20, true), (0x30, false), (0x40, false)]))
        );
        assert_eq!(parse_sample(&body[..20]), None);
    }

    #[test]
    fn keeps_only_code_from_maps() {
        let code = parse_maps(
            "1000-2000 r--p 00000000 08:01 5 /bin/x\n\
             2000-3000 r-xp 00001000 08:01 5 /bin/my x\n",
        );
        assert_eq!(code.len(), 1);
        assert_eq!((code[0].start, code[0].offset), (0x2000, 0x1000));
        assert_eq!(code[0].path, "/bin/my x");
    }

    #[inline(never)]
    fn spin_for_the_sampler(stop: &AtomicBool) -> u64 {
        let mut n = 0u64;
        while !stop.load(Ordering::Relaxed) {
            n = std::hint::black_box(n.wrapping_mul(31).wrapping_add(1));
        }
        n
    }

    /// The whole way, from the kernel's samples to names.
    #[test]
    fn samples_a_busy_thread() {
        let stop = Arc::new(AtomicBool::new(false));
        let inside = stop.clone();
        let busy = thread::Builder::new()
            .name("spinner".to_string())
            .spawn(move || spin_for_the_sampler(&inside))
            .unwrap();
        // Some systems do not allow this even for one's own processes.
        let flame = Flame::start(std::process::id(), false);
        let found = flame.map(|flame| {
            thread::sleep(Duration::from_millis(900));
            flame.read()
        });
        stop.store(true, Ordering::Relaxed);
        busy.join().unwrap();
        if let Ok(found) = found {
            assert!(found.contains("spinner"), "{found}");
            assert!(found.contains("spin_for_the_sampler"), "{found}");
        }
    }
}
