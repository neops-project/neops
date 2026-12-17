//! Turns what the sources report into the messages for the browser.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use super::hardware::Hardware;
use super::history::Point;
use super::{anon, json};
use crate::services;
use crate::system::{self, IoCounters, Monitor};
use crate::watch::collect::KERNEL;
use crate::watch::events::{signal_name, Census, Event, Who};

/// Different events in one message; more would not be seen anyway.
const EVENTS: usize = 200;
/// Processes that ended are remembered this long, for late events about them.
const MEMORY: Duration = Duration::from_secs(10);

/// What makes two events the same, so that they can be added up.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Kind {
    /// Rare events that matter come first.
    rank: u8,
    name: &'static str,
    program: String,
    other: String,
    /// A path or the address of another computer.
    target: String,
    port: u16,
    signal: u32,
}

/// The part of the city a program belongs to.
fn district(unit: Option<&str>) -> &'static str {
    match unit.map(services::kind) {
        Some("app" | "login") => "apps",
        Some("desktop") => "desktop",
        _ => "system",
    }
}

pub struct Feed {
    monitor: Monitor,
    /// The program of each process, and when it was last there.
    programs: HashMap<u32, (String, Instant)>,
    /// The control group of each process.
    units: HashMap<u32, Option<String>>,
    pending: BTreeMap<Kind, (u64, u32)>,
    dropped: u32,
    counters: (IoCounters, Instant),
    mounts: (String, Option<Instant>),
    hardware: Hardware,
}

impl Feed {
    pub fn new() -> Self {
        Feed {
            monitor: Monitor::new(),
            programs: HashMap::new(),
            units: HashMap::new(),
            pending: BTreeMap::new(),
            dropped: 0,
            counters: (system::io_counters(), Instant::now()),
            mounts: (String::new(), None),
            hardware: Hardware::new(),
        }
    }

    /// The processes of a program.
    pub fn members(&self, program: &str) -> Vec<u32> {
        let mut pids: Vec<u32> = self
            .programs
            .iter()
            // The page only knows the names as they are shown.
            .filter(|(_, (name, _))| anon::text(name) == program)
            .map(|(&pid, _)| pid)
            .collect();
        pids.sort_unstable();
        pids
    }

    fn program_of(&mut self, who: &Who) -> Option<String> {
        if let Some((name, seen)) = self.programs.get_mut(&who.pid) {
            *seen = Instant::now();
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
        self.programs
            .insert(who.pid, (name.clone(), Instant::now()));
        Some(name)
    }

    fn add(&mut self, kind: Kind, bytes: u64) {
        if self.pending.len() >= 4 * EVENTS && !self.pending.contains_key(&kind) {
            self.dropped += 1;
            return;
        }
        let total = self.pending.entry(kind).or_default();
        total.0 += bytes;
        total.1 += 1;
    }

    pub fn event(&mut self, event: Event) {
        let kind = |rank, name, program| Kind {
            rank,
            name,
            program,
            other: String::new(),
            target: String::new(),
            port: 0,
            signal: 0,
        };
        match event {
            Event::File {
                who,
                path,
                write,
                bytes,
            } => {
                let Some(program) = self.program_of(&who) else {
                    return;
                };
                let name = if write { "write" } else { "read" };
                let mut k = kind(5, name, program);
                k.target = path;
                self.add(k, bytes);
            }
            Event::Network {
                who,
                peer,
                port,
                sent,
                received,
            } => {
                let Some(program) = self.program_of(&who) else {
                    return;
                };
                for (name, bytes) in [("out", sent), ("in", received)] {
                    if bytes > 0 {
                        let mut k = kind(3, name, program.clone());
                        (k.target, k.port) = (peer.to_string(), port);
                        self.add(k, bytes);
                    }
                }
            }
            Event::Talk { from, to, bytes } => {
                let (Some(from), Some(to)) = (self.program_of(&from), self.program_of(&to)) else {
                    return;
                };
                if from != to {
                    let mut k = kind(4, "talk", from);
                    k.other = to;
                    self.add(k, bytes);
                }
            }
            Event::Disk { who, read, written } => {
                let Some(program) = self.program_of(&who) else {
                    return;
                };
                for (name, bytes) in [("diskread", read), ("diskwrite", written)] {
                    if bytes > 0 {
                        self.add(kind(4, name, program.clone()), bytes);
                    }
                }
            }
            Event::Signal { from, to, signal } => {
                let from = from.and_then(|who| self.program_of(&who));
                let Some(to) = self.program_of(&to) else {
                    return;
                };
                let mut k = kind(0, "signal", from.unwrap_or_else(|| KERNEL.to_string()));
                (k.other, k.signal) = (to, signal);
                self.add(k, 0);
            }
            Event::Fork { parent, child } => {
                // Until it runs another program, the child is its parent again.
                if let Some(program) = self.program_of(&parent) {
                    self.programs
                        .insert(child.pid, (program.clone(), Instant::now()));
                    self.add(kind(2, "fork", program), 0);
                }
            }
            Event::Exec { who } => {
                let before = self.programs.get(&who.pid).map(|p| p.0.clone());
                self.programs
                    .insert(who.pid, (who.name.clone(), Instant::now()));
                let mut k = kind(1, "exec", who.name);
                k.other = before.unwrap_or_default();
                self.add(k, 0);
            }
            Event::Exit { who } => {
                // Threads that end are not in the list of processes.
                if let Some((program, _)) = self.programs.get(&who.pid).cloned() {
                    self.add(kind(2, "exit", program), 0);
                }
            }
        }
    }

    /// The events since the last call, the important ones first.
    pub fn events(&mut self, at: u64) -> Option<String> {
        if self.pending.is_empty() {
            return None;
        }
        let pending = std::mem::take(&mut self.pending);
        let dropped =
            std::mem::take(&mut self.dropped) as usize + pending.len().saturating_sub(EVENTS);
        let events = pending
            .into_iter()
            .take(EVENTS)
            .map(|(kind, (bytes, count))| {
                let mut fields = vec![
                    ("k", json::string(kind.name)),
                    ("p", json::string(&kind.program)),
                    ("b", bytes.to_string()),
                    ("n", count.to_string()),
                ];
                if !kind.other.is_empty() {
                    fields.push(("q", json::string(&kind.other)));
                }
                if !kind.target.is_empty() {
                    fields.push(("t", json::string(&kind.target)));
                }
                if kind.port != 0 {
                    fields.push(("port", kind.port.to_string()));
                }
                if kind.name == "signal" {
                    fields.push(("s", json::string(&signal_name(kind.signal))));
                }
                json::object(&fields)
            });
        Some(json::object(&[
            ("t", at.to_string()),
            ("events", json::list(events)),
            ("dropped", dropped.to_string()),
        ]))
    }

    /// The mounted disks, read again only now and then.
    fn mounts(&mut self) -> String {
        if self
            .mounts
            .1
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(5))
        {
            let mounts = system::mounts().into_iter().map(|m| {
                json::object(&[
                    ("path", json::string(&m.path)),
                    ("size", m.size_kib.to_string()),
                    ("used", json::number(m.used_percent)),
                ])
            });
            self.mounts = (json::list(mounts), Some(Instant::now()));
        }
        self.mounts.0.clone()
    }

    /// The state of the whole machine at the moment `at`, in milliseconds since
    /// the start, and what the timeline keeps of it.
    pub fn census(&mut self, census: Census, at: u64) -> (String, Point) {
        let now = Instant::now();
        struct Program {
            cpu: f64,
            rss: u64,
            count: usize,
            oldest: u32,
            /// The CPU use and core of its busiest process.
            busiest: (f64, usize),
        }
        let mut programs: BTreeMap<&str, Program> = BTreeMap::new();
        for member in &census.processes {
            self.programs
                .insert(member.pid, (member.program.clone(), now));
            let program = programs.entry(&member.program).or_insert(Program {
                cpu: 0.0,
                rss: 0,
                count: 0,
                oldest: member.pid,
                busiest: (0.0, member.core),
            });
            program.cpu += member.cpu_percent;
            program.rss += member.rss_kib;
            program.count += 1;
            program.oldest = program.oldest.min(member.pid);
            if member.cpu_percent > program.busiest.0 {
                program.busiest = (member.cpu_percent, member.core);
            }
        }
        self.programs
            .retain(|_, (_, seen)| now.duration_since(*seen) < MEMORY);
        let alive = &self.programs;
        self.units.retain(|pid, _| alive.contains_key(pid));

        let index: HashMap<&str, usize> = programs
            .keys()
            .enumerate()
            .map(|(i, &name)| (name, i))
            .collect();
        let gpu: HashMap<u32, f64> = census.gpu.iter().copied().collect();
        // Short, as there are hundreds of them twice a second.
        let processes = json::list(census.processes.iter().map(|m| {
            json::list([
                m.pid.to_string(),
                index[m.program.as_str()].to_string(),
                json::number(m.cpu_percent),
                m.rss_kib.to_string(),
                m.threads.to_string(),
                json::string(&m.state.to_string()),
                json::number(*gpu.get(&m.pid).unwrap_or(&0.0)),
                m.core.to_string(),
                json::number(m.read),
                json::number(m.written),
                m.age.to_string(),
                m.uid.to_string(),
                u8::from(m.open).to_string(),
            ])
        }));
        let busiest = programs
            .iter()
            .max_by(|a, b| a.1.cpu.total_cmp(&b.1.cpu))
            .map_or_else(Default::default, |(name, p)| (name.to_string(), p.cpu));

        let list: Vec<String> = programs
            .iter()
            .map(|(&name, p)| {
                let unit = self
                    .units
                    .entry(p.oldest)
                    .or_insert_with(|| services::unit(p.oldest));
                let (district, service) = if name == KERNEL {
                    ("kernel", String::new())
                } else {
                    let service = unit.as_deref().map(services::name).unwrap_or_default();
                    // What follows an @ is chosen by whoever set the service
                    // up, such as the name of a network.
                    let service = match service.split_once('@') {
                        Some((kind, chosen))
                            if anon::active() && chosen.parse::<u32>().is_err() =>
                        {
                            kind.to_string()
                        }
                        _ => service,
                    };
                    (district(unit.as_deref()), service)
                };
                json::object(&[
                    ("name", json::string(name)),
                    ("district", json::string(district)),
                    ("service", json::string(&service)),
                    ("cpu", json::number(p.cpu)),
                    ("rss", p.rss.to_string()),
                    ("count", p.count.to_string()),
                    ("core", p.busiest.1.to_string()),
                ])
            })
            .collect();

        let name = |pid: &u32| self.programs.get(pid).map(|p| p.0.as_str());
        let mut peers: Vec<(&str, String, u16)> = census
            .peers
            .iter()
            .filter_map(|(pid, address, port)| Some((name(pid)?, address.to_string(), *port)))
            .collect();
        peers.sort();
        peers.dedup();
        let peers = json::list(peers.iter().map(|(program, address, port)| {
            json::list([
                json::string(program),
                json::string(address),
                port.to_string(),
            ])
        }));
        let mut links: Vec<(&str, &str)> = census
            .links
            .iter()
            .filter_map(|(a, b)| {
                let (a, b) = (name(a)?, name(b)?);
                (a != b).then_some((a.min(b), a.max(b)))
            })
            .collect();
        links.sort_unstable();
        links.dedup();
        let links = json::list(
            links
                .iter()
                .map(|(a, b)| json::list([json::string(a), json::string(b)])),
        );

        let snapshot = self.monitor.snapshot();
        let counters = system::io_counters();
        let seconds = now.duration_since(self.counters.1).as_secs_f64().max(0.001);
        let before = self.counters.0;
        let rate =
            |now: u64, before: u64| json::number(now.saturating_sub(before) as f64 / seconds);
        let rates = json::object(&[
            ("received", rate(counters.received, before.received)),
            ("sent", rate(counters.sent, before.sent)),
            ("read", rate(counters.read, before.read)),
            ("written", rate(counters.written, before.written)),
        ]);
        self.counters = (counters, now);
        let memory = json::object(&[
            ("total", snapshot.memory.total_kib.to_string()),
            ("used", snapshot.memory.used_kib.to_string()),
            ("cache", snapshot.memory.cache_kib.to_string()),
            ("swapTotal", snapshot.memory.swap_total_kib.to_string()),
            ("swapUsed", snapshot.memory.swap_used_kib.to_string()),
        ]);
        let mounts = self.mounts();
        let mut listeners: Vec<(&str, u16)> = census
            .listeners
            .iter()
            .filter_map(|(pid, port)| Some((self.programs.get(pid)?.0.as_str(), *port)))
            .collect();
        listeners.sort_unstable();
        listeners.dedup();
        let listeners = json::list(
            listeners
                .iter()
                .map(|(program, port)| json::list([json::string(program), port.to_string()])),
        );
        let point = Point {
            at,
            cpu: snapshot.cpu_total,
            memory: snapshot.memory.used_kib as f64 / snapshot.memory.total_kib.max(1) as f64
                * 100.0,
            network: (counters.received + counters.sent)
                .saturating_sub(before.received + before.sent) as f64
                / seconds,
            disk: (counters.read + counters.written).saturating_sub(before.read + before.written)
                as f64
                / seconds,
            busiest,
        };
        let hardware = self.hardware.read();
        let state = json::object(&[
            ("t", at.to_string()),
            ("processes", processes),
            ("listeners", listeners),
            ("hw", hardware),
            ("host", json::string(&snapshot.hostname)),
            ("uptime", snapshot.uptime_seconds.to_string()),
            ("load", json::string(&snapshot.load)),
            ("cpu", json::number(snapshot.cpu_total)),
            (
                "cores",
                json::list(census.cores.iter().map(|&c| json::number(c))),
            ),
            ("memory", memory),
            ("rates", rates),
            ("mounts", mounts),
            ("programs", json::list(list)),
            ("peers", peers),
            ("links", links),
        ]);
        (state, point)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::events::Member;

    fn member(pid: u32, program: &str) -> Member {
        Member {
            pid,
            ppid: 1,
            program: program.to_string(),
            cpu_percent: 5.0,
            core: 1,
            rss_kib: 100,
            threads: 1,
            state: 'S',
            read: 0.0,
            written: 2.0,
            age: 60,
            uid: 1000,
            open: true,
        }
    }

    #[test]
    fn adds_up_processes_and_events() {
        let mut feed = Feed::new();
        let census = Census {
            processes: vec![member(900_001, "demo"), member(900_002, "demo")],
            cores: vec![1.0, 2.0],
            listeners: vec![(900_002, 80)],
            gpu: vec![(900_001, 7.0)],
            ..Census::default()
        };
        let (state, point) = feed.census(census, 1234);
        assert_eq!(point.busiest, ("demo".to_string(), 10.0));
        assert!(
            state.contains(r#"[900001,0,5.0,100,1,"S",7.0,1,0.0,2.0,60,1000,1]"#),
            "{state}"
        );
        assert!(state.contains(r#""listeners":[["demo",80]]"#), "{state}");
        assert!(
            state.contains(r#""name":"demo","district":"system""#),
            "{state}"
        );
        assert!(
            state.contains(r#""cpu":10.0,"rss":200,"count":2,"core":1"#),
            "{state}"
        );
        assert_eq!(feed.members("demo"), [900_001, 900_002]);

        assert_eq!(feed.events(1), None);
        for pid in [900_001, 900_002] {
            feed.event(Event::File {
                who: Who::pid(pid),
                path: "/a \"b\"".to_string(),
                write: true,
                bytes: 10,
            });
        }
        feed.event(Event::Signal {
            from: None,
            to: Who::pid(900_001),
            signal: 15,
        });
        // Nothing is known about this one.
        feed.event(Event::Exit {
            who: Who::pid(900_009),
        });
        let events = feed.events(7).unwrap();
        // The signal comes first, and the two writes are one.
        let expected = concat!(
            r#"{"t":7,"events":[{"k":"signal","p":"kernel threads","b":0,"n":1,"q":"demo","s":"SIGTERM"},"#,
            r#"{"k":"write","p":"demo","b":20,"n":2,"t":"/a \"b\""}],"dropped":0}"#
        );
        assert_eq!(events, expected);
    }
}
