//! Anonymous mode: whatever tells who uses this computer, or where it is, is
//! replaced before it leaves the server, so the browser never has it.
//!
//! Every string that goes into an answer passes through `text`. What may hold
//! anything at all, such as the arguments of a command, is not searched but
//! left out: see `command`.
//!
//! The same thing gets the same made-up name for as long as neops runs, so
//! that the city can still tell one file or computer from another.

use std::borrow::Cow;
use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::process::read_lossy;

/// Set once at the start, before anything is read for the page.
static ACTIVE: OnceLock<Anonymizer> = OnceLock::new();

/// Switches anonymous mode on. `person` is the user who runs neops.
pub fn enable(person: u32) {
    let passwd = read_lossy("/etc/passwd").unwrap_or_default();
    let host = read_lossy("/proc/sys/kernel/hostname").unwrap_or_default();
    let _ = ACTIVE.set(Anonymizer::new(&passwd, host.trim(), person));
}

pub fn active() -> bool {
    ACTIVE.get().is_some()
}

/// `text` as it may be shown.
pub fn text(text: &str) -> Cow<'_, str> {
    match ACTIVE.get() {
        Some(anonymizer) => Cow::Owned(anonymizer.text(text)),
        None => Cow::Borrowed(text),
    }
}

/// A file name as the process gave it. One that does not say where it lies
/// would not be recognised as a path later on, so it is replaced right away.
pub fn relative(name: String) -> String {
    match ACTIVE.get() {
        Some(anonymizer) => anonymizer.relative(&name),
        None => name,
    }
}

/// A command line as it may be shown. Arguments can hold passwords, addresses
/// and names of every kind, so in anonymous mode only the process's name is
/// left, taken from the kernel rather than from the line.
pub fn command<'a>(line: &'a str, name: &str) -> Cow<'a, str> {
    if !active() {
        return Cow::Borrowed(line);
    }
    Cow::Owned(without_arguments(line, name))
}

fn without_arguments(line: &str, name: &str) -> String {
    if line.trim().contains(' ') {
        format!("{name} …")
    } else {
        name.to_string()
    }
}

/// Words the page relies on. A user of such a name gives nothing away by it,
/// and replacing it would break the page.
const OWN_WORDS: [&str; 18] = [
    "root", "user", "apps", "system", "desktop", "kernel", "file", "files", "network", "local",
    "pipe", "device", "other", "process", "read", "write", "warn", "note",
];

/// Folders that come with the system and say nothing about its user.
const PUBLIC: [&str; 10] = [
    "/usr/", "/lib/", "/lib32/", "/lib64/", "/bin/", "/sbin/", "/boot/", "/proc/", "/sys/",
    "/snap/",
];

/// Endings that say what kind of file it was. Any other might be a word worth
/// hiding.
const ENDINGS: [&str; 34] = [
    "txt", "log", "md", "pdf", "png", "jpg", "jpeg", "svg", "json", "xml", "yaml", "toml", "conf",
    "so", "db", "sqlite", "sock", "lock", "tmp", "cache", "dat", "bin", "py", "js", "rs", "zip",
    "gz", "tar", "mp3", "mp4", "odt", "docx", "xlsx", "pak",
];

const LOCK: &str = "neops-lesson.lock";

/// No more made-up names than this are kept.
const NAMES: usize = 50_000;

#[derive(Default)]
struct Given {
    names: HashMap<String, String>,
    /// How many of each kind.
    counts: HashMap<&'static str, usize>,
}

struct Anonymizer {
    /// Names to replace, lower case, the longest first.
    words: Vec<(String, String)>,
    /// What has been given which made-up name, and how many of each kind.
    given: Mutex<Given>,
}

impl Anonymizer {
    fn new(passwd: &str, host: &str, person: u32) -> Self {
        let mut words: Vec<(String, String)> = Vec::new();
        let mut add = |word: &str, shown: &str| {
            let word = word.trim().to_ascii_lowercase();
            let known = OWN_WORDS.contains(&word.as_str()) || words.iter().any(|w| w.0 == word);
            if word.len() >= 2 && !known {
                words.push((word, shown.to_string()));
            }
        };
        let mut others = 1;
        // The one who runs neops first, to be plain "user".
        let mut accounts: Vec<Vec<&str>> = passwd.lines().map(|l| l.split(':').collect()).collect();
        accounts.sort_by_key(|a| a.get(2).and_then(|u| u.parse().ok()) != Some(person));
        for account in accounts {
            let [name, _, uid, _, gecos, home, ..] = account[..] else {
                continue;
            };
            let Ok(uid) = uid.parse::<u32>() else {
                continue;
            };
            // Accounts of the system are the same everywhere.
            let human = uid == person || (1000..65534).contains(&uid);
            if !human || uid == 0 {
                continue;
            }
            let shown = if uid == person {
                "user".to_string()
            } else {
                others += 1;
                format!("user{others}")
            };
            add(name, &shown);
            add(home.rsplit('/').next().unwrap_or_default(), &shown);
            let full = gecos.split(',').next().unwrap_or_default();
            add(full, &shown);
            for part in full.split_whitespace().filter(|p| p.len() >= 4) {
                add(part, &shown);
            }
        }
        if host != "localhost" {
            add(host, "computer");
            add(host.split('.').next().unwrap_or_default(), "computer");
        }
        words.sort_by_key(|w| std::cmp::Reverse(w.0.len()));
        Anonymizer {
            words,
            given: Mutex::default(),
        }
    }

    /// The made-up name of `real`, such as `address-3`.
    fn alias(&self, kind: &'static str, real: &str) -> String {
        let mut given = self.given.lock().unwrap_or_else(PoisonError::into_inner);
        let key = format!("{kind} {real}");
        if let Some(found) = given.names.get(&key) {
            return found.clone();
        }
        if given.names.len() >= NAMES {
            return kind.to_string();
        }
        let count = given.counts.entry(kind).or_default();
        *count += 1;
        let name = format!("{kind}-{count}");
        given.names.insert(key, name.clone());
        name
    }

    fn relative(&self, name: &str) -> String {
        // Sockets may have an @ in front.
        if name.strip_prefix('@').unwrap_or(name).starts_with('/') {
            name.to_string()
        } else {
            self.file(name, name)
        }
    }

    /// The made-up name of a file, with its ending if that is a common one.
    fn file(&self, name: &str, whole: &str) -> String {
        // The lock of one lesson of the tutorial, which it has to know.
        if name.starts_with(LOCK) {
            return LOCK.to_string();
        }
        let alias = self.alias("hidden", whole);
        match name.rsplit_once('.') {
            Some((_, ending)) if ENDINGS.contains(&ending) => format!("{alias}.{ending}"),
            _ => alias,
        }
    }

    fn text(&self, text: &str) -> String {
        // From the first path on, spaces and all: it may well hold some.
        let bytes = text.as_bytes();
        let starts = |i: usize| {
            // Of several slashes, as in `file:///`, only the last counts.
            let before = || text[..i].trim_end_matches('/').bytes().next_back();
            bytes[i] == b'/'
                && bytes.get(i + 1).is_some_and(|&b| b != b'/' && b != b' ')
                && before().is_none_or(|b| b" \"'=(:,@[".contains(&b))
        };
        let Some(at) = (0..bytes.len()).find(|&i| starts(i)) else {
            return self.plain(text);
        };
        let (path, gone) = match text[at..].strip_suffix(" (deleted)") {
            Some(path) => (path, " (deleted)"),
            None => (&text[at..], ""),
        };
        format!("{}{}{gone}", self.plain(&text[..at]), self.path(path))
    }

    /// A path with everything below the system's own folders left out.
    fn path(&self, path: &str) -> String {
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let public = PUBLIC.iter().any(|p| path.starts_with(p)) && !path.starts_with("/usr/local/");
        let device = path.starts_with("/dev/")
            && !["disk", "mapper", "shm"].contains(parts.get(1).unwrap_or(&""));
        let setting = parts.first() == Some(&"etc") && parts.len() == 2;
        if parts.len() < 2 || public || device || setting {
            return self.plain(path);
        }
        // How many of the first folders still say something harmless.
        let kept = match parts[0] {
            "home" | "var" | "usr" | "etc" => 2,
            "tmp" | "run" | "opt" | "srv" | "mnt" | "media" | "root" | "dev" => 1,
            _ => 0,
        };
        let mut shown: Vec<String> = parts[..kept].iter().map(|p| self.plain(p)).collect();
        // An account that is called "user" already looks like a made-up one.
        if parts[0] == "home" && shown[1] == parts[1] && parts[1] != "user" {
            shown[1] = self.alias("user", parts[1]);
        }
        if parts.len() > kept {
            shown.push(self.file(parts[parts.len() - 1], path));
        }
        format!("/{}", shown.join("/"))
    }

    /// Text without a path: addresses, e-mail addresses and names.
    fn plain(&self, text: &str) -> String {
        let text = self.emails(text);
        let hex = |c: char| c.is_ascii_hexdigit() || c == ':' || c == '.';
        let text = replace_runs(&text, hex, |run| self.long_address(run));
        let digits = |c: char| c.is_ascii_digit() || c == '.';
        let text = replace_runs(&text, digits, |run| self.short_address(run));
        self.names(&text)
    }

    /// An IPv6 or hardware address.
    fn long_address(&self, run: &str) -> Option<String> {
        // A full stop or colon after it belongs to the sentence.
        let run = run.strip_suffix('.').unwrap_or(run);
        if run.matches(':').count() < 2 || !run.bytes().any(|b| b.is_ascii_digit()) {
            return None;
        }
        let parts: Vec<&str> = run.split(':').collect();
        if parts.len() == 6 && parts.iter().all(|p| p.len() == 2) {
            return Some(self.alias("mac", run));
        }
        let address: Ipv6Addr = run.parse().ok()?;
        if address.is_loopback() || address.is_unspecified() || address.is_multicast() {
            return None;
        }
        // An IPv4 address in disguise counts as what it is.
        if let Some(v4) = address.to_ipv4_mapped() {
            return Some(
                self.short_address(&v4.to_string())
                    .unwrap_or_else(|| run.to_string()),
            );
        }
        let first = address.segments()[0];
        let local = first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80;
        Some(self.alias(if local { "lan" } else { "address" }, run))
    }

    fn short_address(&self, run: &str) -> Option<String> {
        let trimmed = run.trim_end_matches('.');
        let address: Ipv4Addr = trimmed.parse().ok()?;
        // These are the same on every computer.
        if address.is_loopback()
            || address.is_unspecified()
            || address.is_broadcast()
            || address.is_multicast()
        {
            return None;
        }
        let local = address.is_private() || address.is_link_local();
        let name = self.alias(if local { "lan" } else { "address" }, trimmed);
        Some(format!("{name}{}", &run[trimmed.len()..]))
    }

    fn emails(&self, text: &str) -> String {
        let part = |c: char| c.is_ascii_alphanumeric() || "._%+-@".contains(c);
        replace_runs(text, part, |run| {
            let (name, domain) = run.split_once('@')?;
            let (_, last) = domain.trim_end_matches('.').rsplit_once('.')?;
            // Services of systemd look alike, as in `user@1000.service`.
            let unit = [
                "service", "socket", "scope", "slice", "timer", "mount", "target", "device", "path",
            ];
            let address = !name.is_empty()
                && last.len() >= 2
                && last.chars().all(|c| c.is_ascii_alphabetic())
                && !unit.contains(&last);
            address.then(|| self.alias("email", run))
        })
    }

    /// The names of users and of the computer, where they stand as words.
    fn names(&self, text: &str) -> String {
        let mut text = text.to_string();
        for (word, shown) in &self.words {
            let mut from = 0;
            // Lower casing ASCII keeps every byte where it is.
            while let Some(found) = text[from..].to_ascii_lowercase().find(word.as_str()) {
                let (start, end) = (from + found, from + found + word.len());
                let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
                if letter(text[..start].chars().next_back()) || letter(text[end..].chars().next()) {
                    from = end;
                } else {
                    text.replace_range(start..end, shown);
                    from = start + shown.len();
                }
            }
        }
        // Network cards that are named after their hardware address.
        replace_runs(&text, char::is_alphanumeric, |run| {
            let address = run
                .strip_prefix("enx")
                .or_else(|| run.strip_prefix("wlx"))?;
            (address.len() == 12 && address.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| format!("{}-{}", &run[..3], self.alias("mac", address)))
        })
    }
}

/// Replaces those runs of `member` characters for which `change` has
/// something. A run that goes on into a word, as in `core::fmt`, is left alone.
fn replace_runs(
    text: &str,
    member: impl Fn(char) -> bool,
    change: impl Fn(&str) -> Option<String>,
) -> String {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(&member) {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail.find(|c| !member(c)).unwrap_or(tail.len());
        let run = &tail[..end];
        let inside = word(out.chars().next_back()) || word(tail[end..].chars().next());
        match change(run).filter(|_| !inside) {
            Some(new) => out.push_str(&new),
            None => out.push_str(run),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/sh\n\
        mysql:x:110:118:MySQL:/nonexistent:/bin/false\n\
        bob:x:1001:1001::/home/bob:/bin/sh\n\
        jdoe:x:1000:1000:Jane Doering,,,:/home/jdoe:/bin/sh\n";

    fn anonymizer() -> Anonymizer {
        Anonymizer::new(PASSWD, "janes-laptop.example.org", 1000)
    }

    #[test]
    fn hides_who_and_which_computer() {
        let a = anonymizer();
        assert_eq!(a.text("jdoe"), "user");
        assert_eq!(a.text("bob"), "user2");
        assert_eq!(a.text("Runs as jdoe."), "Runs as user.");
        assert_eq!(a.text("Jane's Stick"), "user's Stick");
        assert_eq!(a.text("JANES-LAPTOP"), "computer");
        // Not inside other words, and the system's own accounts stay.
        assert_eq!(a.text("bobbin mysql root"), "bobbin mysql root");
    }

    #[test]
    fn hides_addresses_and_tells_them_apart() {
        let a = anonymizer();
        assert_eq!(a.text("tcp 93.184.216.34:443"), "tcp address-1:443");
        assert_eq!(a.text("198.51.100.7"), "address-2");
        assert_eq!(a.text("93.184.216.34"), "address-1");
        assert_eq!(a.text("192.168.1.20 → 10.0.0.1."), "lan-1 → lan-2.");
        assert_eq!(a.text("[2001:db8::42]:443"), "[address-3]:443");
        assert_eq!(a.text("fe80::1c2b:3aff:fe4d:5e6f"), "lan-3");
        assert_eq!(a.text("::ffff:192.168.1.20"), "lan-1");
        assert_eq!(a.text("aa:bb:cc:00:11:22"), "mac-1");
        assert_eq!(a.text("enx0a1b2c3d4e5f"), "enx-mac-2");
        assert_eq!(a.text("mail jane@example.org"), "mail email-1");
        // The same everywhere, or no address at all.
        for same in [
            "127.0.0.1:8765",
            "0.0.0.0",
            "::1",
            "core::fmt::Write",
            "<a as core::add::Add>::add",
            "user@1000.service",
            "12:34:56",
            "version 1.2.3",
            "enp0s31f6",
        ] {
            assert_eq!(a.text(same), same);
        }
    }

    #[test]
    fn hides_files_but_not_what_the_system_brings() {
        let a = anonymizer();
        assert_eq!(
            a.text("/home/jdoe/Tax returns/2025 final.pdf"),
            "/home/user/hidden-1.pdf"
        );
        assert_eq!(a.text("/home/jdoe"), "/home/user");
        assert_eq!(a.text("/home/user"), "/home/user");
        assert_eq!(a.text("/home/stranger/x"), "/home/user-1/hidden-2");
        assert_eq!(a.text("/tmp/acme-merger/plan.secretword"), "/tmp/hidden-3");
        assert_eq!(a.text("socket /run/user/1000/bus"), "socket /run/hidden-4");
        assert_eq!(
            a.text("/etc/NetworkManager/system-connections/HomeWifi"),
            "/etc/NetworkManager/hidden-5"
        );
        assert_eq!(a.text("/var/lib/mysql/clients.db"), "/var/lib/hidden-6.db");
        assert_eq!(a.text("/usr/local/acme/secret"), "/usr/local/hidden-7");
        assert_eq!(a.text("/tmp/x/y (deleted)"), "/tmp/hidden-8 (deleted)");
        assert_eq!(a.text("/AcmeData/q3/plan"), "/hidden-9");
        assert_eq!(
            a.text("file:///home/jdoe/a b.txt"),
            "file:///home/user/hidden-10.txt"
        );
        assert_eq!(a.text("https://intranet.acme/x"), "https://hidden-11");
        assert_eq!(
            a.text("flock /run/user/1000/neops-lesson.lock sleep 60"),
            "flock /run/neops-lesson.lock"
        );
        // Names that do not say where they lie.
        assert_eq!(a.relative("salaries.xlsx"), "hidden-12.xlsx");
        assert_eq!(a.relative("@acme-secret"), "hidden-13");
        assert_eq!(a.relative("@/tmp/.X11-unix/X0"), "@/tmp/.X11-unix/X0");
        for same in ["/usr/lib/libc.so.6", "/etc/hostname", "/dev/pts/0", "B/s"] {
            assert_eq!(a.text(same), same);
        }
    }

    #[test]
    fn leaves_out_arguments() {
        assert_eq!(
            without_arguments("mysql -pHunter2 --host db.acme", "mysql"),
            "mysql …"
        );
        assert_eq!(without_arguments("/home/x/bin/tool", "tool"), "tool");
        assert!(!active(), "tests must not switch it on for each other");
    }
}
