//! The columns of `ps`: their names, how wide they are and what they hold.

use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::extra::{self, Extra};
use crate::process::{self, read_lossy, sanitize, tty_name, Process, TICKS_PER_SECOND as HZ};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Pid,
    /// A thread of the process.
    Tid,
    Flags,
    /// The priority as `ps -l` counts it.
    Opri,
    /// The priority as the kernel counts it.
    Priority,
    Addr,
    Sz,
    /// The process group the terminal listens to.
    Tpgid,
    MajorFaults,
    MinorFaults,
    Trs,
    Drs,
    /// The security label.
    Label,
    Ppid,
    User,
    Ruser,
    Uid,
    Ruid,
    Group,
    Rgroup,
    Gid,
    Rgid,
    Comm,
    Args,
    Cpu,
    /// `%cpu` as a whole number.
    C,
    Mem,
    Rss,
    Vsz,
    Stat,
    State,
    Tty,
    Time,
    BsdTime,
    Etime,
    Etimes,
    Start,
    StartTime,
    BsdStart,
    Lstart,
    Nice,
    Pri,
    Nlwp,
    Psr,
    Wchan,
    Pgid,
    Sid,
    Unit,
    Cgroup,
    /// The scheduling class, by name and by number.
    Class,
    Sched,
    Rtprio,
    /// The signals waiting, held back, passed over and handled.
    Pending,
    Blocked,
    Ignored,
    Caught,
    StackStart,
    StackPointer,
    InstructionPointer,
    /// `TMOUT` and `ALARM`, which Linux has no values for.
    Unused,
    /// `%CPU` in tenths, and with three decimals without and with what ended
    /// children used.
    /// Processor time in seconds.
    Times,
    CpuTenths,
    CpuFine,
    CpuFineAll,
    /// Another of the rarer columns.
    Extra(Extra),
}

/// The columns that hold a set of signals.
pub fn is_signals(key: Key) -> bool {
    matches!(
        key,
        Key::Pending | Key::Blocked | Key::Ignored | Key::Caught
    )
}

/// The names `-o` knows, with their headers, for `L`.
pub fn names() -> Vec<(&'static str, &'static str)> {
    let mut names: Vec<_> = SPECS.iter().map(|spec| (spec.0, spec.1)).collect();
    names.sort_unstable();
    names
}

/// A column by one of its names, with the header and width `ps` gives it.
struct Spec(&'static str, &'static str, usize, bool, Key);

const LEFT: bool = false;
const RIGHT: bool = true;

const SPECS: &[Spec] = &[
    Spec("pid", "PID", 7, RIGHT, Key::Pid),
    Spec("ppid", "PPID", 7, RIGHT, Key::Ppid),
    Spec("user", "USER", 8, LEFT, Key::User),
    Spec("euser", "EUSER", 8, LEFT, Key::User),
    Spec("uname", "USER", 8, LEFT, Key::User),
    Spec("ruser", "RUSER", 8, LEFT, Key::Ruser),
    Spec("uid", "UID", 5, RIGHT, Key::Uid),
    Spec("euid", "EUID", 5, RIGHT, Key::Uid),
    Spec("ruid", "RUID", 5, RIGHT, Key::Ruid),
    Spec("group", "GROUP", 8, LEFT, Key::Group),
    Spec("egroup", "EGROUP", 8, LEFT, Key::Group),
    Spec("rgroup", "RGROUP", 8, LEFT, Key::Rgroup),
    Spec("gid", "GID", 5, RIGHT, Key::Gid),
    Spec("egid", "EGID", 5, RIGHT, Key::Gid),
    Spec("rgid", "RGID", 5, RIGHT, Key::Rgid),
    Spec("comm", "COMMAND", 15, LEFT, Key::Comm),
    Spec("ucomm", "COMMAND", 15, LEFT, Key::Comm),
    Spec("ucmd", "CMD", 15, LEFT, Key::Comm),
    Spec("args", "COMMAND", 27, LEFT, Key::Args),
    Spec("command", "COMMAND", 27, LEFT, Key::Args),
    Spec("cmd", "CMD", 27, LEFT, Key::Args),
    Spec("%cpu", "%CPU", 4, RIGHT, Key::Cpu),
    Spec("pcpu", "%CPU", 4, RIGHT, Key::Cpu),
    Spec("c", "C", 2, RIGHT, Key::C),
    Spec("%mem", "%MEM", 4, RIGHT, Key::Mem),
    Spec("pmem", "%MEM", 4, RIGHT, Key::Mem),
    Spec("rss", "RSS", 5, RIGHT, Key::Rss),
    Spec("rssize", "RSS", 5, RIGHT, Key::Rss),
    Spec("rsz", "RSZ", 5, RIGHT, Key::Rss),
    Spec("vsz", "VSZ", 6, RIGHT, Key::Vsz),
    Spec("vsize", "VSZ", 6, RIGHT, Key::Vsz),
    Spec("stat", "STAT", 4, LEFT, Key::Stat),
    Spec("state", "S", 1, LEFT, Key::State),
    Spec("s", "S", 1, LEFT, Key::State),
    Spec("tty", "TT", 8, LEFT, Key::Tty),
    Spec("tt", "TT", 8, LEFT, Key::Tty),
    Spec("tname", "TTY", 8, LEFT, Key::Tty),
    Spec("time", "TIME", 8, RIGHT, Key::Time),
    Spec("cputime", "TIME", 8, RIGHT, Key::Time),
    Spec("bsdtime", "TIME", 6, RIGHT, Key::BsdTime),
    Spec("etime", "ELAPSED", 11, RIGHT, Key::Etime),
    Spec("etimes", "ELAPSED", 7, RIGHT, Key::Etimes),
    Spec("start", "STARTED", 8, RIGHT, Key::Start),
    Spec("start_time", "START", 5, RIGHT, Key::StartTime),
    Spec("stime", "STIME", 5, RIGHT, Key::StartTime),
    Spec("bsdstart", "START", 6, RIGHT, Key::BsdStart),
    Spec("lstart", "STARTED", 24, RIGHT, Key::Lstart),
    Spec("ni", "NI", 3, RIGHT, Key::Nice),
    Spec("nice", "NI", 3, RIGHT, Key::Nice),
    Spec("pri", "PRI", 3, RIGHT, Key::Pri),
    Spec("nlwp", "NLWP", 4, RIGHT, Key::Nlwp),
    Spec("thcount", "THCNT", 5, RIGHT, Key::Nlwp),
    // Without the thread options a process is its first thread.
    Spec("lwp", "LWP", 7, RIGHT, Key::Tid),
    Spec("tid", "TID", 7, RIGHT, Key::Tid),
    Spec("spid", "SPID", 7, RIGHT, Key::Tid),
    Spec("f", "F", 1, RIGHT, Key::Flags),
    Spec("flag", "F", 1, RIGHT, Key::Flags),
    Spec("flags", "F", 1, RIGHT, Key::Flags),
    Spec("opri", "PRI", 3, RIGHT, Key::Opri),
    Spec("priority", "PRI", 3, RIGHT, Key::Priority),
    Spec("addr", "ADDR", 4, RIGHT, Key::Addr),
    Spec("sz", "SZ", 5, RIGHT, Key::Sz),
    Spec("tpgid", "TPGID", 7, RIGHT, Key::Tpgid),
    Spec("maj_flt", "MAJFL", 6, RIGHT, Key::MajorFaults),
    Spec("majflt", "MAJFLT", 6, RIGHT, Key::MajorFaults),
    Spec("min_flt", "MINFL", 6, RIGHT, Key::MinorFaults),
    Spec("minflt", "MINFLT", 6, RIGHT, Key::MinorFaults),
    Spec("trs", "TRS", 4, RIGHT, Key::Trs),
    Spec("drs", "DRS", 5, RIGHT, Key::Drs),
    Spec("label", "LABEL", 31, LEFT, Key::Label),
    Spec("context", "CONTEXT", 31, LEFT, Key::Label),
    Spec("psr", "PSR", 3, RIGHT, Key::Psr),
    Spec("wchan", "WCHAN", 6, LEFT, Key::Wchan),
    Spec("pgid", "PGID", 7, RIGHT, Key::Pgid),
    Spec("pgrp", "PGRP", 7, RIGHT, Key::Pgid),
    Spec("sid", "SID", 7, RIGHT, Key::Sid),
    Spec("sess", "SESS", 7, RIGHT, Key::Sid),
    Spec("session", "SESS", 7, RIGHT, Key::Sid),
    Spec("unit", "UNIT", 31, LEFT, Key::Unit),
    Spec("cgroup", "CGROUP", 27, LEFT, Key::Cgroup),
    Spec("cls", "CLS", 3, RIGHT, Key::Class),
    Spec("class", "CLS", 3, LEFT, Key::Class),
    Spec("policy", "POL", 3, LEFT, Key::Class),
    Spec("sched", "SCH", 3, RIGHT, Key::Sched),
    Spec("rtprio", "RTPRIO", 6, RIGHT, Key::Rtprio),
    Spec("pending", "PENDING", 16, RIGHT, Key::Pending),
    Spec("sig", "PENDING", 16, RIGHT, Key::Pending),
    Spec("sig_pend", "SIGNAL", 16, RIGHT, Key::Pending),
    Spec("blocked", "BLOCKED", 16, RIGHT, Key::Blocked),
    Spec("sigmask", "BLOCKED", 16, RIGHT, Key::Blocked),
    Spec("sig_block", "BLOCKED", 16, RIGHT, Key::Blocked),
    Spec("ignored", "IGNORED", 16, RIGHT, Key::Ignored),
    Spec("sigignore", "IGNORED", 16, RIGHT, Key::Ignored),
    Spec("sig_ignore", "IGNORED", 16, RIGHT, Key::Ignored),
    Spec("caught", "CAUGHT", 16, RIGHT, Key::Caught),
    Spec("sigcatch", "CAUGHT", 16, RIGHT, Key::Caught),
    Spec("sig_catch", "CATCHED", 16, RIGHT, Key::Caught),
    Spec("stackp", "STACKP", 16, RIGHT, Key::StackStart),
    Spec("esp", "ESP", 16, RIGHT, Key::StackPointer),
    Spec("eip", "EIP", 16, RIGHT, Key::InstructionPointer),
    Spec("tmout", "TMOUT", 5, RIGHT, Key::Unused),
    Spec("alarm", "ALARM", 5, RIGHT, Key::Unused),
    Spec("atime", "TIME", 8, RIGHT, Key::Time),
    Spec("cputimes", "TIME", 8, RIGHT, Key::Times),
    Spec("times", "TIME", 8, RIGHT, Key::Times),
    Spec("cgname", "CGNAME", 27, LEFT, Key::Cgroup),
    Spec("intpri", "PRI", 3, RIGHT, Key::Opri),
    Spec("tsig", "PENDING", 16, RIGHT, Key::Pending),
    Spec("start_stack", "STACKP", 16, RIGHT, Key::StackStart),
    Spec("wname", "WCHAN", 6, LEFT, Key::Wchan),
    Spec("uid_hack", "UID", 8, LEFT, Key::User),
    Spec("longtname", "TTY", 8, LEFT, Key::Tty),
    Spec("tty8", "TTY", 8, LEFT, Key::Tty),
    Spec("tsiz", "TSIZ", 4, RIGHT, Key::Trs),
    Spec("trss", "TRSS", 4, RIGHT, Key::Trs),
    Spec("m_trs", "TRS", 5, RIGHT, Key::Trs),
    Spec("dsiz", "DSIZ", 4, RIGHT, Key::Drs),
    Spec("m_drs", "DRS", 5, RIGHT, Key::Drs),
    Spec("lastcpu", "C", 3, RIGHT, Key::Psr),
    Spec("cpuid", "CPUID", 5, RIGHT, Key::Psr),
    Spec("util", "C", 2, RIGHT, Key::C),
    Spec("sgi_rss", "RSS", 4, LEFT, Key::Rss),
    Spec("tgid", "TGID", 7, RIGHT, Key::Pid),
    Spec("pagein", "PAGEIN", 6, RIGHT, Key::MajorFaults),
    Spec("zone", "ZONE", 31, LEFT, Key::Label),
    Spec("cp", "CP", 3, RIGHT, Key::CpuTenths),
    Spec("cuu", "%CUU", 6, RIGHT, Key::CpuFine),
    Spec("cuc", "%CUC", 7, RIGHT, Key::CpuFineAll),
    Spec("ag_id", "AGID", 5, RIGHT, Key::Extra(Extra::AutogroupId)),
    Spec(
        "ag_nice",
        "AGNI",
        4,
        RIGHT,
        Key::Extra(Extra::AutogroupNice),
    ),
    Spec("exe", "EXE", 27, LEFT, Key::Extra(Extra::Exe)),
    Spec("fname", "COMMAND", 8, LEFT, Key::Extra(Extra::ShortName)),
    Spec("suid", "SUID", 5, RIGHT, Key::Extra(Extra::SavedUid)),
    Spec("svuid", "SVUID", 5, RIGHT, Key::Extra(Extra::SavedUid)),
    Spec("suser", "SUSER", 8, LEFT, Key::Extra(Extra::SavedUser)),
    Spec("svuser", "SVUSER", 8, LEFT, Key::Extra(Extra::SavedUser)),
    Spec("fuid", "FUID", 5, RIGHT, Key::Extra(Extra::FilesystemUid)),
    Spec("fsuid", "FSUID", 5, RIGHT, Key::Extra(Extra::FilesystemUid)),
    Spec("fuser", "FUSER", 8, LEFT, Key::Extra(Extra::FilesystemUser)),
    Spec(
        "fsuser",
        "FSUSER",
        8,
        LEFT,
        Key::Extra(Extra::FilesystemUser),
    ),
    Spec("sgid", "SGID", 5, RIGHT, Key::Extra(Extra::SavedGid)),
    Spec("svgid", "SVGID", 5, RIGHT, Key::Extra(Extra::SavedGid)),
    Spec("sgroup", "SGROUP", 8, LEFT, Key::Extra(Extra::SavedGroup)),
    Spec("svgroup", "SVGROUP", 8, LEFT, Key::Extra(Extra::SavedGroup)),
    Spec("fgid", "FGID", 5, RIGHT, Key::Extra(Extra::FilesystemGid)),
    Spec("fsgid", "FSGID", 5, RIGHT, Key::Extra(Extra::FilesystemGid)),
    Spec(
        "fgroup",
        "FGROUP",
        8,
        LEFT,
        Key::Extra(Extra::FilesystemGroup),
    ),
    Spec(
        "fsgroup",
        "FSGROUP",
        8,
        LEFT,
        Key::Extra(Extra::FilesystemGroup),
    ),
    Spec(
        "supgid",
        "SUPGID",
        20,
        LEFT,
        Key::Extra(Extra::MoreGroupIds),
    ),
    Spec("supgrp", "SUPGRP", 40, LEFT, Key::Extra(Extra::MoreGroups)),
    Spec("luid", "LUID", 5, RIGHT, Key::Extra(Extra::LoginUid)),
    Spec("lsession", "SESSION", 11, LEFT, Key::Extra(Extra::Session)),
    Spec("seat", "SEAT", 11, LEFT, Key::Extra(Extra::Seat)),
    Spec("machine", "MACHINE", 31, LEFT, Key::Extra(Extra::Machine)),
    Spec("ouid", "OWNER", 5, LEFT, Key::Extra(Extra::Owner)),
    Spec("slice", "SLICE", 31, LEFT, Key::Extra(Extra::Slice)),
    Spec("uunit", "UUNIT", 31, LEFT, Key::Extra(Extra::UserUnit)),
    Spec("lxc", "LXC", 8, LEFT, Key::Extra(Extra::Container)),
    Spec("lim", "LIM", 5, RIGHT, Key::Extra(Extra::MemoryLimit)),
    Spec("oom", "OOM", 4, RIGHT, Key::Extra(Extra::OomScore)),
    Spec(
        "oomadj",
        "OOMADJ",
        5,
        RIGHT,
        Key::Extra(Extra::OomAdjustment),
    ),
    Spec("pss", "PSS", 5, RIGHT, Key::Extra(Extra::ProportionalSize)),
    Spec("uss", "USS", 5, RIGHT, Key::Extra(Extra::UniqueSize)),
    Spec("rbytes", "RBYTES", 5, RIGHT, Key::Extra(Extra::ReadBytes)),
    Spec(
        "rchars",
        "RCHARS",
        5,
        RIGHT,
        Key::Extra(Extra::ReadCharacters),
    ),
    Spec("rops", "ROPS", 5, RIGHT, Key::Extra(Extra::ReadCalls)),
    Spec("wbytes", "WBYTES", 5, RIGHT, Key::Extra(Extra::WriteBytes)),
    Spec(
        "wchars",
        "WCHARS",
        5,
        RIGHT,
        Key::Extra(Extra::WrittenCharacters),
    ),
    Spec("wops", "WOPS", 5, RIGHT, Key::Extra(Extra::WriteCalls)),
    Spec(
        "wcbytes",
        "WCBYTES",
        5,
        RIGHT,
        Key::Extra(Extra::CancelledBytes),
    ),
    Spec(
        "cgroupns",
        "CGROUPNS",
        10,
        RIGHT,
        Key::Extra(Extra::Namespace("cgroup")),
    ),
    Spec(
        "ipcns",
        "IPCNS",
        10,
        RIGHT,
        Key::Extra(Extra::Namespace("ipc")),
    ),
    Spec(
        "mntns",
        "MNTNS",
        10,
        RIGHT,
        Key::Extra(Extra::Namespace("mnt")),
    ),
    Spec(
        "netns",
        "NETNS",
        10,
        RIGHT,
        Key::Extra(Extra::Namespace("net")),
    ),
    Spec(
        "pidns",
        "PIDNS",
        10,
        RIGHT,
        Key::Extra(Extra::Namespace("pid")),
    ),
    Spec(
        "timens",
        "TIMENS",
        10,
        RIGHT,
        Key::Extra(Extra::Namespace("time")),
    ),
    Spec(
        "userns",
        "USERNS",
        10,
        RIGHT,
        Key::Extra(Extra::Namespace("user")),
    ),
    Spec(
        "utsns",
        "UTSNS",
        10,
        RIGHT,
        Key::Extra(Extra::Namespace("uts")),
    ),
    Spec("size", "SIZE", 5, RIGHT, Key::Extra(Extra::SwapSize)),
    Spec("m_size", "SIZE", 5, RIGHT, Key::Extra(Extra::VirtualBytes)),
    Spec("numa", "NUMA", 4, RIGHT, Key::Extra(Extra::Node)),
    Spec("sgi_p", "P", 1, RIGHT, Key::Extra(Extra::RunningOn)),
    Spec("tty4", "TTY", 4, LEFT, Key::Extra(Extra::ShortTty)),
    Spec("pri_foo", "FOO", 3, RIGHT, Key::Extra(Extra::PriorityFoo)),
    Spec("pri_bar", "BAR", 3, RIGHT, Key::Extra(Extra::PriorityBar)),
    Spec("pri_baz", "BAZ", 3, RIGHT, Key::Extra(Extra::PriorityBaz)),
    Spec("pri_api", "API", 3, RIGHT, Key::Extra(Extra::PriorityApi)),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub key: Key,
    pub header: String,
    pub width: usize,
    pub right: bool,
}

impl Column {
    pub fn named(name: &str) -> Option<Column> {
        let Spec(_, header, width, right, key) = SPECS.iter().find(|s| s.0 == name)?;
        Some(Column {
            key: *key,
            header: header.to_string(),
            width: *width,
            right: *right,
        })
    }

    /// With a header of the user's choosing, which may widen the column.
    pub fn titled(mut self, header: &str) -> Column {
        self.header = header.to_string();
        self.width = self.width.max(header.chars().count());
        self
    }

    /// Whether this column says what runs, where a tree is drawn.
    pub fn names_the_command(&self) -> bool {
        matches!(self.key, Key::Comm | Key::Args)
    }
}

/// The sets of columns that have an option of their own.
#[derive(Debug, Clone, PartialEq)]
pub enum Format {
    /// No format option.
    Default,
    /// What `ps` shows for BSD options that do not choose a format.
    BsdDefault,
    /// `-f`
    Full,
    /// `u`
    User,
    /// `-l`, with `-f` or `-y`.
    Long { full: bool, rss: bool },
    /// `l`
    BsdLong,
    /// `j`
    BsdJobs,
    /// `v`
    Memory,
    /// `--context`
    Context,
    /// `s`
    Signals,
    /// `X`
    Registers,
    /// `-o`
    Custom(Vec<Column>),
}

impl Format {
    pub fn columns(&self) -> Vec<Column> {
        let named = |names: &[&str]| -> Vec<Column> {
            names.iter().filter_map(|n| Column::named(n)).collect()
        };
        match self {
            Format::Default => named(&["pid", "tname", "time", "ucmd"]),
            Format::BsdDefault => named(&["pid", "tname", "stat", "bsdtime", "command"]),
            Format::Full => {
                let mut columns =
                    named(&["user", "pid", "ppid", "c", "stime", "tname", "time", "cmd"]);
                columns[0].header = "UID".to_string();
                columns
            }
            Format::User => named(&[
                "user",
                "pid",
                "%cpu",
                "%mem",
                "vsz",
                "rss",
                "tname",
                "stat",
                "start_time",
                "bsdtime",
                "command",
            ]),
            Format::Long { full, rss } => {
                let (user, start, command) = if *full {
                    ("user", Some("stime"), "cmd")
                } else {
                    ("uid", None, "ucmd")
                };
                let memory = if *rss { "rss" } else { "addr" };
                let mut names = vec!["f", "s", user, "pid", "ppid", "c", "opri", "ni"];
                names.extend([memory, "sz", "wchan"]);
                names.extend(start);
                names.extend(["tname", "time", command]);
                if *rss {
                    names.remove(0);
                }
                let mut columns = named(&names);
                // `-l` leaves less room for it than `-o` does.
                for column in columns.iter_mut().filter(|c| c.key == Key::Addr) {
                    column.width = 1;
                }
                for column in columns.iter_mut().filter(|c| c.key == Key::User) {
                    column.header = "UID".to_string();
                }
                columns
            }
            Format::BsdLong => named(&[
                "f", "uid", "pid", "ppid", "priority", "ni", "vsz", "rss", "wchan", "stat",
                "tname", "bsdtime", "command",
            ]),
            Format::BsdJobs => named(&[
                "ppid", "pid", "pgid", "sid", "tname", "tpgid", "stat", "uid", "bsdtime", "command",
            ]),
            Format::Memory => {
                let mut columns = named(&[
                    "pid", "tname", "stat", "bsdtime", "maj_flt", "trs", "drs", "rss", "%mem",
                    "command",
                ]);
                // `v` gives the text size more room than `-o trs`.
                for column in columns.iter_mut().filter(|c| c.key == Key::Trs) {
                    column.width = 5;
                }
                columns
            }
            Format::Context => named(&["pid", "context", "command"]),
            Format::Signals => named(&[
                "uid", "pid", "pending", "blocked", "ignored", "caught", "stat", "tname",
                "bsdtime", "command",
            ]),
            Format::Registers => named(&[
                "pid", "stackp", "esp", "eip", "tmout", "alarm", "stat", "tname", "bsdtime",
                "command",
            ]),
            Format::Custom(columns) => columns.clone(),
        }
    }
}

/// Time of day, from the C library, which knows the time zone.
mod clock {
    use std::ffi::c_void;

    #[repr(C, align(8))]
    pub struct Tm([u8; 128]);

    extern "C" {
        fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
        fn strftime(out: *mut u8, max: usize, format: *const u8, tm: *const Tm) -> usize;
        fn strftime_l(
            out: *mut u8,
            max: usize,
            format: *const u8,
            tm: *const Tm,
            locale: *mut c_void,
        ) -> usize;
    }

    /// With English names. `format` must end with a zero byte.
    pub fn format(seconds: i64, format: &str) -> String {
        write(seconds, format, None)
    }

    /// With the names of the user's language.
    pub fn translated(seconds: i64, format: &str) -> String {
        write(seconds, format, super::locale::time())
    }

    fn write(seconds: i64, format: &str, locale: Option<*mut c_void>) -> String {
        assert!(format.ends_with('\0'));
        let mut tm = Tm([0; 128]);
        let mut text = [0; 256];
        // SAFETY: `Tm` is larger than the C library's `struct tm`, and
        // `strftime` writes no more than the length it is given. The locale
        // is a valid one.
        let written = unsafe {
            if localtime_r(&seconds, &mut tm).is_null() {
                return "?".to_string();
            }
            let (out, max, format) = (text.as_mut_ptr(), text.len(), format.as_ptr());
            match locale {
                Some(locale) => strftime_l(out, max, format, &tm, locale),
                None => strftime(out, max, format, &tm),
            }
        };
        String::from_utf8_lossy(&text[..written]).into_owned()
    }
}

/// Whether a column tells about a process as a whole, about one of its
/// threads, or about either. It decides what `m` leaves blank.
#[derive(Debug, PartialEq)]
pub enum Of {
    Process,
    Thread,
    Either,
}

pub fn of(key: Key) -> Of {
    use Key::*;
    match key {
        Pid | Ppid | Pgid | Sid | Tpgid | Nlwp | Comm | Args | Mem | Rss | Vsz | Sz | Trs | Drs
        | Tty | Cgroup | StackStart => Of::Process,
        Tid | Stat | State | Nice | Pri | Opri | Priority | Psr | Wchan | Class | Sched
        | Rtprio | Blocked | Ignored | Caught | StackPointer | InstructionPointer => Of::Thread,
        Extra(extra) => extra::of(extra),
        _ => Of::Either,
    }
}

/// What the values are computed from besides the process itself.
pub struct Context {
    /// Whether text may go beyond ASCII.
    utf8: bool,
    /// `c`: commands by their name, without arguments.
    pub true_names: bool,
    /// `e`: the environment behind each command.
    pub environment: bool,
    /// `S`: what ended children used counts for their parent.
    pub cumulative: bool,
    /// `n`: users and groups by number.
    pub numeric: bool,
    /// `--signames`: signals by name.
    pub signal_names: bool,
    /// `-D`: how `lstart` is written, ending in a zero byte.
    pub date_format: Option<String>,
    /// The size of a page of memory in KiB.
    page_kib: u64,
    users: HashMap<u32, String>,
    groups: OnceCell<HashMap<u32, String>>,
    memory_kib: u64,
    /// Clock ticks since the machine started, and when that was.
    uptime: u64,
    boot: i64,
    now: i64,
}

impl Context {
    pub fn new(users: HashMap<u32, String>) -> Self {
        let number = |path: &str, name: &str| {
            read_lossy(path)
                .and_then(|text| {
                    let line = text.lines().find_map(|l| l.strip_prefix(name))?;
                    line.split_whitespace().next()?.parse::<u64>().ok()
                })
                .unwrap_or(0)
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        Context {
            users,
            groups: OnceCell::new(),
            memory_kib: number("/proc/meminfo", "MemTotal:"),
            uptime: (process::uptime_seconds() * HZ as f64) as u64,
            utf8: locale::utf8(),
            true_names: false,
            environment: false,
            cumulative: false,
            numeric: false,
            signal_names: false,
            date_format: None,
            page_kib: page_size() / 1024,
            boot: number("/proc/stat", "btime ") as i64,
            now,
        }
    }

    /// Processor time of the process, in clock ticks.
    fn ticks(&self, p: &Process) -> u64 {
        p.cpu_ticks + if self.cumulative { p.child_ticks } else { 0 }
    }

    fn user(&self, uid: u32) -> String {
        let name = self.users.get(&uid).filter(|_| !self.numeric).cloned();
        name.unwrap_or_else(|| uid.to_string())
    }

    fn group(&self, gid: u32) -> String {
        if self.numeric {
            return gid.to_string();
        }
        let groups = self.groups.get_or_init(process::group_names);
        groups.get(&gid).cloned().unwrap_or_else(|| gid.to_string())
    }

    /// Seconds since the process started.
    fn age(&self, p: &Process) -> u64 {
        // Rounded down only at the end, as `ps` does.
        self.uptime.saturating_sub(p.start_time) / HZ
    }

    fn started(&self, p: &Process) -> i64 {
        self.boot + (p.start_time / HZ) as i64
    }

    /// Processor use over the whole life of the process, in tenths of a percent.
    fn cpu(&self, p: &Process) -> u64 {
        // Unlike the elapsed time, `ps` does not round the age down here.
        let age = self.uptime.saturating_sub(p.start_time);
        (self.ticks(p) * 1000).checked_div(age).unwrap_or(0)
    }

    fn memory(&self, p: &Process) -> u64 {
        (p.rss_kib * 1000).checked_div(self.memory_kib).unwrap_or(0)
    }
}

fn page_size() -> u64 {
    extern "C" {
        fn sysconf(name: std::ffi::c_int) -> std::ffi::c_long;
    }
    const PAGE_SIZE: std::ffi::c_int = 30;
    // SAFETY: only reads a setting of the system.
    let size = unsafe { sysconf(PAGE_SIZE) };
    u64::try_from(size).unwrap_or(4096).max(1024)
}

/// Days, hours, minutes and seconds.
fn parts(seconds: u64) -> (u64, u64, u64, u64) {
    (
        seconds / 86400,
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60,
    )
}

fn tenths(value: u64) -> String {
    if value < 1000 {
        format!("{}.{}", value / 10, value % 10)
    } else {
        (value / 10).to_string()
    }
}

fn state_letters(p: &Process) -> String {
    let mut letters = p.state.to_string();
    let marks = [
        (p.nice < 0, '<'),
        (p.nice > 0, 'N'),
        (p.locked_kib > 0, 'L'),
        (p.session == p.pid, 's'),
        (p.threads > 1, 'l'),
        (p.foreground_group == p.group_id as i64, '+'),
    ];
    letters.extend(marks.iter().filter(|m| m.0).map(|m| m.1));
    letters
}

/// The control group line of `/proc/<pid>/cgroup`.
fn cgroup(pid: u32) -> String {
    let text = read_lossy(&format!("/proc/{pid}/cgroup")).unwrap_or_default();
    match text.lines().next() {
        // Kernel threads are in no group.
        None | Some("0::/") => "-".to_string(),
        Some(line) => sanitize(line),
    }
}

/// The system unit, as systemd counts it: the first service or scope.
fn unit(pid: u32) -> String {
    let group = cgroup(pid);
    let found = group
        .split('/')
        .find(|part| part.ends_with(".service") || part.ends_with(".scope"));
    found.unwrap_or("-").to_string()
}

/// The name of the terminal, or `?` if there is none that can be seen: that of
/// a sandbox has a number of its own and no file here.
fn terminal(number: u32) -> String {
    let name = tty_name(number);
    let there = std::fs::metadata(format!("/dev/{name}"))
        .is_ok_and(|file| file.rdev() == u64::from(number));
    if number != 0 && there {
        name
    } else {
        "?".to_string()
    }
}

/// What the C library knows about the user's terminal, which `ps` goes by.
pub mod locale {
    use std::cmp::Ordering;
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::sync::OnceLock;

    extern "C" {
        fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
        fn nl_langinfo(item: c_int) -> *const c_char;
        fn wcwidth(c: c_int) -> c_int;
        fn strcoll(first: *const c_char, second: *const c_char) -> c_int;
        fn newlocale(mask: c_int, locale: *const c_char, base: *mut c_void) -> *mut c_void;
        fn nl_langinfo_l(item: c_int, locale: *mut c_void) -> *const c_char;
    }

    const LC_CTYPE: c_int = 0;
    const LC_COLLATE: c_int = 3;
    const CODESET: c_int = 14;
    const LC_NUMERIC_MASK: c_int = 1 << 1;
    const LC_TIME_MASK: c_int = 1 << 2;
    const RADIXCHAR: c_int = 1 << 16;

    /// Whether text may go beyond ASCII.
    pub fn utf8() -> bool {
        static UTF8: OnceLock<bool> = OnceLock::new();
        *UTF8.get_or_init(|| {
            // SAFETY: both get valid strings, and the answer is copied from
            // before anything can change the locale again.
            unsafe {
                setlocale(LC_CTYPE, c"".as_ptr());
                CStr::from_ptr(nl_langinfo(CODESET)).to_bytes() == b"UTF-8"
            }
        })
    }

    /// Which of two words comes first in the user's language.
    pub fn compare(first: &str, second: &str) -> Ordering {
        static SET: OnceLock<()> = OnceLock::new();
        SET.get_or_init(|| {
            // SAFETY: gets a valid string.
            unsafe { setlocale(LC_COLLATE, c"".as_ptr()) };
        });
        let word = |text: &str| CString::new(text).unwrap_or_default();
        let (a, b) = (word(first), word(second));
        // SAFETY: both strings end in a NUL and outlive the call.
        let found = unsafe { strcoll(a.as_ptr(), b.as_ptr()) };
        found.cmp(&0)
    }

    /// The user's rules of one kind, kept apart so that only what `ps` also
    /// translates goes by them. Null if the system does not have them.
    fn own(mask: c_int) -> *mut c_void {
        // SAFETY: gets a valid string and no locale to build on.
        unsafe { newlocale(mask, c"".as_ptr(), std::ptr::null_mut()) }
    }

    /// How the user writes dates.
    pub fn time() -> Option<*mut c_void> {
        // A pointer cannot be shared as such; it is never changed or freed.
        static TIME: OnceLock<usize> = OnceLock::new();
        let time = *TIME.get_or_init(|| own(LC_TIME_MASK) as usize);
        (time != 0).then_some(time as *mut c_void)
    }

    /// What the user writes before the decimals of a number.
    pub fn decimal_mark() -> &'static str {
        static MARK: OnceLock<String> = OnceLock::new();
        MARK.get_or_init(|| {
            let numbers = own(LC_NUMERIC_MASK);
            if numbers.is_null() {
                return ".".to_string();
            }
            // SAFETY: the locale is a valid one, and the answer is copied from
            // while it exists.
            let mark = unsafe { CStr::from_ptr(nl_langinfo_l(RADIXCHAR, numbers)) };
            mark.to_string_lossy().into_owned()
        })
    }

    /// The places a character takes on a terminal: none, one or two.
    pub fn cell(c: char) -> usize {
        if c.is_ascii() {
            return 1;
        }
        utf8();
        // SAFETY: takes any number and only reads the locale.
        let places = unsafe { wcwidth(c as c_int) };
        usize::try_from(places).unwrap_or(1)
    }

    pub fn cells(text: &str) -> usize {
        text.chars().map(cell).sum()
    }
}

/// Text of a process as `ps` prints it: what cannot be shown becomes a mark,
/// and without UTF-8 so does every byte beyond ASCII.
fn printable(bytes: &[u8], utf8: bool) -> String {
    if !utf8 {
        let ascii = |&byte: &u8| match byte {
            b' '..=b'~' => char::from(byte),
            0..=0x1f | 0x7f => '.',
            _ => '?',
        };
        return bytes.iter().map(ascii).collect();
    }
    let mut text = String::new();
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '\0'..='\x1f' | '\x7f' => text.push('?'),
                '\u{80}'..='\u{9f}' => text.push_str("??"),
                _ => text.push(c),
            }
        }
        text.extend(chunk.invalid().iter().map(|_| '?'));
    }
    text
}

fn name(p: &Process, utf8: bool) -> String {
    match p.raw_name.as_slice() {
        [] => p.name.clone(),
        raw => printable(raw, utf8),
    }
}

/// The whole command line, or the name in brackets where there is none.
fn command_line(p: &Process, utf8: bool) -> String {
    let text = match p.raw_command.as_slice() {
        [] if p.raw_name.is_empty() => p.command.clone(),
        [] => format!("[{}]", name(p, utf8)),
        raw => printable(raw, utf8),
    };
    // Only here does `ps` say that a process has ended.
    if p.state == 'Z' {
        format!("{text} <defunct>")
    } else {
        text
    }
}

/// `e`: the command with the environment behind it, where it may be read.
fn with_environment(command: String, p: &Process, context: &Context) -> String {
    if !context.environment {
        return command;
    }
    let mut bytes = std::fs::read(format!("/proc/{}/environ", p.tid)).unwrap_or_default();
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    if bytes.is_empty() {
        return command;
    }
    for byte in &mut bytes {
        if matches!(byte, 0 | b'\n') {
            *byte = b' ';
        }
    }
    format!("{command} {}", printable(&bytes, context.utf8))
}

/// What the security module of the kernel calls the process.
fn label(p: &Process, utf8: bool) -> String {
    let mut bytes = std::fs::read(format!("/proc/{}/attr/current", p.tid)).unwrap_or_default();
    while matches!(bytes.last(), Some(0 | b'\n')) {
        bytes.pop();
    }
    if bytes.is_empty() {
        "-".to_string()
    } else {
        printable(&bytes, utf8)
    }
}

/// Processor use in percent with three decimals.
fn fine(ticks: u64, age: u64) -> String {
    // Rounded here, while `%cpu` is cut off, as `ps` has it.
    let percent = match age {
        0 => 0.0,
        age => ticks as f64 * 100.0 / age as f64,
    };
    let text = format!("{:.3}", percent.min(99.999));
    text.replace('.', locale::decimal_mark())
}

/// The short names `ps` has for the scheduling policies.
fn class(policy: u32) -> &'static str {
    const CLASSES: [&str; 7] = ["TS", "FF", "RR", "B", "ISO", "IDL", "DLN"];
    CLASSES.get(policy as usize).copied().unwrap_or("?")
}

/// A set of signals, one bit for each, as the kernel reports it. For a process
/// those waiting are the ones sent to it as a whole.
fn signals(key: Key, p: &Process) -> Option<u64> {
    let line = match key {
        Key::Pending if p.thread => "SigPnd",
        Key::Pending => "ShdPnd",
        Key::Blocked => "SigBlk",
        Key::Ignored => "SigIgn",
        _ => "SigCgt",
    };
    let status = read_lossy(&format!("/proc/{}/status", p.tid))?;
    u64::from_str_radix(process::field(&status, line)?, 16).ok()
}

/// The signals of a set by name, `-` for none. The first bit is signal 1.
fn signal_names(mask: u64) -> String {
    const NAMES: [&str; 31] = [
        "HUP", "INT", "QUIT", "ILL", "TRAP", "ABRT", "BUS", "FPE", "KILL", "USR1", "SEGV", "USR2",
        "PIPE", "ALRM", "TERM", "STKFLT", "CHLD", "CONT", "STOP", "TSTP", "TTIN", "TTOU", "URG",
        "XCPU", "XFSZ", "VTALRM", "PROF", "WINCH", "POLL", "PWR", "SYS",
    ];
    let names: Vec<String> = (0..64)
        .filter(|bit| mask & (1 << bit) != 0)
        .map(|bit| match NAMES.get(bit) {
            Some(name) => name.to_string(),
            // The real-time signals have only numbers.
            None => format!("RT{}", bit + 1),
        })
        .collect();
    if names.is_empty() {
        "-".to_string()
    } else {
        names.join(",")
    }
}

/// What `column` shows for `p`.
pub fn value(column: &Column, p: &Process, context: &Context) -> String {
    let started = |format: &str| clock::format(context.started(p), format);
    // `ps` translates some of its dates and not others.
    let translated = |format: &str| clock::translated(context.started(p), format);
    match column.key {
        Key::Pid => p.pid.to_string(),
        Key::Ppid => p.ppid.to_string(),
        Key::Tid => p.tid.to_string(),
        Key::Flags => ((p.flags >> 6) & 7).to_string(),
        Key::Opri => (p.priority + 60).to_string(),
        Key::Priority => p.priority.to_string(),
        Key::Addr => "-".to_string(),
        Key::Sz => (p.virtual_kib / context.page_kib).to_string(),
        Key::User => context.user(p.uid),
        Key::Ruser => context.user(p.real_uid),
        Key::Uid => p.uid.to_string(),
        Key::Ruid => p.real_uid.to_string(),
        Key::Group => context.group(p.gid),
        Key::Rgroup => context.group(p.real_gid),
        Key::Gid => p.gid.to_string(),
        Key::Rgid => p.real_gid.to_string(),
        Key::Comm => with_environment(name(p, context.utf8), p, context),
        Key::Args if context.true_names => with_environment(name(p, context.utf8), p, context),
        Key::Args => with_environment(command_line(p, context.utf8), p, context),
        Key::Tpgid => p.foreground_group.to_string(),
        Key::MajorFaults => p.major_faults.to_string(),
        Key::MinorFaults => p.minor_faults.to_string(),
        Key::Trs => (p.code_bytes / 1024).to_string(),
        Key::Drs => ((p.virtual_kib * 1024).saturating_sub(p.code_bytes) / 1024).to_string(),
        Key::Label => label(p, context.utf8),
        Key::Class => class(p.policy).to_string(),
        Key::Sched => p.policy.to_string(),
        // Only the normal policy has no real-time priority to speak of.
        Key::Rtprio if p.policy == 0 => "-".to_string(),
        Key::Rtprio => p.realtime_priority.to_string(),
        Key::Pending | Key::Blocked | Key::Ignored | Key::Caught => {
            let mask = signals(column.key, p);
            match mask {
                Some(mask) if context.signal_names => signal_names(mask),
                Some(mask) => format!("{mask:016x}"),
                None => "-".to_string(),
            }
        }
        Key::StackStart => format!("{:016x}", p.stack_start),
        Key::StackPointer => format!("{:016x}", p.stack_pointer),
        Key::InstructionPointer => format!("{:016x}", p.instruction_pointer),
        Key::Unused => "-".to_string(),
        Key::Times => (context.ticks(p) / HZ).to_string(),
        Key::CpuTenths => context.cpu(p).min(999).to_string(),
        Key::CpuFine => fine(p.cpu_ticks, context.uptime.saturating_sub(p.start_time)),
        Key::CpuFineAll => fine(
            p.cpu_ticks + p.child_ticks,
            context.uptime.saturating_sub(p.start_time),
        ),
        Key::Extra(extra) => {
            let user = |id| context.user(id);
            let group = |id| context.group(id);
            let names = extra::Names {
                user: &user,
                group: &group,
            };
            extra::value(extra, p, &names)
        }
        // These three come padded from `ps`, so a column before them that is
        // too wide cannot take their room.
        Key::Cpu => tenths(context.cpu(p)),
        Key::C => (context.cpu(p) / 10).min(99).to_string(),
        Key::Mem => tenths(context.memory(p)),
        Key::Rss => p.rss_kib.to_string(),
        Key::Vsz => p.virtual_kib.to_string(),
        Key::Stat => state_letters(p),
        Key::State => p.state.to_string(),
        Key::Tty => terminal(p.tty_nr),
        Key::Time => {
            let (days, hours, minutes, seconds) = parts(p.cpu_ticks / HZ);
            let days = if days > 0 {
                format!("{days}-")
            } else {
                String::new()
            };
            format!("{days}{hours:02}:{minutes:02}:{seconds:02}")
        }
        Key::BsdTime => {
            let seconds = context.ticks(p) / HZ;
            format!("{:>3}:{:02}", seconds / 60, seconds % 60)
        }
        Key::Etime => {
            let (days, hours, minutes, seconds) = parts(context.age(p));
            match (days, hours) {
                (0, 0) => format!("{minutes:02}:{seconds:02}"),
                (0, _) => format!("{hours:02}:{minutes:02}:{seconds:02}"),
                _ => format!("{days}-{hours:02}:{minutes:02}:{seconds:02}"),
            }
        }
        Key::Etimes => context.age(p).to_string(),
        // These two are as `ps` cuts them out of `ctime`, blanks included.
        Key::Start => {
            if context.now - context.started(p) > 86400 {
                started("  %b %e\0")
            } else {
                started("%H:%M:%S\0")
            }
        }
        Key::StartTime => {
            let day = |at| clock::format(at, "%Y %j\0");
            let (then, now) = (day(context.started(p)), day(context.now));
            if then.get(..4) != now.get(..4) {
                started("%Y\0")
            } else if then != now {
                translated("%b%d\0")
            } else {
                started("%H:%M\0")
            }
        }
        Key::BsdStart => {
            if context.now - context.started(p) > 86400 {
                started("%b %e\0")
            } else {
                started(" %H:%M\0")
            }
        }
        Key::Lstart if context.date_format.is_some() => {
            translated(context.date_format.as_deref().unwrap_or_default())
        }
        Key::Lstart => translated("%a %b %e %H:%M:%S %Y\0"),
        // The other scheduling policies have no niceness.
        Key::Nice => match p.policy {
            0 | 3 => p.nice.to_string(),
            _ => "-".to_string(),
        },
        Key::Pri => (39 - p.priority).to_string(),
        Key::Nlwp => p.threads.to_string(),
        Key::Psr => p.processor.to_string(),
        Key::Wchan => {
            let waits = read_lossy(&format!("/proc/{}/wchan", p.tid)).unwrap_or_default();
            match waits.trim() {
                "" | "0" => "-".to_string(),
                name => sanitize(name),
            }
        }
        Key::Pgid => p.group_id.to_string(),
        Key::Sid => p.session.to_string(),
        Key::Unit => unit(p.pid),
        Key::Cgroup => cgroup(p.pid),
    }
}

/// The number behind a column, for those that are sorted by one.
fn number(key: Key, p: &Process, context: &Context) -> Option<i64> {
    let number = match key {
        Key::Pid => p.pid as i64,
        Key::Tid => p.tid as i64,
        // All of them, not only the few that `F` shows.
        Key::Flags => p.flags as i64,
        Key::Opri | Key::Priority => p.priority as i64,
        Key::Sz => p.virtual_kib as i64,
        Key::Tpgid => p.foreground_group,
        Key::Class | Key::Sched => i64::from(p.policy),
        Key::Rtprio => i64::from(p.realtime_priority),
        Key::Pending | Key::Blocked | Key::Ignored | Key::Caught => {
            signals(key, p).unwrap_or(0) as i64
        }
        Key::StackStart => p.stack_start as i64,
        Key::StackPointer => p.stack_pointer as i64,
        Key::InstructionPointer => p.instruction_pointer as i64,
        Key::Unused => 0,
        Key::Extra(extra) => return extra::number(extra, p),
        Key::MajorFaults => p.major_faults as i64,
        Key::MinorFaults => p.minor_faults as i64,
        Key::Trs => p.code_bytes as i64,
        Key::Drs => (p.virtual_kib * 1024).saturating_sub(p.code_bytes) as i64,
        Key::Ppid => p.ppid as i64,
        Key::Uid => p.uid as i64,
        Key::Ruid => p.real_uid as i64,
        Key::Gid => p.gid as i64,
        Key::Rgid => p.real_gid as i64,
        // Finer than what is shown, so that it also tells the idle apart.
        Key::Cpu | Key::C | Key::CpuTenths | Key::CpuFine | Key::CpuFineAll => {
            let age = context.uptime.saturating_sub(p.start_time);
            (context.ticks(p) * 1_000_000).checked_div(age).unwrap_or(0) as i64
        }
        Key::Mem | Key::Rss => p.rss_kib as i64,
        Key::Vsz => p.virtual_kib as i64,
        Key::Time | Key::BsdTime | Key::Times => p.cpu_ticks as i64,
        // Started earlier means running longer.
        Key::Etime | Key::Etimes => -(p.start_time as i64),
        Key::Start | Key::StartTime | Key::BsdStart | Key::Lstart => p.start_time as i64,
        Key::Nice => p.nice as i64,
        Key::Pri => (39 - p.priority) as i64,
        Key::Nlwp => p.threads as i64,
        Key::Psr => p.processor as i64,
        Key::Pgid => p.group_id as i64,
        Key::Sid => p.session as i64,
        _ => return None,
    };
    Some(number)
}

/// One key of `--sort`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Order {
    pub key: Key,
    pub descending: bool,
}

/// The keys of BSD's `O`, one letter each, such as `rp`.
pub fn letter_orders(letters: &str) -> Option<Vec<Order>> {
    let mut seen = String::new();
    let orders: Option<Vec<Order>> = letters
        .chars()
        .map(|letter| {
            // `ps` takes each letter once.
            if seen.contains(letter) {
                return None;
            }
            seen.push(letter);
            let key = match letter {
                'c' => Key::Args,
                'C' => Key::Cpu,
                'f' => Key::Flags,
                'g' => Key::Pgid,
                'G' => Key::Tpgid,
                'k' => Key::Time,
                'm' => Key::MinorFaults,
                'M' => Key::MajorFaults,
                'o' => Key::Sid,
                'p' => Key::Pid,
                'P' => Key::Ppid,
                'r' | 'R' => Key::Rss,
                // Times of ended children and shared pages, which `ps` takes
                // and does not sort by.
                'j' | 'J' | 'n' | 'N' | 'S' => Key::Unused,
                's' => Key::Sz,
                't' => Key::Tty,
                'T' => Key::Start,
                'U' => Key::Uid,
                'u' => Key::User,
                'v' => Key::Vsz,
                'y' => Key::Priority,
                _ => return None,
            };
            Some(Order {
                key,
                descending: false,
            })
        })
        .collect();
    orders.filter(|orders| !orders.is_empty())
}

/// Reads `--sort`'s list, such as `-%mem,+pid`.
pub fn orders(list: &str) -> Option<Vec<Order>> {
    list.split(',')
        .map(|word| {
            // The words neops has always had put the biggest first.
            match word {
                "cpu" => {
                    return Some(Order {
                        key: Key::Cpu,
                        descending: true,
                    })
                }
                "mem" => {
                    return Some(Order {
                        key: Key::Rss,
                        descending: true,
                    })
                }
                _ => {}
            }
            let (descending, name) = match word.strip_prefix('-') {
                Some(name) => (true, name),
                None => (false, word.strip_prefix('+').unwrap_or(word)),
            };
            let key = Column::named(name)?.key;
            Some(Order { key, descending })
        })
        .collect()
}

/// Sorts by the given keys, and by PID where they do not tell apart. For a
/// tree `ps` puts the parent first of all, and without keys goes by age.
pub fn sort(processes: &mut [Process], orders: &[Order], tree: bool, context: &Context) {
    processes.sort_by_key(|p| p.pid);
    let by_age = [Order {
        key: Key::Start,
        descending: false,
    }];
    let orders = if tree && orders.is_empty() {
        &by_age[..]
    } else {
        orders
    };
    if orders.is_empty() {
        return;
    }
    processes.sort_by(|a, b| {
        orders.iter().fold(Ordering::Equal, |found, order| {
            found.then_with(|| {
                let compared = match number(order.key, a, context) {
                    Some(first) => first.cmp(&number(order.key, b, context).unwrap_or(0)),
                    None => {
                        let column = Column {
                            key: order.key,
                            header: String::new(),
                            width: usize::MAX,
                            right: false,
                        };
                        locale::compare(&value(&column, a, context), &value(&column, b, context))
                    }
                };
                if order.descending {
                    compared.reverse()
                } else {
                    compared
                }
            })
        })
    });
    if tree {
        processes.sort_by_key(|p| p.ppid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_what_cannot_be_shown() {
        let text = b"a\tb \xc3\xbc\xc2\x85\xff ";
        assert_eq!(printable(text, false), "a.b ????? ");
        assert_eq!(printable(text, true), "a?b \u{fc}??? ");
    }

    #[test]
    fn every_column_of_a_format_exists() {
        for (format, count) in [
            (Format::Default, 4),
            (Format::BsdDefault, 5),
            (Format::Full, 8),
            (Format::User, 11),
        ] {
            assert_eq!(format.columns().len(), count, "{format:?}");
        }
    }

    #[test]
    fn shows_niceness_only_where_it_counts() {
        let context = Context::new(HashMap::new());
        let shown = |name: &str, policy: u32| {
            let process = Process {
                policy,
                ..Process::default()
            };
            value(&Column::named(name).unwrap(), &process, &context)
        };
        for (policy, nice, realtime) in [(0, "0", "-"), (3, "0", "0"), (5, "-", "0")] {
            assert_eq!(shown("ni", policy), nice);
            assert_eq!(shown("rtprio", policy), realtime);
        }
    }

    #[test]
    fn names_signals_and_classes() {
        assert_eq!(signal_names(0), "-");
        // The first bit is the first signal.
        assert_eq!(signal_names(1 << 13 | 1), "HUP,ALRM");
        assert_eq!(signal_names(1 << 33), "RT34");
        assert_eq!((class(0), class(5), class(99)), ("TS", "IDL", "?"));
    }

    #[test]
    fn formats_like_ps() {
        assert_eq!(tenths(0), "0.0");
        assert_eq!(tenths(999), "99.9");
        assert_eq!(tenths(1503), "150");
        assert_eq!(parts(90061), (1, 1, 1, 1));
        let p = Process {
            pid: 7,
            session: 7,
            state: 'S',
            nice: -5,
            threads: 3,
            group_id: 7,
            foreground_group: 7,
            ..Process::default()
        };
        assert_eq!(state_letters(&p), "S<sl+");
    }

    #[test]
    fn reads_sort_keys() {
        let order = |key, descending| Order { key, descending };
        assert_eq!(
            orders("-%mem,+pid"),
            Some(vec![order(Key::Mem, true), order(Key::Pid, false)])
        );
        assert_eq!(orders("cpu"), Some(vec![order(Key::Cpu, true)]));
        assert_eq!(orders("nosuch"), None);
    }
}
