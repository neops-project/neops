//! What the web shows: programs, files, other computers and cores, and what is
//! moving between them.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::net::IpAddr;

use crate::display::format_memory;
use crate::sockets::port_name;
use crate::watch::collect::KERNEL;
use crate::watch::events::{signal_name, Census, Event, Who};

/// How long things stay after they were last used.
const FILE_STAYS: f64 = 8.0;
const HOST_STAYS: f64 = 10.0;
const ENDED_STAYS: f64 = 4.0;
/// Limits that keep a busy machine readable and fast.
const PARTICLES: usize = 400;
const LOG: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Core(usize),
    Disk,
    Program(String),
    File(String),
    Host(IpAddr),
}

/// What a moving dot stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Flow {
    Read,
    Write,
    Received,
    Sent,
    Talk,
    Disk,
    Cpu,
    Start,
    Signal(u32),
}

#[derive(Debug, Default)]
pub struct Node {
    /// Position from 0 to 1 in both directions.
    pub x: f64,
    pub y: f64,
    /// How much has happened here just now.
    pub heat: f64,
    pub cpu: f64,
    pub rss_kib: u64,
    pub members: usize,
    /// The core its busiest process runs on.
    core: usize,
    seen: f64,
    /// The place in a column of files or computers.
    pub slot: Option<usize>,
    /// Has been big enough to be drawn as more than a speck.
    pub featured: bool,
    /// Was put somewhere by hand and stays there.
    pub pinned: bool,
    pub ended: Option<f64>,
    /// CPU time not yet shown as a dot.
    owed: f64,
}

pub struct Particle {
    pub from: Key,
    pub to: Key,
    /// From 0 to 1 on the way; below 0 while waiting to start.
    pub progress: f64,
    duration: f64,
    pub flow: Flow,
}

pub struct Entry {
    pub text: String,
    pub flow: Flow,
    pub count: usize,
}

/// The parts of the picture that can be switched off.
#[derive(Clone, Copy)]
pub struct Layers {
    pub files: bool,
    pub network: bool,
    pub cpu: bool,
    /// Programs that are doing nothing.
    pub idle: bool,
    /// Lines for all pipes and sockets between programs.
    pub links: bool,
}

pub struct World {
    pub nodes: BTreeMap<Key, Node>,
    /// Which program started which.
    pub parents: BTreeMap<String, String>,
    /// Pipes and sockets between programs.
    pub links: BTreeSet<(Key, Key)>,
    /// Open connections to other computers.
    pub peers: BTreeSet<(Key, Key)>,
    /// Lines that something moved along lately, fading.
    pub active: BTreeMap<(Key, Key), (f64, Flow)>,
    pub particles: Vec<Particle>,
    pub log: VecDeque<Entry>,
    pub layers: Layers,
    pub cores: Vec<f64>,
    /// Whether the kernel reports starts and ends, so that readings need not.
    pub traced: bool,
    /// The program of each process and when it was last heard of.
    programs: HashMap<u32, (String, f64)>,
    time: f64,
    readings: usize,
}

/// Where something new appears, before it glides to its place.
fn entrance(key: &Key) -> (f64, f64) {
    match key {
        Key::File(_) => (0.0, 0.5),
        Key::Host(_) => (0.95, 0.5),
        Key::Disk => (0.02, 0.96),
        _ => (0.5, 0.5),
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl World {
    pub fn new(traced: bool) -> Self {
        World {
            nodes: BTreeMap::new(),
            parents: BTreeMap::new(),
            links: BTreeSet::new(),
            peers: BTreeSet::new(),
            active: BTreeMap::new(),
            particles: Vec::new(),
            log: VecDeque::new(),
            layers: Layers {
                files: true,
                network: true,
                cpu: true,
                idle: true,
                links: false,
            },
            cores: Vec::new(),
            traced,
            programs: HashMap::new(),
            time: 0.0,
            readings: 0,
        }
    }

    fn node(&mut self, key: &Key) -> &mut Node {
        let time = self.time;
        let near = match key {
            // A new program appears next to the one that started it.
            Key::Program(name) => self
                .parents
                .get(name)
                .and_then(|parent| self.nodes.get(&Key::Program(parent.clone())))
                .map(|parent| (parent.x, parent.y)),
            _ => None,
        };
        let node = self.nodes.entry(key.clone()).or_insert_with(|| {
            let (x, y) = near.unwrap_or_else(|| entrance(key));
            Node {
                x,
                y,
                ..Node::default()
            }
        });
        node.seen = time;
        node
    }

    /// The program a process belongs to.
    fn program_of(&mut self, who: &Who) -> Option<String> {
        if let Some((name, seen)) = self.programs.get_mut(&who.pid) {
            *seen = self.time;
            return Some(name.clone());
        }
        if who.name.is_empty() {
            return None;
        }
        // Kernel threads carry names such as "kworker/0:1".
        let name = if who.name.starts_with("kworker") || who.name.contains('/') {
            KERNEL.to_string()
        } else {
            who.name.clone()
        };
        self.programs.insert(who.pid, (name.clone(), self.time));
        Some(name)
    }

    fn program_key(&mut self, who: &Who) -> Option<Key> {
        let key = Key::Program(self.program_of(who)?);
        self.node(&key).ended = None;
        Some(key)
    }

    fn note(&mut self, flow: Flow, text: String) {
        // Repeats of a recent entry are counted instead of listed again.
        if let Some(entry) = self.log.iter_mut().rev().take(6).find(|e| e.text == text) {
            entry.count += 1;
            return;
        }
        self.log.push_back(Entry {
            text,
            flow,
            count: 1,
        });
        if self.log.len() > LOG {
            self.log.pop_front();
        }
    }

    /// Sends `count` dots along a line, one after the other.
    fn send(&mut self, from: Key, to: Key, flow: Flow, count: usize) {
        let ends = if from <= to {
            (from.clone(), to.clone())
        } else {
            (to.clone(), from.clone())
        };
        self.active.insert(ends, (1.0, flow));
        for key in [&from, &to] {
            if let Some(node) = self.nodes.get_mut(key) {
                node.heat = (node.heat + 0.3).min(1.5);
                node.seen = self.time;
            }
        }
        for i in 0..count {
            if self.particles.len() >= PARTICLES {
                break;
            }
            self.particles.push(Particle {
                from: from.clone(),
                to: to.clone(),
                progress: -0.22 * i as f64,
                duration: if matches!(flow, Flow::Signal(_)) {
                    2.2
                } else {
                    1.2
                },
                flow,
            });
        }
    }

    /// More dots for more data, but not in proportion.
    fn dots(bytes: u64) -> usize {
        match bytes {
            0..=4095 => 1,
            4096..=65535 => 2,
            65536..=1_048_575 => 3,
            _ => 5,
        }
    }

    fn amount(bytes: u64) -> String {
        match bytes {
            0 => String::new(),
            1..=1023 => format!(" {bytes} B"),
            _ => format!(" {}", format_memory(bytes / 1024)),
        }
    }

    pub fn event(&mut self, event: Event) {
        match event {
            Event::File {
                who,
                path,
                write,
                bytes,
            } => {
                let Some(program) = self.program_key(&who) else {
                    return;
                };
                let file = Key::File(path.clone());
                self.node(&file);
                let (flow, verb) = if write {
                    (Flow::Write, "writes")
                } else {
                    (Flow::Read, "reads")
                };
                if let Key::Program(name) = &program {
                    let what = file_name(&path);
                    self.note(flow, format!("{name} {verb} {what}{}", Self::amount(bytes)));
                }
                if write {
                    self.send(program, file, flow, Self::dots(bytes));
                } else {
                    self.send(file, program, flow, Self::dots(bytes));
                }
            }
            Event::Network {
                who,
                peer,
                port,
                sent,
                received,
            } => {
                let Some(program) = self.program_key(&who) else {
                    return;
                };
                let host = Key::Host(peer);
                self.node(&host);
                let service = port_name(port).map_or(String::new(), |n| format!(" ({n})"));
                let Key::Program(name) = program.clone() else {
                    return;
                };
                if sent > 0 {
                    let amount = Self::amount(sent);
                    self.note(
                        Flow::Sent,
                        format!("{name} sends to {peer}{service}{amount}"),
                    );
                    self.send(program.clone(), host.clone(), Flow::Sent, Self::dots(sent));
                }
                if received > 0 {
                    let amount = Self::amount(received);
                    let text = format!("{name} receives from {peer}{service}{amount}");
                    self.note(Flow::Received, text);
                    self.send(host, program, Flow::Received, Self::dots(received));
                }
            }
            Event::Talk { from, to, bytes } => {
                let (Some(from), Some(to)) = (self.program_key(&from), self.program_key(&to))
                else {
                    return;
                };
                if from != to {
                    self.send(from, to, Flow::Talk, Self::dots(bytes));
                }
            }
            Event::Disk { who, read, written } => {
                let Some(program) = self.program_key(&who) else {
                    return;
                };
                self.node(&Key::Disk);
                if read > 0 {
                    self.send(Key::Disk, program.clone(), Flow::Disk, Self::dots(read));
                }
                if written > 0 {
                    self.send(program, Key::Disk, Flow::Disk, Self::dots(written));
                }
            }
            Event::Signal { from, to, signal } => {
                let from = from
                    .and_then(|who| self.program_key(&who))
                    .unwrap_or_else(|| Key::Program("kernel".to_string()));
                self.node(&from);
                let Some(to) = self.program_key(&to) else {
                    return;
                };
                if let (Key::Program(a), Key::Program(b)) = (&from, &to) {
                    let text = format!("{a} sends {} to {b}", signal_name(signal));
                    self.note(Flow::Signal(signal), text);
                }
                self.send(from, to, Flow::Signal(signal), 1);
            }
            Event::Fork { parent, child } => {
                // Until it runs another program, the child is its parent again.
                if let Some(name) = self.program_of(&parent) {
                    self.programs.insert(child.pid, (name.clone(), self.time));
                    let node = self.node(&Key::Program(name));
                    node.members += 1;
                    node.heat = (node.heat + 0.4).min(1.5);
                }
            }
            Event::Exec { who } => {
                let before = self.programs.get(&who.pid).map(|p| p.0.clone());
                self.programs.insert(who.pid, (who.name.clone(), self.time));
                let Some(parent) = before.filter(|p| *p != who.name) else {
                    return;
                };
                self.parents
                    .entry(who.name.clone())
                    .or_insert_with(|| parent.clone());
                self.leave(&parent);
                let child = Key::Program(who.name.clone());
                let node = self.node(&child);
                node.members += 1;
                node.ended = None;
                self.note(Flow::Start, format!("{parent} starts {}", who.name));
                self.send(Key::Program(parent), child, Flow::Start, 1);
            }
            Event::Exit { who } => {
                // Threads that end are not in the list of processes.
                let Some((name, _)) = self.programs.get(&who.pid).cloned() else {
                    return;
                };
                self.note(Flow::Start, format!("{name} ({}) ends", who.pid));
                self.leave(&name);
            }
        }
    }

    /// One process fewer runs a program.
    fn leave(&mut self, program: &str) {
        let time = self.time;
        if let Some(node) = self.nodes.get_mut(&Key::Program(program.to_string())) {
            node.members = node.members.saturating_sub(1);
            node.heat = (node.heat + 0.4).min(1.5);
            if node.members == 0 {
                node.ended = Some(time);
            }
        }
    }

    pub fn census(&mut self, census: Census) {
        self.cores = census.cores;
        for core in 0..self.cores.len() {
            self.node(&Key::Core(core));
        }

        struct Total {
            cpu: f64,
            rss: u64,
            members: usize,
            busiest: (f64, usize),
            /// The oldest process whose parent runs another program.
            parent: Option<(u32, String)>,
        }
        let names: HashMap<u32, &str> = census
            .processes
            .iter()
            .map(|m| (m.pid, m.program.as_str()))
            .collect();
        let mut totals: BTreeMap<&str, Total> = BTreeMap::new();
        for member in &census.processes {
            let total = totals.entry(&member.program).or_insert(Total {
                cpu: 0.0,
                rss: 0,
                members: 0,
                busiest: (0.0, 0),
                parent: None,
            });
            total.cpu += member.cpu_percent;
            total.rss += member.rss_kib;
            total.members += 1;
            if member.cpu_percent > total.busiest.0 {
                total.busiest = (member.cpu_percent, member.core);
            }
            if let Some(&parent) = names.get(&member.ppid) {
                let older = total.parent.as_ref().is_none_or(|p| member.pid < p.0);
                if parent != member.program && older {
                    total.parent = Some((member.pid, parent.to_string()));
                }
            }
        }

        // Without the kernel's reports, compare with the previous reading.
        let report = !self.traced && self.readings > 0;
        let started: Vec<(u32, String, u32)> = census
            .processes
            .iter()
            .filter(|m| report && !self.programs.contains_key(&m.pid))
            .map(|m| (m.pid, m.program.clone(), m.ppid))
            .collect();

        for (&name, total) in &totals {
            if let Some((_, parent)) = &total.parent {
                self.parents.insert(name.to_string(), parent.clone());
            }
            let node = self.node(&Key::Program(name.to_string()));
            node.cpu = total.cpu;
            node.rss_kib = total.rss;
            node.members = total.members;
            node.core = total.busiest.1;
            node.ended = None;
        }
        // A program without processes has ended.
        let time = self.time;
        for (key, node) in &mut self.nodes {
            if let Key::Program(name) = key {
                if !totals.contains_key(name.as_str()) && node.ended.is_none() {
                    // What only the kernel reports may be newer than the reading.
                    if time - node.seen > 1.0 {
                        (node.ended, node.members, node.cpu) = (Some(time), 0, 0.0);
                    }
                }
            }
        }

        let ended: Vec<(u32, String)> = self
            .programs
            .iter()
            .filter(|(pid, (_, seen))| report && !names.contains_key(pid) && time - seen < 1.5)
            .map(|(&pid, (name, _))| (pid, name.clone()))
            .collect();
        for (pid, name) in ended {
            self.note(Flow::Start, format!("{name} ({pid}) ends"));
            self.programs.remove(&pid);
        }
        for member in &census.processes {
            self.programs
                .insert(member.pid, (member.program.clone(), time));
        }
        // Forget processes that have been gone for a while.
        self.programs.retain(|_, (_, seen)| time - *seen < 10.0);
        for (_, name, parent) in started {
            if let Some((by, _)) = self.programs.get(&parent).cloned() {
                self.note(Flow::Start, format!("{by} starts {name}"));
                if by != name {
                    let (by, name) = (Key::Program(by), Key::Program(name));
                    self.send(by, name, Flow::Start, 1);
                }
            }
        }

        let key = |pid: &u32| names.get(pid).map(|n| Key::Program(n.to_string()));
        self.links = census
            .links
            .iter()
            .filter_map(|(a, b)| {
                let (a, b) = (key(a)?, key(b)?);
                (a != b).then(|| if a < b { (a, b) } else { (b, a) })
            })
            .collect();
        self.peers = census
            .peers
            .iter()
            .filter_map(|(pid, address, _)| Some((key(pid)?, Key::Host(*address))))
            .collect();
        for (_, host) in self.peers.clone() {
            self.node(&host);
        }
        self.readings += 1;
    }

    /// Moves everything on by `seconds`.
    pub fn advance(&mut self, seconds: f64) {
        self.time += seconds;
        let time = self.time;
        for particle in &mut self.particles {
            particle.progress += seconds / particle.duration;
        }
        self.particles.retain(|p| p.progress < 1.0);
        let fade = (-seconds * 1.2).exp();
        for node in self.nodes.values_mut() {
            node.heat *= fade;
        }
        for (heat, _) in self.active.values_mut() {
            *heat *= fade;
        }
        self.active.retain(|_, (heat, _)| *heat > 0.05);
        self.nodes.retain(|key, node| match key {
            Key::File(_) => time - node.seen < FILE_STAYS,
            Key::Host(_) => time - node.seen < HOST_STAYS,
            Key::Program(_) => node.ended.is_none_or(|at| time - at < ENDED_STAYS),
            Key::Core(_) | Key::Disk => true,
        });

        // Computation: dots from a core to the program running on it.
        if !self.layers.cpu {
            return;
        }
        let mut work = Vec::new();
        for (key, node) in &mut self.nodes {
            if !matches!(key, Key::Program(_)) || node.cpu < 2.0 {
                continue;
            }
            node.owed += seconds * (node.cpu / 30.0).min(6.0);
            if node.owed >= 1.0 {
                node.owed = 0.0;
                work.push((node.core, key.clone()));
            }
        }
        for (core, program) in work {
            self.send(Key::Core(core), program, Flow::Cpu, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::events::Member;

    fn member(pid: u32, ppid: u32, program: &str, cpu: f64) -> Member {
        Member {
            pid,
            ppid,
            program: program.to_string(),
            cpu_percent: cpu,
            core: 1,
            rss_kib: 100,
            threads: 1,
            state: 'S',
            read: 0.0,
            written: 0.0,
            age: 0,
            uid: 0,
            open: true,
        }
    }

    fn world() -> World {
        let mut world = World::new(true);
        world.census(Census {
            processes: vec![member(1, 0, "systemd", 0.0), member(5, 1, "bash", 80.0)],
            cores: vec![0.0, 50.0],
            links: vec![(1, 5)],
            peers: vec![(5, "1.2.3.4".parse().unwrap(), 443)],
            ..Census::default()
        });
        world
    }

    fn program(name: &str) -> Key {
        Key::Program(name.to_string())
    }

    #[test]
    fn follows_a_process_from_start_to_end() {
        let mut world = world();
        let bash = |pid| Who {
            pid,
            name: "bash".to_string(),
        };
        world.event(Event::Fork {
            parent: bash(5),
            child: bash(9),
        });
        world.event(Event::Exec {
            who: Who {
                pid: 9,
                name: "ls".to_string(),
            },
        });
        assert_eq!(world.parents["ls"], "bash");
        assert_eq!(world.nodes[&program("ls")].members, 1);
        assert_eq!(world.nodes[&program("bash")].members, 1);
        world.event(Event::Exit { who: Who::pid(9) });
        assert!(world.nodes[&program("ls")].ended.is_some());
        let log: Vec<&str> = world.log.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(log, ["bash starts ls", "ls (9) ends"]);
        // It stays for a moment and then disappears.
        world.advance(1.0);
        assert!(world.nodes.contains_key(&program("ls")));
        world.advance(5.0);
        assert!(!world.nodes.contains_key(&program("ls")));
    }

    #[test]
    fn data_moves_in_the_right_direction() {
        let mut world = world();
        let file = Key::File("/a/b".to_string());
        world.event(Event::File {
            who: Who::pid(5),
            path: "/a/b".to_string(),
            write: false,
            bytes: 10_000,
        });
        assert_eq!(world.particles.len(), 2);
        assert!(world.particles.iter().all(|p| p.from == file));
        assert_eq!(world.log[0].text, "bash reads b 9 K");
        for _ in 0..40 {
            world.advance(0.1);
        }
        // Only the dots for CPU work are left.
        assert!(world.particles.iter().all(|p| p.flow == Flow::Cpu));
        world.advance(10.0);
        assert!(!world.nodes.contains_key(&file));
    }

    #[test]
    fn signals_name_both_ends() {
        let mut world = world();
        for _ in 0..2 {
            world.event(Event::Signal {
                from: Some(Who::pid(1)),
                to: Who::pid(5),
                signal: 15,
            });
        }
        assert_eq!(world.log[0].text, "systemd sends SIGTERM to bash");
        assert_eq!(world.log[0].count, 2);
    }

    #[test]
    fn busy_programs_receive_work_from_their_core() {
        let mut world = world();
        world.advance(1.0);
        assert!(world
            .particles
            .iter()
            .any(|p| p.from == Key::Core(1) && p.to == program("bash")));
        assert_eq!(world.links.len(), 1);
        assert_eq!(world.parents["bash"], "systemd");
    }
}
