//! What the sources report to the web.

use std::net::IpAddr;

/// A process as it was when something happened. The name may be empty if only
/// the number is known.
#[derive(Debug, Clone, PartialEq)]
pub struct Who {
    pub pid: u32,
    pub name: String,
}

impl Who {
    pub fn pid(pid: u32) -> Self {
        Who {
            pid,
            name: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// `bytes` is 0 if only the access itself is known.
    File {
        who: Who,
        path: String,
        write: bool,
        bytes: u64,
    },
    /// TCP traffic with another computer.
    Network {
        who: Who,
        peer: IpAddr,
        port: u16,
        sent: u64,
        received: u64,
    },
    /// Data sent between two programs on this computer.
    Talk {
        from: Who,
        to: Who,
        bytes: u64,
    },
    /// What really went to or came from the disk.
    Disk {
        who: Who,
        read: u64,
        written: u64,
    },
    Signal {
        /// `None` if the kernel sent it.
        from: Option<Who>,
        to: Who,
        signal: u32,
    },
    Fork {
        parent: Who,
        child: Who,
    },
    Exec {
        who: Who,
    },
    Exit {
        who: Who,
    },
}

/// A process in the regular reading of all processes.
#[derive(Debug, Clone)]
pub struct Member {
    pub pid: u32,
    pub ppid: u32,
    pub program: String,
    pub cpu_percent: f64,
    pub core: usize,
    pub rss_kib: u64,
    pub threads: u32,
    /// The letter of the state, as in `ps`.
    pub state: char,
    /// Bytes per second from and to drives; only known for processes that we
    /// may look into.
    pub read: f64,
    pub written: f64,
    /// Seconds since it started.
    pub age: u64,
    /// The user it runs as.
    pub uid: u32,
    /// Whether we may look at its files and drive traffic.
    pub open: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Census {
    pub processes: Vec<Member>,
    pub cores: Vec<f64>,
    /// Processes connected by a pipe or a socket.
    pub links: Vec<(u32, u32)>,
    /// Open connections to other computers.
    pub peers: Vec<(u32, IpAddr, u16)>,
    /// TCP ports on which a process waits for connections.
    pub listeners: Vec<(u32, u16)>,
    /// The share of the graphics processor that a process used, in percent.
    pub gpu: Vec<(u32, f64)>,
}

pub enum Message {
    Census(Census),
    Event(Event),
}

pub fn signal_name(signal: u32) -> String {
    const NAMES: [&str; 32] = [
        "", "HUP", "INT", "QUIT", "ILL", "TRAP", "ABRT", "BUS", "FPE", "KILL", "USR1", "SEGV",
        "USR2", "PIPE", "ALRM", "TERM", "STKFLT", "CHLD", "CONT", "STOP", "TSTP", "TTIN", "TTOU",
        "URG", "XCPU", "XFSZ", "VTALRM", "PROF", "WINCH", "IO", "PWR", "SYS",
    ];
    match NAMES.get(signal as usize) {
        Some(name) if !name.is_empty() => format!("SIG{name}"),
        _ => format!("signal {signal}"),
    }
}
