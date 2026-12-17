//! Reads process information from the Linux `/proc` filesystem.

use std::collections::HashMap;
use std::fs;

/// Clock ticks per second used by `/proc/<pid>/stat` (USER_HZ, 100 on Linux).
pub const TICKS_PER_SECOND: u64 = 100;

#[derive(Clone, Default)]
pub struct Process {
    pub pid: u32,
    /// The thread, where one of several is meant; else the same as `pid`.
    pub tid: u32,
    /// Whether this is one thread of a process and not the process.
    pub thread: bool,
    /// Processor time of the children that have ended, in clock ticks.
    pub child_ticks: u64,
    /// Where the stack begins, and where it and the program are now. The
    /// kernel shows the last two only for a process that is dumping core.
    pub stack_start: u64,
    pub stack_pointer: u64,
    pub instruction_pointer: u64,
    /// 0 unless the process is scheduled in real time.
    pub realtime_priority: u32,
    pub ppid: u32,
    /// The effective user, whose rights the process has.
    pub uid: u32,
    pub real_uid: u32,
    pub gid: u32,
    pub real_gid: u32,
    /// The name the kernel keeps, at most 15 characters.
    pub name: String,
    pub threads: u64,
    pub virtual_kib: u64,
    /// Memory that may not be swapped out.
    pub locked_kib: u64,
    pub group_id: u32,
    pub session: u32,
    /// The process group that the terminal is listening to.
    pub foreground_group: i64,
    /// As the kernel counts it; lower runs first.
    pub priority: i32,
    pub processor: u32,
    pub policy: u32,
    /// The kernel's `PF_` flags.
    pub flags: u64,
    /// Page faults that needed no read from the drive, and those that did.
    pub minor_faults: u64,
    pub major_faults: u64,
    /// The size of the program's own code, 0 where it may not be seen.
    pub code_bytes: u64,
    pub state: char,
    /// Priority from -20 (high) to 19 (low).
    pub nice: i32,
    pub tty_nr: u32,
    /// When the process started, in clock ticks after boot.
    pub start_time: u64,
    /// Total CPU time (user + system) in clock ticks.
    pub cpu_ticks: u64,
    /// Total CPU time (user + system) in seconds.
    pub cpu_seconds: u64,
    /// CPU time divided by lifetime, the same definition `ps` uses.
    pub cpu_percent: f64,
    /// Resident memory in KiB (0 for kernel threads and zombies).
    pub rss_kib: u64,
    pub command: String,
    /// The name and the command line byte for byte, for printing them the way
    /// `ps` does. The command line is empty where there is none.
    pub raw_name: Vec<u8>,
    pub raw_command: Vec<u8>,
}

/// The fields we need from `/proc/<pid>/stat`.
struct Stat {
    comm: String,
    state: char,
    ppid: u32,
    group_id: u32,
    session: u32,
    tty_nr: u32,
    foreground_group: i64,
    priority: i32,
    processor: u32,
    policy: u32,
    utime: u64,
    stime: u64,
    nice: i32,
    start_time: u64,
    flags: u64,
    minor_faults: u64,
    major_faults: u64,
    code_bytes: u64,
    child_ticks: u64,
    stack_start: u64,
    stack_pointer: u64,
    instruction_pointer: u64,
    realtime_priority: u32,
}

fn parse_stat(line: &str) -> Option<Stat> {
    // The name is wrapped in parentheses and may itself contain spaces and
    // parentheses, so split at the first '(' and the last ')'.
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    let comm = line.get(open + 1..close)?.to_string();
    let fields: Vec<&str> = line.get(close + 1..)?.split_whitespace().collect();
    // fields[0] is field 3 ("state") in proc(5).
    let number = |i: usize| fields.get(i)?.parse::<u64>().ok();

    Some(Stat {
        comm,
        state: fields.first()?.chars().next()?,
        ppid: number(1)? as u32,
        group_id: number(2)? as u32,
        session: number(3)? as u32,
        tty_nr: number(4)? as u32,
        foreground_group: fields.get(5)?.parse().ok()?,
        priority: fields.get(15)?.parse().ok()?,
        flags: number(6)?,
        minor_faults: number(7)?,
        major_faults: number(9)?,
        code_bytes: number(24)
            .unwrap_or(0)
            .saturating_sub(number(23).unwrap_or(0)),
        // Not there with very old kernels.
        processor: number(36).unwrap_or(0) as u32,
        policy: number(38).unwrap_or(0) as u32,
        child_ticks: number(13).unwrap_or(0) + number(14).unwrap_or(0),
        stack_start: number(25).unwrap_or(0),
        stack_pointer: number(26).unwrap_or(0),
        instruction_pointer: number(27).unwrap_or(0),
        realtime_priority: number(37).unwrap_or(0) as u32,
        utime: number(11)?,
        stime: number(12)?,
        nice: fields.get(16)?.parse().ok()?,
        start_time: number(19)?,
    })
}

/// Returns the value part of a `Key:   value` line.
pub fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
        .map(str::trim)
}

pub fn read_lossy(path: &str) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Process names are chosen by the process, so strip anything that could
/// send escape sequences to the terminal.
pub fn sanitize(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim_end()
        .to_string()
}

pub fn uptime_seconds() -> f64 {
    read_lossy("/proc/uptime")
        .and_then(|s| s.split_whitespace().next()?.parse().ok())
        .unwrap_or(0.0)
}

/// Extra facts about one process, read only when they are shown.
#[derive(Clone, Default)]
pub struct Details {
    pub threads: u64,
    /// The CPU the process last ran on.
    pub core: u32,
    pub nice: i32,
    pub age_seconds: u64,
    pub virtual_kib: u64,
    /// The three parts of the resident memory.
    pub anonymous_kib: u64,
    pub file_kib: u64,
    pub shared_kib: u64,
    pub swap_kib: u64,
    /// Times the process gave up the CPU itself, and times it was preempted.
    pub voluntary_switches: u64,
    pub forced_switches: u64,
    /// `None` if we may not look, which is the case for other users.
    pub open_files: Option<usize>,
}

pub fn read_details(pid: u32) -> Option<Details> {
    let status = read_lossy(&format!("/proc/{pid}/status"))?;
    let number = |key: &str| {
        field(&status, key)
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let stat = read_lossy(&format!("/proc/{pid}/stat"))?;
    // As in `parse_stat`, the first field after the name is field 3.
    let fields: Vec<&str> = stat
        .get(stat.rfind(')')? + 1..)?
        .split_whitespace()
        .collect();
    let start_time: u64 = fields.get(19)?.parse().ok()?;

    Some(Details {
        threads: number("Threads"),
        core: fields.get(36)?.parse().ok()?,
        nice: fields.get(16)?.parse().ok()?,
        age_seconds: (uptime_seconds() as u64).saturating_sub(start_time / TICKS_PER_SECOND),
        virtual_kib: number("VmSize"),
        anonymous_kib: number("RssAnon"),
        file_kib: number("RssFile"),
        shared_kib: number("RssShmem"),
        swap_kib: number("VmSwap"),
        voluntary_switches: number("voluntary_ctxt_switches"),
        forced_switches: number("nonvoluntary_ctxt_switches"),
        open_files: fs::read_dir(format!("/proc/{pid}/fd"))
            .ok()
            .map(|entries| entries.count()),
    })
}

/// Maps user ids to names using `/etc/passwd`.
pub fn user_names() -> HashMap<u32, String> {
    names("/etc/passwd")
}

pub fn group_names() -> HashMap<u32, String> {
    names("/etc/group")
}

/// The names and numbers in a file such as `/etc/passwd`.
fn names(path: &str) -> HashMap<u32, String> {
    read_lossy(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut parts = line.split(':');
            let name = parts.next()?;
            let uid = parts.nth(1)?.parse().ok()?;
            Some((uid, name.to_string()))
        })
        .collect()
}

/// Reads one process. Returns `None` if it exited in the meantime.
pub fn read_process(pid: u32, uptime: f64) -> Option<Process> {
    read_task(&format!("/proc/{pid}"), pid, pid, uptime)
}

/// The threads of a process, each as if it were one, in the order of their
/// numbers.
pub fn read_threads(pid: u32, uptime: f64) -> Vec<Process> {
    let Ok(entries) = fs::read_dir(format!("/proc/{pid}/task")) else {
        return Vec::new();
    };
    // In the order the kernel lists them, the oldest first, as `ps` does. The
    // numbers start again after the highest, so they are not sorted.
    entries
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter_map(|tid| read_task(&format!("/proc/{pid}/task/{tid}"), pid, tid, uptime))
        .map(|thread| Process {
            thread: true,
            ..thread
        })
        .collect()
}

fn read_task(path: &str, pid: u32, tid: u32, uptime: f64) -> Option<Process> {
    let line = fs::read(format!("{path}/stat")).ok()?;
    let stat = parse_stat(&String::from_utf8_lossy(&line))?;
    // The name is between the first '(' and the last ')'.
    let open = line.iter().position(|&b| b == b'(')?;
    let close = line.iter().rposition(|&b| b == b')')?;
    let raw_name = line.get(open + 1..close)?.to_vec();
    let status = read_lossy(&format!("{path}/status"))?;

    // "Uid:" and "Gid:" list real, effective, saved and filesystem ids.
    let ids = |key: &str| -> Option<(u32, u32)> {
        let mut words = field(&status, key)?.split_whitespace();
        Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
    };
    let (real_uid, uid) = ids("Uid")?;
    let (real_gid, gid) = ids("Gid")?;
    let number = |key: &str| {
        field(&status, key)
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };

    let mut raw_command = fs::read(format!("{path}/cmdline")).unwrap_or_default();
    while raw_command.last() == Some(&0) {
        raw_command.pop();
    }
    // Arguments are separated by NUL; a line break would end the row.
    for byte in &mut raw_command {
        if matches!(byte, 0 | b'\n') {
            *byte = b' ';
        }
    }
    let cmdline = sanitize(&String::from_utf8_lossy(&raw_command));
    let command = if cmdline.is_empty() {
        // Kernel threads and zombies have no command line.
        format!("[{}]", sanitize(&stat.comm))
    } else {
        cmdline
    };

    let ticks = stat.utime + stat.stime;
    let lifetime = uptime - stat.start_time as f64 / TICKS_PER_SECOND as f64;
    let cpu_percent = if lifetime > 0.0 {
        ticks as f64 / TICKS_PER_SECOND as f64 / lifetime * 100.0
    } else {
        0.0
    };

    Some(Process {
        pid,
        tid,
        thread: false,
        ppid: stat.ppid,
        uid,
        real_uid,
        gid,
        real_gid,
        name: sanitize(&stat.comm),
        threads: number("Threads"),
        virtual_kib: number("VmSize"),
        locked_kib: number("VmLck"),
        group_id: stat.group_id,
        session: stat.session,
        foreground_group: stat.foreground_group,
        priority: stat.priority,
        processor: stat.processor,
        policy: stat.policy,
        flags: stat.flags,
        child_ticks: stat.child_ticks,
        stack_start: stat.stack_start,
        stack_pointer: stat.stack_pointer,
        instruction_pointer: stat.instruction_pointer,
        realtime_priority: stat.realtime_priority,
        minor_faults: stat.minor_faults,
        major_faults: stat.major_faults,
        code_bytes: stat.code_bytes,
        state: stat.state,
        nice: stat.nice,
        tty_nr: stat.tty_nr,
        start_time: stat.start_time,
        cpu_ticks: ticks,
        cpu_seconds: ticks / TICKS_PER_SECOND,
        cpu_percent,
        rss_kib: number("VmRSS"),
        command,
        raw_name,
        raw_command,
    })
}

/// Reads all processes currently listed in `/proc`.
pub fn read_all() -> std::io::Result<Vec<Process>> {
    let uptime = uptime_seconds();
    let processes = fs::read_dir("/proc")?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| read_process(pid, uptime))
        .collect();
    Ok(processes)
}

/// Turns the device number from `stat` into a name like `pts/0`.
pub fn tty_name(tty_nr: u32) -> String {
    let major = (tty_nr >> 8) & 0xfff;
    let minor = (tty_nr & 0xff) | ((tty_nr >> 12) & 0xfff00);
    match major {
        0 if minor == 0 => "-".to_string(),
        4 if minor < 64 => format!("tty{minor}"),
        4 => format!("ttyS{}", minor - 64),
        136..=143 => format!("pts/{}", (major - 136) * 256 + minor),
        _ => format!("{major}:{minor}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_with_spaces_and_parentheses() {
        let line = "42 (a ) b) R 1 42 42 34816 42 0 0 0 0 0 150 50 0 0 20 0 1 0 900 0 0";
        let stat = parse_stat(line).unwrap();
        assert_eq!(stat.comm, "a ) b");
        assert_eq!(stat.state, 'R');
        assert_eq!((stat.ppid, stat.tty_nr), (1, 34816));
        assert_eq!((stat.utime, stat.stime, stat.start_time), (150, 50, 900));
    }

    #[test]
    fn names_terminals() {
        assert_eq!(tty_name(0), "-");
        assert_eq!(tty_name(34816), "pts/0");
        assert_eq!(tty_name(1025), "tty1");
    }

    #[test]
    fn removes_escape_characters() {
        assert_eq!(sanitize("evil\x1b[2J\n"), "evil [2J");
    }
}
