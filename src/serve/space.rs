//! Where a process's memory goes, floor by floor.

use crate::memory::{self, Kind, Mapping};
use crate::process::{field, read_lossy};

use super::json;

/// How many files and libraries are listed.
const FILES: usize = 120;

/// The floors from the top of the building to the bottom, roughly as the
/// addresses run.
const FLOORS: [(&str, &str); 11] = [
    (
        "kernel helpers",
        "Small pages the kernel maps into every process, so that calls such as reading \
         the clock need no switch into the kernel.",
    ),
    (
        "main stack",
        "Local variables and return addresses of the first thread.",
    ),
    (
        "thread stacks",
        "The same for each further thread. They are recognised by the guard page \
         below them, so this is a good guess rather than a fact.",
    ),
    (
        "libraries",
        "Shared code such as libc. It is in RAM once and mapped into every process \
         that uses it, so its share is what counts for this one.",
    ),
    (
        "mapped files",
        "Files mapped into memory, such as fonts and caches. Pages are read from the \
         drive when first touched.",
    ),
    (
        "shared memory",
        "Memory that several processes read and write, to pass data without copying.",
    ),
    (
        "other private memory",
        "Memory without a file behind it, mostly large allocations.",
    ),
    (
        "generated code",
        "Instructions the program wrote itself while running, as browsers and Java do.",
    ),
    ("heap", "Where small allocations come from."),
    (
        "program data",
        "Global variables and constants loaded from the program file.",
    ),
    (
        "program code",
        "The instructions of the program itself, read-only and shared between its \
         processes.",
    ),
];

/// Whether mapping `at` is a thread's stack: writable memory right above a
/// small stretch that must not be touched.
fn is_thread_stack(mappings: &[Mapping], at: usize) -> bool {
    let this = &mappings[at];
    let Some(guard) = at.checked_sub(1).map(|i| &mappings[i]) else {
        return false;
    };
    this.kind == Kind::Anonymous
        && this.permissions.starts_with("rw-")
        && this.size_kib >= 64
        && guard.kind == Kind::Anonymous
        && guard.permissions.starts_with("---")
        && guard.size_kib <= 64
        && guard.start + guard.size_kib * 1024 == this.start
}

fn floor(mappings: &[Mapping], at: usize) -> &'static str {
    let m = &mappings[at];
    let executable = m.permissions.contains('x');
    match m.kind {
        Kind::Kernel => "kernel helpers",
        Kind::Stack => "main stack",
        Kind::Libraries => "libraries",
        Kind::Files => "mapped files",
        Kind::Shared => "shared memory",
        Kind::Heap => "heap",
        Kind::Data => "program data",
        Kind::Code => "program code",
        Kind::Anonymous if executable => "generated code",
        Kind::Anonymous if is_thread_stack(mappings, at) => "thread stacks",
        Kind::Anonymous => "other private memory",
    }
}

#[derive(Default, Clone, Copy)]
struct Sum {
    resident: u64,
    proportional: u64,
    size: u64,
    swapped: u64,
    count: u64,
}

impl Sum {
    fn add(&mut self, m: &Mapping) {
        self.resident += m.resident_kib;
        self.proportional += m.proportional_kib;
        self.size += m.size_kib;
        self.swapped += m.swap_kib;
        self.count += 1;
    }

    fn values(self) -> impl Iterator<Item = String> {
        [
            self.resident,
            self.proportional,
            self.size,
            self.swapped,
            self.count,
        ]
        .into_iter()
        .map(|n| n.to_string())
    }
}

/// The floors and the files of an address space.
fn describe(mappings: &[Mapping]) -> (String, String) {
    let mut floors = [Sum::default(); FLOORS.len()];
    let mut files: Vec<(&str, &str, Sum)> = Vec::new();
    for (at, m) in mappings.iter().enumerate() {
        let name = floor(mappings, at);
        if let Some(index) = FLOORS.iter().position(|f| f.0 == name) {
            floors[index].add(m);
        }
        if m.name.starts_with('/') || m.name.starts_with("[anon") {
            match files.iter_mut().find(|f| f.0 == m.name && f.1 == name) {
                Some(found) => found.2.add(m),
                None => {
                    let mut sum = Sum::default();
                    sum.add(m);
                    files.push((&m.name, name, sum));
                }
            }
        }
    }
    files.sort_by(|a, b| {
        (b.2.resident, b.2.size)
            .cmp(&(a.2.resident, a.2.size))
            .then(a.0.cmp(b.0))
    });
    let floors = json::list(
        FLOORS
            .iter()
            .zip(floors)
            .filter(|(_, sum)| sum.count > 0)
            .map(|((name, explanation), sum)| {
                let text = [json::string(name), json::string(explanation)];
                json::list(text.into_iter().chain(sum.values()))
            }),
    );
    let files = json::list(files.iter().take(FILES).map(|(path, floor, sum)| {
        let text = [json::string(path), json::string(floor)];
        json::list(text.into_iter().chain(sum.values()))
    }));
    (floors, files)
}

pub fn read(pid: u32) -> String {
    let mappings = match memory::mappings(pid) {
        Ok(mappings) => mappings,
        Err(problem) => return json::object(&[("problem", json::string(problem))]),
    };
    let status = read_lossy(&format!("/proc/{pid}/status")).unwrap_or_default();
    let kib = |key: &str| {
        field(&status, key)
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let stat = read_lossy(&format!("/proc/{pid}/stat")).unwrap_or_default();
    // As always, the first field after the name is field 3.
    let fields: Vec<&str> = stat
        .rfind(')')
        .map(|end| stat[end + 1..].split_whitespace().collect())
        .unwrap_or_default();
    let faults = |at: usize| fields.get(at).unwrap_or(&"0").parse::<u64>().unwrap_or(0);
    let (floors, files) = describe(&mappings);
    let totals = [
        ("size", kib("VmSize")),
        ("resident", kib("VmRSS")),
        (
            "proportional",
            mappings.iter().map(|m| m.proportional_kib).sum(),
        ),
        ("swapped", kib("VmSwap")),
        ("peak", kib("VmHWM")),
        ("locked", kib("VmLck")),
        ("minorFaults", faults(7)),
        ("majorFaults", faults(9)),
    ];
    let totals: Vec<(&str, String)> = totals
        .into_iter()
        .map(|(name, n)| (name, n.to_string()))
        .collect();
    json::object(&[
        ("totals", json::object(&totals)),
        ("floors", floors),
        ("files", files),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapping(kind: Kind, permissions: &str, start: u64, size_kib: u64, name: &str) -> Mapping {
        Mapping {
            kind,
            permissions: permissions.to_string(),
            size_kib,
            resident_kib: 4,
            proportional_kib: 2,
            swap_kib: 0,
            start,
            name: name.to_string(),
        }
    }

    #[test]
    fn finds_thread_stacks_and_generated_code() {
        let mappings = [
            mapping(Kind::Anonymous, "---p", 0x1000, 4, ""),
            mapping(Kind::Anonymous, "rw-p", 0x2000, 8192, ""),
            // No guard below this one.
            mapping(Kind::Anonymous, "rw-p", 0x90_0000, 8192, ""),
            mapping(Kind::Anonymous, "r-xp", 0xa0_0000, 64, ""),
        ];
        let floors: Vec<&str> = (0..4).map(|i| floor(&mappings, i)).collect();
        assert_eq!(
            floors,
            [
                "other private memory",
                "thread stacks",
                "other private memory",
                "generated code"
            ]
        );
    }

    #[test]
    fn adds_up_files() {
        let mappings = [
            mapping(Kind::Libraries, "r-xp", 0x1000, 64, "/lib/a.so"),
            mapping(Kind::Libraries, "r--p", 0x20000, 64, "/lib/a.so"),
        ];
        let (floors, files) = describe(&mappings);
        assert_eq!(files, r#"[["/lib/a.so","libraries",8,4,128,0,2]]"#);
        assert!(floors.starts_with(r#"[["libraries","#));
    }

    #[test]
    fn reads_this_process() {
        let text = read(std::process::id());
        assert!(text.contains("program code") && text.contains("main stack"));
    }
}
