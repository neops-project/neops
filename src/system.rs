//! Machine-wide figures for the dashboard.

use crate::process::{field, read_lossy, sanitize, uptime_seconds};

#[derive(Default)]
pub struct Memory {
    pub total_kib: u64,
    /// Memory that could not be given to a new program without swapping.
    pub used_kib: u64,
    /// File cache, which the kernel can free when needed.
    pub cache_kib: u64,
    pub swap_total_kib: u64,
    pub swap_used_kib: u64,
}

/// Share of time in which at least one task had to wait for a resource, in
/// percent, averaged over the last 10 seconds.
pub struct Pressure {
    pub cpu: f64,
    pub memory: f64,
    pub io: f64,
}

pub struct Snapshot {
    pub hostname: String,
    pub uptime_seconds: u64,
    /// Load averages over 1, 5 and 15 minutes.
    pub load: String,
    /// Usage of all CPUs together and of each one, in percent.
    pub cpu_total: f64,
    pub cpu_cores: Vec<f64>,
    pub memory: Memory,
    /// `None` if the kernel does not measure it.
    pub pressure: Option<Pressure>,
}

/// Busy and total time of one CPU since boot, in clock ticks.
#[derive(Clone, Copy)]
struct Times {
    busy: u64,
    total: u64,
}

/// Parses the `cpu` lines of `/proc/stat`: first the sum, then each CPU.
fn parse_cpu_times(stat: &str) -> Vec<Times> {
    stat.lines()
        .take_while(|line| line.starts_with("cpu"))
        .map(|line| {
            // user, nice, system, idle, iowait, irq, softirq, steal
            let ticks: Vec<u64> = line
                .split_whitespace()
                .skip(1)
                .take(8)
                .filter_map(|v| v.parse().ok())
                .collect();
            let total: u64 = ticks.iter().sum();
            let idle: u64 = ticks.iter().skip(3).take(2).sum();
            Times {
                busy: total - idle,
                total,
            }
        })
        .collect()
}

fn usage(before: Times, now: Times) -> f64 {
    let total = now.total.saturating_sub(before.total);
    if total == 0 {
        return 0.0;
    }
    now.busy.saturating_sub(before.busy) as f64 / total as f64 * 100.0
}

fn parse_memory(meminfo: &str) -> Memory {
    let kib = |key: &str| {
        field(meminfo, key)
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let total = kib("MemTotal");
    let available = kib("MemAvailable");
    Memory {
        total_kib: total,
        used_kib: total.saturating_sub(available),
        cache_kib: (kib("Cached") + kib("SReclaimable")).min(available),
        swap_total_kib: kib("SwapTotal"),
        swap_used_kib: kib("SwapTotal").saturating_sub(kib("SwapFree")),
    }
}

/// Reads `avg10` from the "some" line of a `/proc/pressure` file.
fn parse_pressure(text: &str) -> Option<f64> {
    let some = text.lines().find(|line| line.starts_with("some "))?;
    some.split_whitespace()
        .find_map(|part| part.strip_prefix("avg10="))?
        .parse()
        .ok()
}

fn read_pressure() -> Option<Pressure> {
    let avg = |resource: &str| parse_pressure(&read(&format!("/proc/pressure/{resource}")));
    Some(Pressure {
        cpu: avg("cpu")?,
        memory: avg("memory")?,
        io: avg("io")?,
    })
}

/// Bytes moved since boot by the network and the disks.
#[derive(Default, Clone, Copy)]
pub struct IoCounters {
    pub received: u64,
    pub sent: u64,
    pub read: u64,
    pub written: u64,
}

/// Sums `/proc/net/dev` over the interfaces accepted by `counts`.
fn parse_network(text: &str, counts: impl Fn(&str) -> bool) -> (u64, u64) {
    text.lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| counts(name.trim()))
        .fold((0, 0), |(received, sent), (_, numbers)| {
            let numbers: Vec<u64> = numbers
                .split_whitespace()
                .map(|n| n.parse().unwrap_or(0))
                .collect();
            let at = |i: usize| numbers.get(i).copied().unwrap_or(0);
            (received + at(0), sent + at(8))
        })
}

/// Sums `/proc/diskstats`, which counts in sectors of 512 bytes.
fn parse_disks(text: &str, counts: impl Fn(&str) -> bool) -> (u64, u64) {
    text.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .filter(|fields| fields.len() > 9 && counts(fields[2]))
        .fold((0, 0), |(read, written), fields| {
            let bytes = |i: usize| fields[i].parse::<u64>().unwrap_or(0) * 512;
            (read + bytes(5), written + bytes(9))
        })
}

pub fn io_counters() -> IoCounters {
    // Only real hardware, so that traffic through virtual devices such as
    // bridges or encrypted volumes is not counted twice.
    let exists = |path: String| std::path::Path::new(&path).exists();
    let (received, sent) = parse_network(&read("/proc/net/dev"), |name| {
        exists(format!("/sys/class/net/{name}/device"))
    });
    let (read_bytes, written) = parse_disks(&read("/proc/diskstats"), |name| {
        exists(format!("/sys/block/{name}/device"))
    });
    IoCounters {
        received,
        sent,
        read: read_bytes,
        written,
    }
}

fn read(path: &str) -> String {
    read_lossy(path).unwrap_or_default()
}

/// CPU usage is a difference between two readings, so this keeps the last one.
pub struct Monitor {
    previous: Vec<Times>,
}

impl Monitor {
    pub fn new() -> Self {
        Monitor {
            previous: parse_cpu_times(&read("/proc/stat")),
        }
    }

    pub fn snapshot(&mut self) -> Snapshot {
        let now = parse_cpu_times(&read("/proc/stat"));
        let mut percent = now
            .iter()
            .zip(&self.previous)
            .map(|(&now, &before)| usage(before, now));
        let cpu_total = percent.next().unwrap_or(0.0);
        let cpu_cores = percent.collect();
        self.previous = now;

        let load = read("/proc/loadavg");
        Snapshot {
            hostname: sanitize(&read("/proc/sys/kernel/hostname")),
            uptime_seconds: uptime_seconds() as u64,
            load: load
                .split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" "),
            cpu_total,
            cpu_cores,
            memory: parse_memory(&read("/proc/meminfo")),
            pressure: read_pressure(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_cpu_usage_between_readings() {
        let before = parse_cpu_times("cpu  10 0 10 80 0 0 0 0 0 0\nintr 5");
        let now = parse_cpu_times("cpu  40 0 30 120 10 0 0 0 0 0\nintr 9");
        assert_eq!(before.len(), 1);
        assert_eq!(usage(before[0], now[0]), 50.0);
    }

    #[test]
    fn reads_pressure() {
        let text = "some avg10=1.50 avg60=0.02 avg300=0.04 total=9\nfull avg10=9.00 total=1\n";
        assert_eq!(parse_pressure(text), Some(1.5));
        assert_eq!(parse_pressure(""), None);
    }

    #[test]
    fn reads_network_and_disks() {
        let net = "head\n  lo: 5 0 0 0 0 0 0 0 5\n eth0: 100 1 0 0 0 0 0 0 200 2\n";
        assert_eq!(parse_network(net, |name| name != "lo"), (100, 200));
        let disks = "8 0 sda 1 0 4 0 1 0 6 0\n8 1 sda1 1 0 4 0 1 0 6 0\n";
        assert_eq!(parse_disks(disks, |name| name == "sda"), (2048, 3072));
    }

    #[test]
    fn reads_memory() {
        let memory = parse_memory("MemTotal: 1000 kB\nMemAvailable: 600 kB\nCached: 200 kB\n");
        assert_eq!((memory.used_kib, memory.cache_kib), (400, 200));
    }
}
