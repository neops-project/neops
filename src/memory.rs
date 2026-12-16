//! How physical memory is used, and what a process has in its address space.

use std::fs;
use std::io;

use crate::process::{field, read_lossy, sanitize};

/// Physical memory in KiB, split so that the parts add up to the total.
#[derive(Default, Clone, Copy)]
pub struct Physical {
    pub total: u64,
    /// Memory of processes that is not backed by a file.
    pub private: u64,
    pub shared: u64,
    /// File contents kept in memory, which can be given up when needed.
    pub cache: u64,
    /// The kernel's own data: object caches, stacks and page tables.
    pub kernel: u64,
    pub free: u64,
    /// Drivers, graphics and what `/proc/meminfo` does not list.
    pub other: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

fn parse_physical(meminfo: &str) -> Physical {
    let kib = |key: &str| {
        field(meminfo, key)
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let total = kib("MemTotal");
    let private = kib("AnonPages");
    let shared = kib("Shmem");
    // "Cached" includes shared memory, which cannot simply be dropped.
    let cache = (kib("Cached") + kib("Buffers")).saturating_sub(shared);
    let kernel = kib("Slab") + kib("KernelStack") + kib("PageTables");
    let free = kib("MemFree");
    Physical {
        total,
        private,
        shared,
        cache,
        kernel,
        free,
        other: total.saturating_sub(private + shared + cache + kernel + free),
        swap_total: kib("SwapTotal"),
        swap_used: kib("SwapTotal").saturating_sub(kib("SwapFree")),
    }
}

pub fn physical() -> Physical {
    parse_physical(&read_lossy("/proc/meminfo").unwrap_or_default())
}

/// What a part of an address space is used for, from high to low addresses in
/// a typical layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Kernel,
    Stack,
    Libraries,
    Files,
    Shared,
    Anonymous,
    Heap,
    Data,
    Code,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Kernel,
        Kind::Stack,
        Kind::Libraries,
        Kind::Files,
        Kind::Shared,
        Kind::Anonymous,
        Kind::Heap,
        Kind::Data,
        Kind::Code,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Kernel => "kernel helpers",
            Kind::Stack => "stack",
            Kind::Libraries => "libraries",
            Kind::Files => "mapped files",
            Kind::Shared => "shared memory",
            Kind::Anonymous => "anonymous",
            Kind::Heap => "heap",
            Kind::Data => "program data",
            Kind::Code => "program code",
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            Kind::Kernel => {
                "Small pages the kernel maps into every process, so that calls such \
                 as reading the clock need no switch into the kernel."
            }
            Kind::Stack => {
                "Local variables and return addresses of the first thread. It grows \
                 downwards as functions call each other."
            }
            Kind::Libraries => {
                "Shared code such as libc. It is in RAM once and mapped into every \
                 process that uses it."
            }
            Kind::Files => {
                "Files mapped into memory, such as fonts and caches. Pages are read \
                 from disk when first touched."
            }
            Kind::Shared => {
                "Memory that several processes read and write, used to pass data \
                 between them without copying."
            }
            Kind::Anonymous => {
                "Memory without a file behind it: large allocations, the stacks of \
                 other threads and code generated at run time."
            }
            Kind::Heap => {
                "Where small allocations come from. The program grows it with the \
                 brk system call."
            }
            Kind::Data => {
                "Global variables and constants loaded from the program file. Changed \
                 pages become private copies."
            }
            Kind::Code => {
                "The machine instructions of the program itself, read-only and \
                 shared between its processes."
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Mapping {
    pub kind: Kind,
    pub permissions: String,
    pub size_kib: u64,
    /// The part that is actually in RAM.
    pub resident_kib: u64,
    /// That part, with each shared page divided among those who share it.
    pub proportional_kib: u64,
    pub swap_kib: u64,
    /// The first address.
    pub start: u64,
    pub name: String,
}

fn classify(name: &str, permissions: &str, program: &str) -> Kind {
    match name {
        "[stack]" => Kind::Stack,
        "[heap]" => Kind::Heap,
        "[vdso]" | "[vvar]" | "[vvar_vclock]" | "[vsyscall]" => Kind::Kernel,
        n if n.starts_with("/memfd:") || n.starts_with("/dev/shm/") => Kind::Shared,
        n if n.starts_with("/SYSV") => Kind::Shared,
        n if !program.is_empty() && n == program => {
            if permissions.contains('x') {
                Kind::Code
            } else {
                Kind::Data
            }
        }
        n if n.ends_with(".so") || n.contains(".so.") => Kind::Libraries,
        n if n.starts_with('/') => Kind::Files,
        _ => Kind::Anonymous,
    }
}

/// Parses `/proc/<pid>/smaps`: a header line for each mapping, followed by
/// `Key: value` lines. `program` is the path of the executable.
fn parse_smaps(text: &str, program: &str) -> Vec<Mapping> {
    let mut mappings: Vec<Mapping> = Vec::new();
    for line in text.lines() {
        match line.split_once(':') {
            // Header lines have spaces before their first colon.
            Some((key, value)) if !key.contains(' ') => {
                let number = || value.split_whitespace().next()?.parse::<u64>().ok();
                if let Some(mapping) = mappings.last_mut() {
                    match key {
                        "Size" => mapping.size_kib = number().unwrap_or(0),
                        "Rss" => mapping.resident_kib = number().unwrap_or(0),
                        "Pss" => mapping.proportional_kib = number().unwrap_or(0),
                        "Swap" => mapping.swap_kib = number().unwrap_or(0),
                        _ => {}
                    }
                }
            }
            _ => {
                // address permissions offset device inode [name]
                let mut rest = line;
                let mut fields = [""; 5];
                for part in &mut fields {
                    rest = rest.trim_start();
                    let end = rest.find(' ').unwrap_or(rest.len());
                    (*part, rest) = rest.split_at(end);
                }
                if fields[1].len() != 4 {
                    continue;
                }
                let name = rest.trim();
                mappings.push(Mapping {
                    kind: classify(name, fields[1], program),
                    permissions: fields[1].to_string(),
                    size_kib: 0,
                    resident_kib: 0,
                    proportional_kib: 0,
                    swap_kib: 0,
                    start: fields[0]
                        .split('-')
                        .next()
                        .and_then(|a| u64::from_str_radix(a, 16).ok())
                        .unwrap_or(0),
                    name: sanitize(name),
                });
            }
        }
    }
    mappings
}

pub fn mappings(pid: u32) -> Result<Vec<Mapping>, &'static str> {
    let bytes = fs::read(format!("/proc/{pid}/smaps")).map_err(|error| {
        if error.kind() == io::ErrorKind::PermissionDenied {
            "Only the owner and root may look into this process."
        } else {
            "The process has exited."
        }
    })?;
    let program = fs::read_link(format!("/proc/{pid}/exe"))
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(parse_smaps(&String::from_utf8_lossy(&bytes), &program))
}

/// The "proportional set size": resident memory where each shared page is
/// divided by the number of processes using it. `None` if we may not look.
pub fn proportional_kib(pid: u32) -> Option<u64> {
    let text = read_lossy(&format!("/proc/{pid}/smaps_rollup"))?;
    field(&text, "Pss")?.split_whitespace().next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_add_up_to_the_total() {
        let m = parse_physical(
            "MemTotal: 1000 kB\nMemFree: 100 kB\nAnonPages: 300 kB\nShmem: 50 kB\n\
             Cached: 250 kB\nBuffers: 20 kB\nSlab: 40 kB\n",
        );
        assert_eq!((m.cache, m.other), (220, 290));
        let sum = m.private + m.shared + m.cache + m.kernel + m.free + m.other;
        assert_eq!(sum, m.total);
    }

    #[test]
    fn sorts_mappings_by_purpose() {
        let text = "\
5600-5700 r-xp 00000000 08:02 123    /usr/bin/demo
Size:                 64 kB
Rss:                  32 kB
5700-5800 rw-p 00001000 08:02 123    /usr/bin/demo
5900-5a00 rw-p 00000000 00:00 0      [heap]
7f00-7f10 r-xp 00000000 08:02 9      /usr/lib/libc.so.6
7f20-7f30 r--p 00000000 08:02 8      /usr/share/my fonts/a.ttf
7f30-7f40 rw-p 00000000 00:00 0
7ffc-7ffd rw-p 00000000 00:00 0      [stack]
VmFlags: rd wr
";
        let found = parse_smaps(text, "/usr/bin/demo");
        let kinds: Vec<Kind> = found.iter().map(|m| m.kind).collect();
        assert_eq!(
            kinds,
            [
                Kind::Code,
                Kind::Data,
                Kind::Heap,
                Kind::Libraries,
                Kind::Files,
                Kind::Anonymous,
                Kind::Stack
            ]
        );
        assert_eq!((found[0].size_kib, found[0].resident_kib), (64, 32));
        assert_eq!(found[4].name, "/usr/share/my fonts/a.ttf");
    }

    #[test]
    fn reads_our_own_address_space() {
        let found = mappings(std::process::id()).unwrap();
        for kind in [Kind::Code, Kind::Stack] {
            assert!(found.iter().any(|m| m.kind == kind), "{kind:?}");
        }
        assert!(proportional_kib(std::process::id()).unwrap() > 0);
    }
}
