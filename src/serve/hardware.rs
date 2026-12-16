//! What the machine itself is doing: clocks, temperatures, devices and the
//! kernel's own counters. Everything is read from `/proc` and `/sys`.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Instant;

use super::json;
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
    taken: Instant,
    latest: String,
}

impl Hardware {
    pub fn new() -> Self {
        Hardware {
            counters: HashMap::new(),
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
            json::number(grown as f64 / elapsed)
        };

        let (temperatures, fans) = sensors();
        // Temperatures of the cores by the number the kernel gives each.
        let core_temperature: HashMap<u64, f64> = temperatures
            .iter()
            .filter_map(|s| Some((s.label.strip_prefix("Core ")?.parse().ok()?, s.celsius)))
            .collect();
        let mut cores = Vec::new();
        for i in 0.. {
            let base = format!("/sys/devices/system/cpu/cpu{i}");
            if !Path::new(&base).exists() {
                break;
            }
            let core = number(&format!("{base}/topology/core_id")).unwrap_or(i);
            let mhz = |name| number(&format!("{base}/cpufreq/{name}")).unwrap_or(0) / 1000;
            cores.push(json::object(&[
                ("core", core.to_string()),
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
                    ("received", rate(format!("rx {name}"), received)),
                    ("sent", rate(format!("tx {name}"), sent)),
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
                    ("read", rate(format!("read {name}"), read)),
                    ("written", rate(format!("written {name}"), written)),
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
                Some(json::object(&[
                    ("percent", percent.to_string()),
                    ("status", json::string(&status)),
                ]))
            });

        let stat = read_lossy("/proc/stat").unwrap_or_default();
        let pressure = |resource: &str| {
            let text = read_lossy(&format!("/proc/pressure/{resource}")).unwrap_or_default();
            json::number(system::parse_pressure(&text).unwrap_or(0.0))
        };
        let kernel = json::object(&[
            ("switches", rate("ctxt".into(), counter(&stat, "ctxt"))),
            ("interrupts", rate("intr".into(), counter(&stat, "intr"))),
            (
                "forks",
                rate("processes".into(), counter(&stat, "processes")),
            ),
            ("running", counter(&stat, "procs_running").to_string()),
            ("blocked", counter(&stat, "procs_blocked").to_string()),
            ("pressureCpu", pressure("cpu")),
            ("pressureMemory", pressure("memory")),
            ("pressureIo", pressure("io")),
        ]);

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
    fn reads_this_machine() {
        let readings = Hardware::new().read();
        assert!(readings.starts_with(r#"{"cores":[{"core":"#), "{readings}");
    }
}
