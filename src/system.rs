//! Machine-wide figures for the dashboard.

use std::ffi::{c_char, CString};
use std::os::unix::fs::MetadataExt;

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
pub fn parse_pressure(text: &str) -> Option<f64> {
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

/// Every network interface but the loopback, with the bytes it has received
/// and sent since boot.
pub fn network_interfaces() -> Vec<(String, u64, u64)> {
    let text = read("/proc/net/dev");
    let names = text
        .lines()
        .filter_map(|line| Some(line.split_once(':')?.0.trim()))
        .filter(|&name| name != "lo");
    names
        .map(|name| {
            let (received, sent) = parse_network(&text, |other| other == name);
            (name.to_string(), received, sent)
        })
        .collect()
}

/// Disks and the devices built on them, with the bytes read and written since
/// boot. Loop and memory disks are left out.
pub fn block_devices() -> Vec<(String, u64, u64)> {
    let text = read("/proc/diskstats");
    let names = text
        .lines()
        .filter_map(|line| line.split_whitespace().nth(2))
        .filter(|name| !name.starts_with("loop") && !name.starts_with("ram"))
        .filter(|name| std::path::Path::new(&format!("/sys/block/{name}")).exists());
    names
        .map(|name| {
            let (read, written) = parse_disks(&text, |other| other == name);
            (name.to_string(), read, written)
        })
        .collect()
}

/// A mounted filesystem on a disk.
pub struct Mount {
    pub path: String,
    /// The partition or volume mounted there.
    pub source: String,
    /// The type of filesystem.
    pub kind: String,
    pub size_kib: u64,
    /// What normal users can still write.
    pub free_kib: u64,
    /// How full it is, counted like `df` does.
    pub used_percent: f64,
    /// Matches the files that are on it.
    pub device: u64,
}

/// Source, mount point and type of the real devices in `/proc/mounts`, each
/// device once.
fn parse_mounts(text: &str) -> Vec<(&str, String, &str)> {
    let mut devices = Vec::new();
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let (device, path, kind) = (parts.next()?, parts.next()?, parts.next()?);
            // Loop devices hold packaged programs, which are always full.
            let real = device.starts_with("/dev/") && !device.starts_with("/dev/loop");
            (real && !devices.contains(&device)).then(|| {
                devices.push(device);
                (device, path.replace("\\040", " "), kind)
            })
        })
        .collect()
}

/// Size, free space and fill level in KiB and percent.
fn usage_of(path: &str) -> Option<(u64, u64, f64)> {
    extern "C" {
        fn statvfs(path: *const c_char, buffer: *mut u64) -> i32;
    }
    let path = CString::new(path).ok()?;
    // Larger than `struct statvfs`, which is made of 64-bit fields.
    let mut buffer = [0u64; 32];
    // SAFETY: the path ends in zero and the buffer is large enough.
    if unsafe { statvfs(path.as_ptr(), buffer.as_mut_ptr()) } != 0 {
        return None;
    }
    let [_, fragment, blocks, free, available] = buffer[..5].try_into().ok()?;
    let used = blocks.saturating_sub(free);
    let percent = (used as f64 / (used + available).max(1) as f64 * 100.0).ceil();
    let kib = |count: u64| count.saturating_mul(fragment) / 1024;
    Some((kib(blocks), kib(available), percent))
}

pub fn mounts() -> Vec<Mount> {
    parse_mounts(&read("/proc/mounts"))
        .into_iter()
        .filter_map(|(source, path, kind)| {
            let (size_kib, free_kib, used_percent) = usage_of(&path)?;
            Some(Mount {
                device: std::fs::metadata(&path).ok()?.dev(),
                path: sanitize(&path),
                source: sanitize(source),
                kind: sanitize(kind),
                size_kib,
                free_kib,
                used_percent,
            })
        })
        .collect()
}

/// Counts established and listening sockets in `/proc/net/tcp`.
fn parse_connections(text: &str) -> (usize, usize) {
    let states = text
        .lines()
        .filter_map(|line| line.split_whitespace().nth(3));
    states.fold((0, 0), |(established, listening), state| match state {
        "01" => (established + 1, listening),
        "0A" => (established, listening + 1),
        _ => (established, listening),
    })
}

pub fn connections() -> (usize, usize) {
    let four = parse_connections(&read("/proc/net/tcp"));
    let six = parse_connections(&read("/proc/net/tcp6"));
    (four.0 + six.0, four.1 + six.1)
}

/// Page faults since boot.
pub fn page_faults() -> u64 {
    read("/proc/vmstat")
        .lines()
        .find_map(|line| line.strip_prefix("pgfault "))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0)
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
    fn reads_mounts_and_connections() {
        let mounts = "/dev/sda1 / ext4 rw 0 0\n/dev/sda1 /again ext4 rw 0 0\n\
                      /dev/loop0 /snap/x squashfs ro 0 0\nproc /proc proc rw 0 0\n\
                      /dev/sdb1 /media/my\\040disk vfat rw 0 0\n";
        let paths: Vec<String> = parse_mounts(mounts).into_iter().map(|m| m.1).collect();
        assert_eq!(paths, ["/", "/media/my disk"]);
        assert!(
            usage_of("/").is_some_and(|(size, free, p)| free <= size && (0.0..=100.0).contains(&p))
        );
        let tcp = "sl local rem st\n0: A B 01 x\n1: A B 0A x\n2: A B 06 x\n";
        assert_eq!(parse_connections(tcp), (1, 1));
    }

    #[test]
    fn reads_memory() {
        let memory = parse_memory("MemTotal: 1000 kB\nMemAvailable: 600 kB\nCached: 200 kB\n");
        assert_eq!((memory.used_kib, memory.cache_kib), (400, 200));
    }
}
