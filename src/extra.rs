//! The rarer columns of `ps L`, each read from `/proc` only when it is shown.

use std::collections::HashMap;
use std::fs;

use crate::columns::Of;
use crate::process::{field, read_lossy, sanitize, tty_name, Process};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extra {
    /// The autogroup the scheduler puts a session in, and its niceness.
    AutogroupId,
    AutogroupNice,
    Exe,
    /// The first eight bytes of the name.
    ShortName,
    SavedUid,
    SavedUser,
    FilesystemUid,
    FilesystemUser,
    SavedGid,
    SavedGroup,
    FilesystemGid,
    FilesystemGroup,
    MoreGroupIds,
    MoreGroups,
    LoginUid,
    /// What logind knows about the session.
    Session,
    Seat,
    Machine,
    Owner,
    Slice,
    UserUnit,
    Container,
    MemoryLimit,
    OomScore,
    OomAdjustment,
    ProportionalSize,
    UniqueSize,
    ReadBytes,
    ReadCharacters,
    ReadCalls,
    WriteBytes,
    WrittenCharacters,
    WriteCalls,
    CancelledBytes,
    /// A namespace, by the name of its file in `/proc/<pid>/ns`.
    Namespace(&'static str),
    /// Memory that would have to be swapped out, in KiB.
    SwapSize,
    /// The virtual size in bytes.
    VirtualBytes,
    Node,
    /// The processor, or `*` for a process that is not running.
    RunningOn,
    /// The terminal without `tty` or `pts/`.
    ShortTty,
    /// The priority in the other ways there are to count it.
    PriorityFoo,
    PriorityBar,
    PriorityBaz,
    PriorityApi,
}

/// Whether it tells about the process, about a thread of it, or either.
pub fn of(extra: Extra) -> Of {
    use Extra::*;
    match extra {
        Exe | ShortName | MoreGroupIds | MoreGroups | ProportionalSize | UniqueSize | SwapSize
        | VirtualBytes | ShortTty => Of::Process,
        Session | Seat | Machine | Container | OomScore | OomAdjustment | ReadBytes
        | ReadCharacters | ReadCalls | WriteBytes | WrittenCharacters | WriteCalls
        | CancelledBytes | RunningOn | PriorityFoo | PriorityBar | PriorityBaz | PriorityApi => {
            Of::Thread
        }
        _ => Of::Either,
    }
}

/// Whether the value is a name that ends in `+` where it does not fit.
pub fn is_name(extra: Extra) -> bool {
    use Extra::*;
    matches!(
        extra,
        SavedUser | FilesystemUser | SavedGroup | FilesystemGroup
    )
}

/// Whether the value is text that is cut to its column.
pub fn is_text(extra: Extra) -> bool {
    use Extra::*;
    matches!(
        extra,
        Exe | ShortName | MoreGroupIds | MoreGroups | Session | Seat | Machine | Slice | Container
    )
}

/// The names that numbers stand for, where they are wanted.
pub struct Names<'a> {
    pub user: &'a dyn Fn(u32) -> String,
    pub group: &'a dyn Fn(u32) -> String,
}

fn file(p: &Process, name: &str) -> Option<String> {
    let path = if p.thread {
        format!("/proc/{}/task/{}/{name}", p.pid, p.tid)
    } else {
        format!("/proc/{}/{name}", p.pid)
    };
    read_lossy(&path)
}

fn link(p: &Process, name: &str) -> Option<String> {
    let target = fs::read_link(format!("/proc/{}/{name}", p.tid)).ok()?;
    Some(sanitize(&target.to_string_lossy()))
}

/// The `n`th number after `key` in the status file.
fn status(p: &Process, key: &str, n: usize) -> Option<u32> {
    let text = file(p, "status")?;
    field(&text, key)?.split_whitespace().nth(n)?.parse().ok()
}

fn amount(p: &Process, name: &str, key: &str) -> u64 {
    file(p, name)
        .and_then(|text| field(&text, key)?.split_whitespace().next()?.parse().ok())
        .unwrap_or(0)
}

fn control_group(p: &Process) -> String {
    let text = file(p, "cgroup").unwrap_or_default();
    let line = text.lines().next().unwrap_or_default();
    line.splitn(3, ':').nth(2).unwrap_or_default().to_string()
}

/// The part of a name between a beginning and an end.
fn between<'a>(part: &'a str, start: &str, end: &str) -> Option<&'a str> {
    part.strip_prefix(start)?.strip_suffix(end)
}

fn session(group: &str) -> Option<&str> {
    group
        .split('/')
        .find_map(|part| between(part, "session-", ".scope"))
}

/// The deepest slice above the unit, `-.slice` for the root.
fn slice(group: &str) -> &str {
    group
        .split('/')
        .filter(|part| !part.is_empty())
        .take_while(|part| part.ends_with(".slice"))
        .last()
        .unwrap_or("-.slice")
}

/// The unit that the user's own systemd runs the process in.
fn user_unit(group: &str) -> Option<&str> {
    let mut parts = group.split('/');
    parts.find(|part| between(part, "user@", ".service").is_some())?;
    parts.find(|part| !part.ends_with(".slice"))
}

fn owner(group: &str) -> Option<&str> {
    group
        .split('/')
        .find_map(|part| between(part, "user-", ".slice"))
}

fn container(group: &str) -> Option<&str> {
    let mut parts = group.split('/');
    parts.find_map(|part| match part {
        "lxc" => None,
        part => part.strip_prefix("lxc.payload."),
    })
}

/// The seat logind gave the session.
fn seat(session: &str) -> Option<String> {
    let text = read_lossy(&format!("/run/systemd/sessions/{session}"))?;
    let seat = text.lines().find_map(|line| line.strip_prefix("SEAT="))?;
    Some(sanitize(seat))
}

fn machine(group: &str) -> Option<String> {
    let mut parts = group.split('/');
    parts.find(|part| *part == "machine.slice")?;
    let unit = parts.next()?;
    let name = fs::read_link(format!("/run/systemd/machines/unit:{unit}")).ok()?;
    Some(sanitize(&name.to_string_lossy()))
}

/// The ids of the groups a process is in besides its own.
fn more_groups(p: &Process) -> Vec<u32> {
    let text = file(p, "status").unwrap_or_default();
    let ids = field(&text, "Groups").unwrap_or_default();
    ids.split_whitespace()
        .filter_map(|id| id.parse().ok())
        .collect()
}

fn autogroup(p: &Process) -> Option<(String, String)> {
    // Such as "/autogroup-272 nice 0".
    let text = file(p, "autogroup")?;
    let mut words = text.strip_prefix("/autogroup-")?.split_whitespace();
    let id = words.next()?.to_string();
    Some((id, words.nth(1)?.to_string()))
}

/// The number of the memory node the processor belongs to.
fn node(processor: u32) -> u32 {
    let entries = fs::read_dir(format!("/sys/devices/system/cpu/cpu{processor}"));
    entries
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let name = entry.ok()?.file_name();
            name.to_str()?.strip_prefix("node")?.parse().ok()
        })
        .next()
        .unwrap_or(0)
}

/// What the column shows for `p`.
pub fn value(extra: Extra, p: &Process, names: &Names) -> String {
    use Extra::*;
    let dash = || "-".to_string();
    let or_dash = |text: Option<String>| text.filter(|t| !t.is_empty()).unwrap_or_else(dash);
    let id = |key: &str, n: usize| status(p, key, n);
    let number = |id: Option<u32>| or_dash(id.map(|id| id.to_string()));
    let user = |id: Option<u32>| or_dash(id.map(|id| (names.user)(id)));
    let group = |id: Option<u32>| or_dash(id.map(|id| (names.group)(id)));
    let kib = |key: &str| amount(p, "status", key);
    let shared = |key: &str| amount(p, "smaps_rollup", key);
    let io = |key: &str| amount(p, "io", key).to_string();
    let cgroup = || control_group(p);
    match extra {
        AutogroupId => autogroup(p).map_or("-1".to_string(), |a| a.0),
        AutogroupNice => autogroup(p).map_or("0".to_string(), |a| a.1),
        Exe => or_dash(link(p, "exe")),
        ShortName => {
            let end = p.raw_name.len().min(8);
            sanitize(&String::from_utf8_lossy(&p.raw_name[..end]))
        }
        SavedUid => number(id("Uid", 2)),
        SavedUser => user(id("Uid", 2)),
        FilesystemUid => number(id("Uid", 3)),
        FilesystemUser => user(id("Uid", 3)),
        SavedGid => number(id("Gid", 2)),
        SavedGroup => group(id("Gid", 2)),
        FilesystemGid => number(id("Gid", 3)),
        FilesystemGroup => group(id("Gid", 3)),
        MoreGroupIds => {
            let ids: Vec<String> = more_groups(p).iter().map(u32::to_string).collect();
            or_dash(Some(ids.join(",")))
        }
        MoreGroups => {
            let found: Vec<String> = more_groups(p)
                .into_iter()
                .map(|id| (names.group)(id))
                .collect();
            or_dash(Some(found.join(",")))
        }
        // All bits set stands for nobody having logged in.
        LoginUid => number(
            file(p, "loginuid")
                .and_then(|text| text.trim().parse().ok())
                .filter(|&id| id != u32::MAX),
        ),
        Session => or_dash(session(&cgroup()).map(str::to_string)),
        Seat => or_dash(session(&cgroup()).and_then(seat)),
        Machine => or_dash(machine(&cgroup())),
        Owner => or_dash(owner(&cgroup()).map(str::to_string)),
        Slice => slice(&cgroup()).to_string(),
        UserUnit => or_dash(user_unit(&cgroup()).map(str::to_string)),
        Container => or_dash(container(&cgroup()).map(str::to_string)),
        MemoryLimit => {
            let limits = file(p, "limits").unwrap_or_default();
            let line = limits
                .lines()
                .find_map(|l| l.strip_prefix("Max resident set"));
            let bytes = line.and_then(|l| l.split_whitespace().next()?.parse::<u64>().ok());
            // What `ps` writes where there is no limit.
            bytes.map_or("xx".to_string(), |b| (b >> 10).to_string())
        }
        OomScore => file(p, "oom_score").map_or_else(dash, |t| t.trim().to_string()),
        OomAdjustment => file(p, "oom_score_adj").map_or_else(dash, |t| t.trim().to_string()),
        ProportionalSize => shared("Pss").to_string(),
        UniqueSize => (shared("Private_Clean") + shared("Private_Dirty")).to_string(),
        ReadBytes => io("read_bytes"),
        ReadCharacters => io("rchar"),
        ReadCalls => io("syscr"),
        WriteBytes => io("write_bytes"),
        WrittenCharacters => io("wchar"),
        WriteCalls => io("syscw"),
        CancelledBytes => io("cancelled_write_bytes"),
        Namespace(name) => {
            // Such as "net:[4026531833]".
            let target = link(p, &format!("ns/{name}"));
            let number = target.and_then(|t| {
                let start = t.find('[')?;
                Some(t[start + 1..].trim_end_matches(']').to_string())
            });
            or_dash(number)
        }
        SwapSize => (kib("VmData") + kib("VmStk")).to_string(),
        VirtualBytes => (p.virtual_kib * 1024).to_string(),
        Node => node(p.processor).to_string(),
        RunningOn if p.state == 'R' => p.processor.to_string(),
        RunningOn => "*".to_string(),
        ShortTty => {
            let name = tty_name(p.tty_nr);
            let short = name
                .strip_prefix("tty")
                .or_else(|| name.strip_prefix("pts/"));
            match p.tty_nr {
                0 => "?".to_string(),
                _ => short.unwrap_or(&name).to_string(),
            }
        }
        PriorityFoo => (p.priority - 20).to_string(),
        PriorityBar => (p.priority + 1).to_string(),
        PriorityBaz => (p.priority + 100).to_string(),
        PriorityApi => (-1 - p.priority).to_string(),
    }
}

/// The columns by name, for sorting: a number where the value is one.
pub fn number(extra: Extra, p: &Process) -> Option<i64> {
    let none = HashMap::<u32, String>::new();
    let plain = |id: u32| none.get(&id).cloned().unwrap_or_else(|| id.to_string());
    let names = Names {
        user: &plain,
        group: &plain,
    };
    value(extra, p, &names).parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_parts_of_a_control_group() {
        let own = "/user.slice/user-1000.slice/user@1000.service/app.slice/x.service";
        assert_eq!(slice(own), "user-1000.slice");
        assert_eq!(user_unit(own), Some("x.service"));
        assert_eq!(owner(own), Some("1000"));
        assert_eq!(session(own), None);

        let login = "/user.slice/user-1000.slice/session-3.scope";
        assert_eq!(session(login), Some("3"));
        assert_eq!(user_unit(login), None);

        assert_eq!(slice("/init.scope"), "-.slice");
        assert_eq!(slice(""), "-.slice");
        assert_eq!(container("/lxc.payload.web/init.scope"), Some("web"));
    }

    #[test]
    fn reads_what_it_can_of_this_process() {
        let me = std::process::id();
        let p = Process {
            pid: me,
            tid: me,
            raw_name: b"neops-tests-long".to_vec(),
            ..Process::default()
        };
        let name = |id: u32| format!("name{id}");
        let names = Names {
            user: &name,
            group: &name,
        };
        let shown = |extra| value(extra, &p, &names);
        assert_eq!(shown(Extra::ShortName), "neops-te");
        assert!(shown(Extra::Exe).contains("neops"));
        assert!(shown(Extra::FilesystemUser).starts_with("name"));
        assert!(shown(Extra::Namespace("pid")).parse::<u64>().is_ok());
        assert_eq!(shown(Extra::RunningOn), "*");
    }
}
