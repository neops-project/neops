//! What the machine itself is doing: clocks, temperatures, devices and the
//! kernel's own counters. Everything is read from `/proc` and `/sys`.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::time::Instant;

use super::json;
use super::kmsg::KernelLog;
use crate::process::{field, read_lossy, sanitize};
use crate::system;

fn text(path: &str) -> Option<String> {
    Some(sanitize(read_lossy(path)?.trim()))
}

fn number(path: &str) -> Option<u64> {
    read_lossy(path)?.trim().parse().ok()
}

/// The names in a directory, in order.
fn names(path: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

struct Sensor {
    /// The driver, such as `coretemp` or `nvme`.
    name: String,
    label: String,
    celsius: f64,
}

/// Temperatures and fans.
fn sensors() -> (Vec<Sensor>, Vec<u64>) {
    let mut temperatures = Vec::new();
    let mut fans = Vec::new();
    for device in names("/sys/class/hwmon") {
        let base = format!("/sys/class/hwmon/{device}");
        let name = text(&format!("{base}/name")).unwrap_or_default();
        for file in names(&base) {
            let Some(stem) = file.strip_suffix("_input") else {
                continue;
            };
            if stem.starts_with("fan") {
                fans.extend(number(&format!("{base}/{file}")));
            }
            if !stem.starts_with("temp") {
                continue;
            }
            let Some(milli) = number(&format!("{base}/{file}")) else {
                continue;
            };
            temperatures.push(Sensor {
                name: name.clone(),
                label: text(&format!("{base}/{stem}_label")).unwrap_or_default(),
                celsius: milli as f64 / 1000.0,
            });
        }
    }
    (temperatures, fans)
}

/// Lines of `name: values` in `/proc/meminfo`, in KiB.
fn memory(meminfo: &str) -> String {
    let kib = |key: &str| {
        field(meminfo, key)
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let shared = kib("Shmem");
    json::object(&[
        ("total", kib("MemTotal").to_string()),
        ("programs", kib("AnonPages").to_string()),
        ("shared", shared.to_string()),
        (
            "cache",
            (kib("Cached") + kib("Buffers"))
                .saturating_sub(shared)
                .to_string(),
        ),
        (
            "kernel",
            (kib("Slab") + kib("KernelStack") + kib("PageTables")).to_string(),
        ),
        ("free", kib("MemFree").to_string()),
        ("dirty", kib("Dirty").to_string()),
    ])
}

/// The time each processor has spent so far: in programs, in the kernel,
/// waiting for drives, serving interrupts, and altogether.
fn core_times(stat: &str) -> Vec<[u64; 5]> {
    stat.lines()
        .filter(|line| line.starts_with("cpu") && !line.starts_with("cpu "))
        .map(|line| {
            let v: Vec<u64> = line
                .split_whitespace()
                .skip(1)
                .map(|n| n.parse().unwrap_or(0))
                .collect();
            let at = |i: usize| v.get(i).copied().unwrap_or(0);
            [
                at(0) + at(1),
                at(2),
                at(4),
                at(5) + at(6),
                (0..8).map(at).sum(),
            ]
        })
        .collect()
}

/// How the time between two readings was split, in percent.
fn shares(before: [u64; 5], now: [u64; 5]) -> [f64; 4] {
    let total = now[4].saturating_sub(before[4]).max(1) as f64;
    [0, 1, 2, 3].map(|i| now[i].saturating_sub(before[i]) as f64 / total * 100.0)
}

/// What a line of `/proc/interrupts` belongs to, and whether that is a device.
fn source(label: &str, rest: &[&str]) -> Option<(String, bool)> {
    if label.parse::<u32>().is_err() {
        let kernel = match label {
            "LOC" => "timer",
            "RES" => "rescheduling",
            "CAL" => "calls between cores",
            "TLB" => "memory map flushes",
            "IWI" => "deferred work",
            "TRM" => "heat",
            _ => return None,
        };
        return Some((kernel.to_string(), false));
    }
    // The controller and the line on it come before the names.
    let names = rest.get(2..)?.join(" ");
    let mut name = names.rsplit(", ").next()?.split(':').next()?.to_string();
    // The queues of one device are one source.
    if name.starts_with("nvme") {
        if let Some(q) = name.rfind('q') {
            name.truncate(q);
        }
    }
    let plain = name.trim_end_matches(|c: char| c.is_ascii_digit());
    if let Some(plain) = plain.strip_suffix(['_', '.']) {
        name = plain.to_string();
    }
    (!name.is_empty()).then_some((name, true))
}

/// How often each source has interrupted each processor so far.
fn interrupts(text: &str) -> BTreeMap<(String, bool), Vec<u64>> {
    let mut lines = text.lines();
    let cpus = lines.next().map_or(0, |l| l.split_whitespace().count());
    let mut found: BTreeMap<(String, bool), Vec<u64>> = BTreeMap::new();
    for line in lines {
        let Some((label, rest)) = line.split_once(':') else {
            continue;
        };
        let words: Vec<&str> = rest.split_whitespace().collect();
        let Some(counts) = words.get(..cpus) else {
            continue;
        };
        let Some(key) = source(label.trim(), &words[cpus..]) else {
            continue;
        };
        let total = found.entry(key).or_insert_with(|| vec![0; cpus]);
        for (sum, count) in total.iter_mut().zip(counts) {
            *sum += count.parse().unwrap_or(0);
        }
    }
    found
}

/// USB devices and the drivers in the kernel. They change rarely, so they are
/// asked for separately from the readings.
pub fn inventory() -> String {
    let usb = names("/sys/bus/usb/devices")
        .into_iter()
        .filter_map(|device| {
            let base = format!("/sys/bus/usb/devices/{device}");
            let product = text(&format!("{base}/product"))?;
            // The sockets of the machine itself are not devices.
            if product.contains("Host Controller") {
                return None;
            }
            let maker = text(&format!("{base}/manufacturer")).unwrap_or_default();
            Some(json::object(&[
                ("name", json::string(&product)),
                ("maker", json::string(&maker)),
                (
                    "speed",
                    number(&format!("{base}/speed")).unwrap_or(0).to_string(),
                ),
            ]))
        });
    let usb = json::list(usb);
    let modules = read_lossy("/proc/modules").unwrap_or_default();
    let modules = modules.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        let name = sanitize(words.next()?);
        let size: u64 = words.next()?.parse().ok()?;
        let users = words.nth(1)?;
        let users = users
            .split(',')
            .filter(|u| !u.is_empty() && *u != "-" && !u.starts_with('['))
            .map(|u| json::string(&sanitize(u)));
        Some(json::list([
            json::string(&name),
            (size / 1024).to_string(),
            json::list(users),
        ]))
    });
    json::object(&[("usb", usb), ("modules", json::list(modules))])
}

/// The number after `name` in `/proc/stat`.
fn counter(stat: &str, name: &str) -> u64 {
    stat.lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
        .unwrap_or(0)
}

/// Reads the hardware again and again, to tell how fast counters grow.
pub struct Hardware {
    counters: HashMap<String, u64>,
    times: Vec<[u64; 5]>,
    interrupts: BTreeMap<(String, bool), Vec<u64>>,
    log: KernelLog,
    taken: Instant,
    latest: String,
}

impl Hardware {
    pub fn new() -> Self {
        Hardware {
            counters: HashMap::new(),
            times: Vec::new(),
            interrupts: BTreeMap::new(),
            log: KernelLog::open(),
            taken: Instant::now(),
            latest: String::new(),
        }
    }

    /// The readings as JSON, renewed at most once a second.
    pub fn read(&mut self) -> String {
        let elapsed = self.taken.elapsed().as_secs_f64();
        if !self.latest.is_empty() && elapsed < 1.0 {
            return self.latest.clone();
        }
        self.taken = Instant::now();
        let mut counters = HashMap::new();
        let elapsed = elapsed.max(0.001);
        // How much a counter grew per second; nothing on the first reading.
        let before = std::mem::take(&mut self.counters);
        let mut rate = |key: String, now: u64| {
            let grown = before.get(&key).map_or(0, |&b| now.saturating_sub(b));
            counters.insert(key, now);
            grown as f64 / elapsed
        };

        let (temperatures, fans) = sensors();
        // Temperatures of the cores by the number the kernel gives each.
        let core_temperature: HashMap<u64, f64> = temperatures
            .iter()
            .filter_map(|s| Some((s.label.strip_prefix("Core ")?.parse().ok()?, s.celsius)))
            .collect();
        let stat = read_lossy("/proc/stat").unwrap_or_default();
        let times = core_times(&stat);
        let mut cores = Vec::new();
        for i in 0.. {
            let base = format!("/sys/devices/system/cpu/cpu{i}");
            if !Path::new(&base).exists() {
                break;
            }
            let core = number(&format!("{base}/topology/core_id")).unwrap_or(i);
            let mhz = |name| number(&format!("{base}/cpufreq/{name}")).unwrap_or(0) / 1000;
            let at = i as usize;
            let split = match (self.times.get(at), times.get(at)) {
                (Some(&before), Some(&now)) => shares(before, now),
                _ => [0.0; 4],
            };
            // How long it slept in each of its states since the last reading.
            let mut sleep = Vec::new();
            for state in names(&format!("{base}/cpuidle")) {
                let folder = format!("{base}/cpuidle/{state}");
                let name = text(&format!("{folder}/name")).unwrap_or_default();
                // In this one it only waits, awake.
                if name == "POLL" {
                    continue;
                }
                let micros = number(&format!("{folder}/time")).unwrap_or(0);
                let share = rate(format!("idle {i} {state}"), micros) / 10_000.0;
                sleep.push(json::list([
                    json::string(&name),
                    json::number(share.min(100.0)),
                ]));
            }
            cores.push(json::object(&[
                ("core", core.to_string()),
                ("split", json::list(split.map(json::number))),
                ("sleep", json::list(sleep)),
                ("mhz", mhz("scaling_cur_freq").to_string()),
                ("max", mhz("cpuinfo_max_freq").to_string()),
                (
                    "temp",
                    json::number(*core_temperature.get(&core).unwrap_or(&0.0)),
                ),
            ]));
        }
        let others = temperatures
            .iter()
            .filter(|s| !s.label.starts_with("Core "))
            .map(|s| {
                json::object(&[
                    ("name", json::string(&s.name)),
                    ("label", json::string(&s.label)),
                    ("temp", json::number(s.celsius)),
                ])
            });

        let network = system::network_interfaces()
            .into_iter()
            .map(|(name, received, sent)| {
                let up = text(&format!("/sys/class/net/{name}/operstate"));
                json::object(&[
                    ("name", json::string(&name)),
                    ("up", (up.as_deref() == Some("up")).to_string()),
                    (
                        "received",
                        json::number(rate(format!("rx {name}"), received)),
                    ),
                    ("sent", json::number(rate(format!("tx {name}"), sent))),
                ])
            });
        let network = json::list(network);
        let disks = system::block_devices()
            .into_iter()
            .map(|(name, read, written)| {
                let sectors = number(&format!("/sys/block/{name}/size")).unwrap_or(0);
                let label = text(&format!("/sys/block/{name}/dm/name"));
                json::object(&[
                    ("name", json::string(label.as_deref().unwrap_or(&name))),
                    ("size", (sectors / 2).to_string()),
                    ("read", json::number(rate(format!("read {name}"), read))),
                    (
                        "written",
                        json::number(rate(format!("written {name}"), written)),
                    ),
                ])
            });
        let disks = json::list(disks);

        let gpu = names("/sys/class/drm").into_iter().find_map(|card| {
            let base = format!("/sys/class/drm/{card}");
            let mhz = number(&format!("{base}/gt_cur_freq_mhz"))?;
            let max = number(&format!("{base}/gt_max_freq_mhz")).unwrap_or(mhz);
            Some(json::object(&[
                ("mhz", mhz.to_string()),
                ("max", max.to_string()),
            ]))
        });
        let battery = names("/sys/class/power_supply")
            .into_iter()
            .find_map(|supply| {
                let base = format!("/sys/class/power_supply/{supply}");
                let percent = number(&format!("{base}/capacity"))?;
                let status = text(&format!("{base}/status")).unwrap_or_default();
                // Some batteries tell the power, others current and voltage.
                let read = |name: &str| number(&format!("{base}/{name}"));
                let watts = read("power_now")
                    .map(|microwatts| microwatts as f64 / 1e6)
                    .or_else(|| {
                        Some(read("current_now")? as f64 * read("voltage_now")? as f64 / 1e12)
                    });
                Some(json::object(&[
                    ("percent", percent.to_string()),
                    ("status", json::string(&status)),
                    ("watts", json::number(watts.unwrap_or(0.0))),
                ]))
            });

        let pressure = |resource: &str| {
            let text = read_lossy(&format!("/proc/pressure/{resource}")).unwrap_or_default();
            json::number(system::parse_pressure(&text).unwrap_or(0.0))
        };
        let kernel = json::object(&[
            (
                "switches",
                json::number(rate("ctxt".into(), counter(&stat, "ctxt"))),
            ),
            (
                "interrupts",
                json::number(rate("intr".into(), counter(&stat, "intr"))),
            ),
            (
                "forks",
                json::number(rate("processes".into(), counter(&stat, "processes"))),
            ),
            ("running", counter(&stat, "procs_running").to_string()),
            ("blocked", counter(&stat, "procs_blocked").to_string()),
            ("pressureCpu", pressure("cpu")),
            ("pressureMemory", pressure("memory")),
            ("pressureIo", pressure("io")),
        ]);

        // What the processor draws, as it counts itself. Only root may read it.
        let power = names("/sys/class/powercap")
            .into_iter()
            .filter(|zone| zone.starts_with("intel-rapl:"))
            .filter_map(|zone| {
                let base = format!("/sys/class/powercap/{zone}");
                let used = number(&format!("{base}/energy_uj"))?;
                let name = text(&format!("{base}/name"))?;
                let watts = rate(format!("energy {zone}"), used) / 1e6;
                Some(json::list([json::string(&name), json::number(watts)]))
            });
        let power = json::list(power);

        let now = interrupts(&read_lossy("/proc/interrupts").unwrap_or_default());
        let mut sources: Vec<(f64, &str, bool, Vec<f64>)> = now
            .iter()
            .filter_map(|(key, counts)| {
                let before = self.interrupts.get(key)?;
                let rates: Vec<f64> = counts
                    .iter()
                    .zip(before)
                    .map(|(now, then)| now.saturating_sub(*then) as f64 / elapsed)
                    .collect();
                let total: f64 = rates.iter().sum();
                (total > 0.0).then_some((total, key.0.as_str(), key.1, rates))
            })
            .collect();
        sources.sort_by(|a, b| b.0.total_cmp(&a.0));
        let sources = json::list(
            sources
                .into_iter()
                .take(20)
                .map(|(_, name, device, rates)| {
                    json::object(&[
                        ("name", json::string(name)),
                        ("device", device.to_string()),
                        ("rates", json::list(rates.into_iter().map(json::number))),
                    ])
                }),
        );

        self.interrupts = now;
        self.times = times;
        self.counters = counters;
        self.latest = json::object(&[
            ("cores", json::list(cores)),
            ("sensors", json::list(others)),
            ("fans", json::list(fans.iter().map(u64::to_string))),
            ("network", network),
            ("disks", disks),
            ("gpu", gpu.unwrap_or_else(|| "null".to_string())),
            ("battery", battery.unwrap_or_else(|| "null".to_string())),
            ("kernel", kernel),
            ("interrupts", sources),
            ("power", power),
            ("log", self.log.read()),
            (
                "memory",
                memory(&read_lossy("/proc/meminfo").unwrap_or_default()),
            ),
        ]);
        self.latest.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_memory_and_counters() {
        let meminfo = "MemTotal: 100 kB\nAnonPages: 40 kB\nCached: 30 kB\nShmem: 10 kB\n";
        let memory = memory(meminfo);
        assert!(
            memory.contains(r#""programs":40,"shared":10,"cache":20"#),
            "{memory}"
        );
        assert_eq!(counter("intr 5 1 2\nctxt 9\n", "intr"), 5);
    }

    #[test]
    fn splits_the_time_of_processors() {
        let stat = "cpu  9 9 9 9 9 9 9 9\ncpu0 10 0 5 80 5 0 0 0 0 0\n";
        let before = core_times(stat);
        assert_eq!(before, [[10, 5, 5, 0, 100]]);
        let now = [60, 15, 5, 20, 200];
        assert_eq!(shares(before[0], now), [50.0, 10.0, 0.0, 20.0]);
    }

    #[test]
    fn adds_up_interrupts_by_device() {
        let text = "  CPU0 CPU1\n\
            16: 1 2 IR-IO-APIC 16-fasteoi idma64.0, i2c_designware.0\n\
            160: 3 0 IR-PCI-MSIX 0-edge nvme0q0\n\
            161: 0 4 IR-PCI-MSIX 1-edge nvme0q1\n\
            202: 5 5 IR-PCI-MSIX 0-edge iwlwifi:queue_1\n\
            LOC: 7 8 Local timer interrupts\n\
            ERR: 0\n";
        let found = interrupts(text);
        let of = |name: &str, device| found[&(name.to_string(), device)].clone();
        assert_eq!(of("i2c_designware", true), [1, 2]);
        assert_eq!(of("nvme0", true), [3, 4]);
        assert_eq!(of("iwlwifi", true), [5, 5]);
        assert_eq!(of("timer", false), [7, 8]);
        assert_eq!(found.len(), 4);
    }

    #[test]
    fn lists_the_drivers() {
        assert!(inventory().starts_with(r#"{"usb":["#));
    }

    #[test]
    fn reads_this_machine() {
        let readings = Hardware::new().read();
        assert!(readings.starts_with(r#"{"cores":[{"core":"#), "{readings}");
    }
}
