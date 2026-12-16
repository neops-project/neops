//! Reads processes repeatedly and keeps histories for the charts.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::time::Instant;

use crate::detail::History;
use crate::memory::{self, Physical};
use crate::process::{self, Process, TICKS_PER_SECOND};
use crate::system::{self, IoCounters, Monitor, Mount, Snapshot};

/// How many readings of the machine are kept.
const LENGTH: usize = 500;

/// Values of the whole machine over time.
#[derive(Default)]
pub struct Series {
    pub cpu: VecDeque<f64>,
    pub cores: Vec<VecDeque<f64>>,
    pub memory: VecDeque<f64>,
    /// Bytes per second.
    pub received: VecDeque<f64>,
    pub sent: VecDeque<f64>,
    pub read: VecDeque<f64>,
    pub written: VecDeque<f64>,
}

fn push(series: &mut VecDeque<f64>, value: f64) {
    if series.len() == LENGTH {
        series.pop_front();
    }
    series.push_back(value);
}

pub struct Sampler {
    /// CPU time of each process at the last reading, by pid and start time.
    ticks: HashMap<(u32, u64), u64>,
    io: IoCounters,
    monitor: Monitor,
    pub taken: Instant,
    pub processes: Vec<Process>,
    pub snapshot: Snapshot,
    pub series: Series,
    pub history: History,
    pub physical: Physical,
    pub mounts: Vec<Mount>,
    pub connections: (usize, usize),
    /// Page faults per second.
    pub faults: VecDeque<f64>,
    fault_count: u64,
}

impl Sampler {
    /// The first reading only has something to compare with after `refresh`.
    pub fn new() -> io::Result<Self> {
        let mut monitor = Monitor::new();
        let snapshot = monitor.snapshot();
        let processes = process::read_all()?;
        Ok(Sampler {
            ticks: processes
                .iter()
                .map(|p| ((p.pid, p.start_time), p.cpu_ticks))
                .collect(),
            io: system::io_counters(),
            monitor,
            taken: Instant::now(),
            processes,
            snapshot,
            series: Series::default(),
            history: History::default(),
            physical: memory::physical(),
            mounts: system::mounts(),
            connections: system::connections(),
            faults: VecDeque::new(),
            fault_count: system::page_faults(),
        })
    }

    pub fn refresh(&mut self) -> io::Result<()> {
        let mut processes = process::read_all()?;
        let now = Instant::now();
        let elapsed = now.duration_since(self.taken).as_secs_f64().max(0.001);

        // Usage since the last reading, not the lifetime average of `ps`.
        for p in &mut processes {
            if let Some(&before) = self.ticks.get(&(p.pid, p.start_time)) {
                let used = p.cpu_ticks.saturating_sub(before) as f64 / TICKS_PER_SECOND as f64;
                p.cpu_percent = used / elapsed * 100.0;
            }
        }
        self.ticks = processes
            .iter()
            .map(|p| ((p.pid, p.start_time), p.cpu_ticks))
            .collect();
        self.history.record(&processes);
        self.processes = processes;

        self.snapshot = self.monitor.snapshot();
        let io = system::io_counters();
        let rate = |now: u64, before: u64| now.saturating_sub(before) as f64 / elapsed;
        let series = &mut self.series;
        push(&mut series.received, rate(io.received, self.io.received));
        push(&mut series.sent, rate(io.sent, self.io.sent));
        push(&mut series.read, rate(io.read, self.io.read));
        push(&mut series.written, rate(io.written, self.io.written));
        self.io = io;

        push(&mut series.cpu, self.snapshot.cpu_total);
        series
            .cores
            .resize_with(self.snapshot.cpu_cores.len(), VecDeque::new);
        for (core, &load) in series.cores.iter_mut().zip(&self.snapshot.cpu_cores) {
            push(core, load);
        }
        let memory = &self.snapshot.memory;
        let used = memory.used_kib as f64 / memory.total_kib.max(1) as f64 * 100.0;
        push(&mut series.memory, used);

        self.physical = memory::physical();
        self.mounts = system::mounts();
        self.connections = system::connections();
        let faults = system::page_faults();
        push(&mut self.faults, rate(faults, self.fault_count));
        self.fault_count = faults;

        self.taken = now;
        Ok(())
    }
}
