//! What a process is allowed to do, how it is fenced in and how close it is
//! to its limits.

use std::collections::HashMap;
use std::fs;

use super::inspect::comm;
use super::{anon, json};
use crate::process::{self, field, read_lossy, sanitize, TICKS_PER_SECOND};

/// The special rights in the order of their bits, from `capabilities(7)`.
const CAPABILITIES: [(&str, &str); 41] = [
    ("CHOWN", "change the owner of any file"),
    (
        "DAC_OVERRIDE",
        "read and write any file, whatever its permissions",
    ),
    ("DAC_READ_SEARCH", "read any file and list any folder"),
    ("FOWNER", "change the permissions of any file"),
    ("FSETID", "keep set-ID bits on files it changes"),
    ("KILL", "signal any process"),
    ("SETGID", "become any group"),
    ("SETUID", "become any user"),
    ("SETPCAP", "hand on or drop special rights"),
    ("LINUX_IMMUTABLE", "make files unchangeable, or undo that"),
    ("NET_BIND_SERVICE", "listen on ports below 1024"),
    ("NET_BROADCAST", "send broadcasts"),
    ("NET_ADMIN", "configure the network and firewall"),
    ("NET_RAW", "send and capture raw packets"),
    ("IPC_LOCK", "keep memory from being swapped out"),
    ("IPC_OWNER", "use the shared memory of other programs"),
    ("SYS_MODULE", "load drivers into the kernel"),
    ("SYS_RAWIO", "talk to hardware and memory directly"),
    ("SYS_CHROOT", "change what it sees as the root folder"),
    ("SYS_PTRACE", "look into and control other processes"),
    ("SYS_PACCT", "switch process accounting"),
    (
        "SYS_ADMIN",
        "many administration tasks such as mounting; nearly everything",
    ),
    ("SYS_BOOT", "restart the computer"),
    ("SYS_NICE", "raise priorities"),
    ("SYS_RESOURCE", "exceed resource limits"),
    ("SYS_TIME", "set the clock"),
    ("SYS_TTY_CONFIG", "configure terminals"),
    ("MKNOD", "create device files"),
    ("LEASE", "be told when others open its files"),
    ("AUDIT_WRITE", "write to the audit log"),
    ("AUDIT_CONTROL", "configure auditing"),
    ("SETFCAP", "give programs special rights"),
    ("MAC_OVERRIDE", "override security policies"),
    ("MAC_ADMIN", "configure security policies"),
    ("SYSLOG", "read the kernel's log"),
    ("WAKE_ALARM", "wake the computer"),
    ("BLOCK_SUSPEND", "keep the computer from sleeping"),
    ("AUDIT_READ", "read the audit log"),
    ("PERFMON", "measure the performance of anything"),
    ("BPF", "load small programs into the kernel"),
    ("CHECKPOINT_RESTORE", "save and recreate processes"),
];

/// The kinds of namespaces and what a process has for itself with each.
const NAMESPACES: [(&str, &str); 7] = [
    ("mnt", "files"),
    ("pid", "processes"),
    ("net", "network"),
    ("user", "users"),
    ("ipc", "shared memory"),
    ("uts", "host name"),
    ("cgroup", "control groups"),
];

/// Variables of the environment that are longer are cut off.
const VALUE: usize = 4096;
const VARIABLES: usize = 300;

/// The names of the rights in a mask, with what each allows.
fn capabilities(mask: u64) -> Vec<(&'static str, &'static str)> {
    CAPABILITIES
        .iter()
        .enumerate()
        .filter(|(bit, _)| mask & (1 << bit) != 0)
        .map(|(_, c)| *c)
        .collect()
}

/// The soft and hard value of a line of `/proc/<pid>/limits`; `None` stands
/// for no limit.
fn limit(limits: &str, name: &str) -> (Option<u64>, Option<u64>) {
    let mut words = limits
        .lines()
        .find_map(|l| l.strip_prefix(name))
        .unwrap_or_default()
        .split_whitespace()
        .map(|w| w.parse().ok());
    (words.next().flatten(), words.next().flatten())
}

fn group_names() -> HashMap<u32, String> {
    read_lossy("/etc/group")
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut parts = line.split(':');
            let name = parts.next()?;
            let gid = parts.nth(1)?.parse().ok()?;
            Some((gid, sanitize(name)))
        })
        .collect()
}

/// The environment's names and values. `None` if we may not look.
fn environment(pid: u32) -> Option<Vec<(String, String)>> {
    let bytes = fs::read(format!("/proc/{pid}/environ")).ok()?;
    Some(
        bytes
            .split(|&b| b == 0)
            .filter(|entry| !entry.is_empty())
            .map(|entry| {
                let text = String::from_utf8_lossy(entry);
                let (name, value) = text.split_once('=').unwrap_or((&text, ""));
                (sanitize(name), value.to_string())
            })
            .collect(),
    )
}

/// The value of one variable, for when the user asks to see it.
pub fn variable(pid: u32, name: &str) -> String {
    // Values often are passwords and keys: not even read.
    if anon::active() {
        return json::object(&[("value", json::string("hidden in anonymous mode"))]);
    }
    let found = environment(pid)
        .into_iter()
        .flatten()
        .find(|entry| entry.0 == name);
    match found {
        Some((_, value)) => {
            let value: String = sanitize(&value).chars().take(VALUE).collect();
            json::object(&[("value", json::string(&value))])
        }
        None => "{}".to_string(),
    }
}

/// Threads of all processes of a user, which is what their limit counts.
fn threads_of(uid: u32) -> u64 {
    let Ok(entries) = fs::read_dir("/proc") else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let status = read_lossy(&format!("/proc/{pid}/status"))?;
            let real: u32 = field(&status, "Uid")?
                .split_whitespace()
                .next()?
                .parse()
                .ok()?;
            (real == uid).then(|| field(&status, "Threads")?.parse::<u64>().ok())?
        })
        .sum()
}

/// A line of the summary; `warn` for what deserves a second look.
fn line(level: &str, text: String) -> String {
    json::list([json::string(level), json::string(&text)])
}

fn optional(value: Option<u64>) -> String {
    value.map_or("null".to_string(), |v| v.to_string())
}

fn limit_row(name: &str, used: u64, limits: (Option<u64>, Option<u64>), unit: &str) -> String {
    json::list([
        json::string(name),
        used.to_string(),
        optional(limits.0),
        optional(limits.1),
        json::string(unit),
    ])
}

pub fn read(pid: u32) -> String {
    let Some(status) = read_lossy(&format!("/proc/{pid}/status")) else {
        return "{}".to_string();
    };
    let text = |key: &str| field(&status, key).unwrap_or_default().to_string();
    let numbers = |key: &str| -> Vec<u32> {
        text(key)
            .split_whitespace()
            .filter_map(|w| w.parse().ok())
            .collect()
    };
    let kib = |key: &str| {
        text(key)
            .split_whitespace()
            .next()
            .and_then(|w| w.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let mask = |key: &str| u64::from_str_radix(&text(key), 16).unwrap_or(0);
    let users = process::user_names();
    let groups = group_names();
    let user = |uid: u32| users.get(&uid).cloned().unwrap_or(uid.to_string());
    let group = |gid: u32| groups.get(&gid).cloned().unwrap_or(gid.to_string());

    let (uids, gids) = (numbers("Uid"), numbers("Gid"));
    let real = uids.first().copied().unwrap_or(0);
    let effective = uids.get(1).copied().unwrap_or(real);
    let rights = capabilities(mask("CapEff"));
    let no_new = text("NoNewPrivs") == "1";
    let filters: u64 = text("Seccomp_filters").parse().unwrap_or(0);
    let seccomp = match text("Seccomp").as_str() {
        "1" => Some("only reading, writing and ending are allowed".to_string()),
        "2" => Some(format!("{} filters on kernel calls", filters.max(1))),
        _ => None,
    };
    let profile = read_lossy(&format!("/proc/{pid}/attr/current"))
        .map(|p| sanitize(p.trim_end_matches('\0').trim()))
        .filter(|p| !p.is_empty() && p != "unconfined");
    // Compared with neops itself, which runs outside any sandbox.
    // For a process we may not look into, the link can be empty.
    let namespace = |who: &str, kind: &str| {
        fs::read_link(format!("/proc/{who}/ns/{kind}"))
            .ok()
            .filter(|link| !link.as_os_str().is_empty())
    };
    let apart: Vec<&str> = NAMESPACES
        .iter()
        .filter(|(kind, _)| {
            let theirs = namespace(&pid.to_string(), kind);
            theirs.is_some() && theirs != namespace("self", kind)
        })
        .map(|(_, what)| *what)
        .collect();
    let namespaces_visible = namespace(&pid.to_string(), "mnt").is_some();
    let tracer: u32 = text("TracerPid").parse().unwrap_or(0);

    let mut summary = Vec::new();
    summary.push(if effective == 0 {
        line("warn", "Runs as root.".to_string())
    } else {
        line("ok", format!("Runs as {}.", user(effective)))
    });
    if real != effective {
        let text = format!(
            "Started by {}, but acts as {}: its program file grants that.",
            user(real),
            user(effective)
        );
        summary.push(line("warn", text));
    }
    summary.push(if rights.is_empty() {
        line("ok", "Has no special rights.".to_string())
    } else if rights.len() == CAPABILITIES.len() {
        line(
            "warn",
            "Has every special right: it may do anything.".to_string(),
        )
    } else {
        line("warn", format!("Has {} special rights.", rights.len()))
    });
    let mut fences = Vec::new();
    if seccomp.is_some() {
        fences.push("its kernel calls are filtered".to_string());
    }
    if !apart.is_empty() {
        fences.push(format!("it has its own view of {}", apart.join(", ")));
    }
    if let Some(profile) = &profile {
        fences.push(format!("the security profile {profile} applies"));
    }
    summary.push(if !fences.is_empty() {
        line("ok", format!("Fenced in: {}.", fences.join("; ")))
    } else if namespaces_visible {
        line("note", "Not fenced in by a sandbox.".to_string())
    } else {
        let text = "Whether it is fenced off from the rest of the system is hidden from you.";
        line("note", text.to_string())
    });
    summary.push(if no_new {
        line("ok", "Can never gain more rights than it has.".to_string())
    } else {
        line(
            "note",
            "Could gain rights by starting a program such as sudo.".to_string(),
        )
    });
    if tracer != 0 {
        let text = format!("Watched by a debugger: {} ({tracer}).", comm(tracer));
        summary.push(line("warn", text));
    }

    let limits = read_lossy(&format!("/proc/{pid}/limits")).unwrap_or_default();
    let mut rows = Vec::new();
    if let Ok(open) = fs::read_dir(format!("/proc/{pid}/fd")) {
        let open = open.count() as u64;
        rows.push(limit_row(
            "open files",
            open,
            limit(&limits, "Max open files"),
            "",
        ));
    }
    let stat = read_lossy(&format!("/proc/{pid}/stat")).unwrap_or_default();
    let fields: Vec<&str> = stat
        .rfind(')')
        .map(|end| stat[end + 1..].split_whitespace().collect())
        .unwrap_or_default();
    let number = |at: usize| {
        fields
            .get(at)
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0)
    };
    let cpu_seconds = (number(11) + number(12)) as u64 / TICKS_PER_SECOND;
    let bytes = |key: &str| kib(key) * 1024;
    for (name, used, label, unit) in [
        (
            "threads of this user",
            threads_of(real),
            "Max processes",
            "",
        ),
        ("main stack", bytes("VmStk"), "Max stack size", "bytes"),
        (
            "address space",
            bytes("VmSize"),
            "Max address space",
            "bytes",
        ),
        (
            "locked memory",
            bytes("VmLck"),
            "Max locked memory",
            "bytes",
        ),
        ("processor time", cpu_seconds, "Max cpu time", "seconds"),
    ] {
        rows.push(limit_row(name, used, limit(&limits, label), unit));
    }
    // What the control group, such as a service or container, is held to.
    let cgroup = read_lossy(&format!("/proc/{pid}/cgroup"))
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("0::").map(sanitize)))
        .unwrap_or_default();
    let of_group = |file: &str| read_lossy(&format!("/sys/fs/cgroup{cgroup}/{file}"));
    for (name, current, max, unit) in [
        (
            "memory of its group",
            "memory.current",
            "memory.max",
            "bytes",
        ),
        ("tasks of its group", "pids.current", "pids.max", ""),
    ] {
        let value = |file| of_group(file).and_then(|v| v.trim().parse::<u64>().ok());
        if let Some(used) = value(current) {
            rows.push(limit_row(name, used, (value(max), None), unit));
        }
    }
    let quota = of_group("cpu.max").and_then(|t| {
        let mut words = t.split_whitespace();
        let quota: f64 = words.next()?.parse().ok()?;
        let period: f64 = words.next()?.parse().ok()?;
        Some(format!("{:.1} processors at most", quota / period.max(1.0)))
    });

    let fact = |name: &str, value: String| json::list([json::string(name), json::string(&value)]);
    let policy = match number(38) {
        0 => "normal",
        1 => "real time, first come first served",
        2 => "real time, taking turns",
        3 => "batch",
        5 => "only when nothing else runs",
        6 => "deadline",
        _ => "other",
    };
    let supplementary: Vec<String> = numbers("Groups").into_iter().map(group).collect();
    let read = |file: &str| {
        read_lossy(&format!("/proc/{pid}/{file}"))
            .map_or_else(|| "?".to_string(), |v| v.trim().to_string())
    };
    let mut facts = vec![
        fact("user", user(effective)),
        fact("group", group(gids.get(1).copied().unwrap_or_default())),
        fact("further groups", supplementary.join(", ")),
        fact("niceness", number(16).to_string()),
        fact("scheduling", policy.to_string()),
        fact(
            "may run on",
            format!("processors {}", text("Cpus_allowed_list")),
        ),
        fact(
            "if memory runs out",
            format!(
                "score {} (higher is ended first), adjusted by {}",
                read("oom_score"),
                read("oom_score_adj")
            ),
        ),
        fact("control group", cgroup.clone()),
    ];
    if let Some(quota) = quota {
        facts.push(fact("processor quota", quota));
    }
    facts.push(fact(
        "kernel call filter",
        seccomp.unwrap_or_else(|| "none".to_string()),
    ));
    facts.push(fact(
        "security profile",
        profile.unwrap_or_else(|| "none".to_string()),
    ));
    facts.push(fact(
        "own view of",
        match (namespaces_visible, apart.is_empty()) {
            (false, _) => "not visible".to_string(),
            (true, true) => "nothing".to_string(),
            (true, false) => apart.join(", "),
        },
    ));

    let rights = json::list(
        rights
            .iter()
            .map(|(name, what)| json::list([json::string(name), json::string(what)])),
    );
    // Only the names: values often hold passwords and keys.
    let variables = environment(pid);
    let open = variables.is_some();
    let mut names: Vec<String> = variables.into_iter().flatten().map(|v| v.0).collect();
    names.sort();
    names.dedup();
    let names = json::list(names.iter().take(VARIABLES).map(|n| json::string(n)));
    json::object(&[
        ("summary", json::list(summary)),
        ("rights", rights),
        ("facts", json::list(facts)),
        ("limits", json::list(rows)),
        ("environmentOpen", open.to_string()),
        ("environment", names),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_rights() {
        let found = capabilities((1 << 10) | (1 << 21));
        let names: Vec<&str> = found.iter().map(|c| c.0).collect();
        assert_eq!(names, ["NET_BIND_SERVICE", "SYS_ADMIN"]);
        assert_eq!(capabilities(u64::MAX).len(), 41);
    }

    #[test]
    fn reads_limits() {
        let text = "Limit  Soft Limit  Hard Limit  Units\n\
                    Max open files            1024                 4096       files\n\
                    Max cpu time              unlimited            unlimited  seconds\n";
        assert_eq!(limit(text, "Max open files"), (Some(1024), Some(4096)));
        assert_eq!(limit(text, "Max cpu time"), (None, None));
        assert_eq!(limit(text, "Max stack size"), (None, None));
    }

    /// What cannot be seen is not claimed either way.
    #[test]
    fn says_when_the_sandbox_is_hidden() {
        let seen = fs::read_link("/proc/1/ns/mnt").is_ok_and(|l| !l.as_os_str().is_empty());
        if !seen {
            let found = read(1);
            // In a container, the filter on kernel calls may still be seen and
            // is then named; otherwise it is said that nothing can be told.
            assert!(
                found.contains("is hidden from you") || found.contains("Fenced in:"),
                "{found}"
            );
            assert!(!found.contains("its own view of"), "{found}");
        }
    }

    #[test]
    fn keeps_values_back_until_asked() {
        std::env::var("PATH").unwrap();
        let all = read(std::process::id());
        assert!(all.contains("\"PATH\""));
        assert!(!all.contains(&std::env::var("PATH").unwrap()));
        assert!(variable(std::process::id(), "PATH").contains("/bin"));
        assert_eq!(variable(std::process::id(), "NEOPS_NOT_SET"), "{}");
    }
}
