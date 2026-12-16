//! The names of functions, from the program files themselves and, for root,
//! from the kernel's list. The files are whatever a process has loaded, so
//! nothing in them is trusted.

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;

const O_NONBLOCK: i32 = 0o4000;
/// No table of names is larger than this, nor are all of one file together.
const SECTION: u64 = 128 << 20;
/// Longer names are not decoded.
const LONGEST: usize = 1024;
/// How much work decoding one name may take.
const STEPS: u32 = 500;

/// A part of the file that is loaded, and where it expects to be.
struct Load {
    offset: u64,
    address: u64,
    size: u64,
}

struct Symbol {
    address: u64,
    size: u64,
    /// Where its name starts in `names`.
    name: usize,
}

/// The functions of a program or library.
#[derive(Default)]
pub struct Elf {
    loads: Vec<Load>,
    symbols: Vec<Symbol>,
    names: Vec<u8>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

fn read_at(file: &mut (impl Read + Seek), offset: u64, length: u64) -> Option<Vec<u8>> {
    if length > SECTION {
        return None;
    }
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == length).then_some(bytes)
}

/// Where the names are that were taken out of a program or library, if the
/// package with them is installed.
const DEBUG: &str = "/usr/lib/debug/.build-id";

/// The functions of the file at `path`, if it is one that can be run.
pub fn load(path: &str) -> Option<Elf> {
    let (mut elf, id) = parse_file(path)?;
    if let Some((first, rest)) = id.split_first() {
        let rest: String = rest.iter().map(|b| format!("{b:02x}")).collect();
        if let Some((debug, _)) = parse_file(&format!("{DEBUG}/{first:02x}/{rest}.debug")) {
            elf.add(debug);
        }
    }
    Some(elf)
}

/// The content of the note that tells builds apart.
fn build_id(mut notes: &[u8]) -> Option<&[u8]> {
    loop {
        let name = u32_at(notes, 0)? as usize;
        let length = u32_at(notes, 4)? as usize;
        let start = 12usize.checked_add(name.checked_next_multiple_of(4)?)?;
        let content = notes.get(start..start.checked_add(length)?)?;
        if u32_at(notes, 8)? == 3 && notes.get(12..16)? == b"GNU\0" {
            return Some(content);
        }
        notes = notes.get(start.checked_add(length.checked_next_multiple_of(4)?)?..)?;
    }
}

fn parse_file(path: &str) -> Option<(Elf, Vec<u8>)> {
    // Not to hang on a pipe that somebody put there.
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    Elf::parse(&mut file)
}

impl Elf {
    /// Takes over the names of another file for the same code.
    fn add(&mut self, other: Elf) {
        let base = self.names.len();
        self.names.extend(other.names);
        self.symbols.extend(other.symbols.into_iter().map(|mut s| {
            s.name += base;
            s
        }));
        self.sort();
    }

    fn sort(&mut self) {
        self.symbols.sort_by_key(|s| (s.address, u64::MAX - s.size));
        self.symbols.dedup_by_key(|s| s.address);
    }

    /// Reads a 64-bit ELF file, and its build id if it has one.
    fn parse(file: &mut (impl Read + Seek)) -> Option<(Elf, Vec<u8>)> {
        let header = read_at(file, 0, 64)?;
        if header.get(..6)? != b"\x7fELF\x02\x01" {
            return None;
        }
        let mut elf = Elf::default();

        let entry = u64::from(u16_at(&header, 54)?);
        let table = read_at(
            file,
            u64_at(&header, 32)?,
            entry * u64::from(u16_at(&header, 56)?),
        )?;
        for part in table.chunks_exact(entry.max(56) as usize) {
            // Those that are loaded into memory.
            if u32_at(part, 0)? == 1 {
                elf.loads.push(Load {
                    offset: u64_at(part, 8)?,
                    address: u64_at(part, 16)?,
                    size: u64_at(part, 32)?,
                });
            }
        }

        let entry = u64::from(u16_at(&header, 58)?);
        let table = read_at(
            file,
            u64_at(&header, 40)?,
            entry * u64::from(u16_at(&header, 60)?),
        )?;
        let sections: Vec<&[u8]> = table.chunks_exact(entry.max(64) as usize).collect();
        let content = |file: &mut _, section: &[u8]| {
            read_at(file, u64_at(section, 24)?, u64_at(section, 32)?)
        };
        let mut id = Vec::new();
        for section in &sections {
            let kind = u32_at(section, 4)?;
            // Notes; debug files have the same build id.
            if kind == 7 && id.is_empty() {
                if let Some(found) = content(file, section).as_deref().and_then(build_id) {
                    id = found.to_vec();
                }
            }
            // The full table of names, or the one for other files to link to.
            if !matches!(kind, 2 | 11) {
                continue;
            }
            // A file may claim the same large table again and again.
            if elf.names.len() as u64 > SECTION {
                break;
            }
            let strings = sections.get(u32_at(section, 40)? as usize)?;
            let base = elf.names.len();
            elf.names.extend(content(file, strings)?);
            elf.names.push(0);
            for symbol in content(file, section)?.as_chunks::<24>().0 {
                let address = u64_at(symbol, 8)?;
                let size = u64_at(symbol, 16)?;
                let name = base + u32_at(symbol, 0)? as usize;
                // These two have no size and would seem to reach over the
                // table of jumps into libraries that follows them.
                let empty = size == 0
                    && elf
                        .names
                        .get(name..)
                        .is_some_and(|n| n.starts_with(b"_init\0") || n.starts_with(b"_fini\0"));
                let function = matches!(symbol[4] & 0xf, 2 | 10) && !empty;
                if function && u16_at(symbol, 6)? != 0 && address != 0 {
                    elf.symbols.push(Symbol {
                        address,
                        size,
                        name,
                    });
                }
            }
        }
        elf.sort();
        Some((elf, id))
    }

    /// The function at this place in the file.
    pub fn at(&self, offset: u64) -> Option<String> {
        let load = self
            .loads
            .iter()
            .find(|l| offset >= l.offset && offset - l.offset < l.size)?;
        let address = (offset - load.offset).checked_add(load.address)?;
        let after = self.symbols.partition_point(|s| s.address <= address);
        let symbol = self.symbols.get(after.checked_sub(1)?)?;
        // Past its end lies something without a name.
        if symbol.size > 0 && address - symbol.address >= symbol.size {
            return None;
        }
        let name = self.names.get(symbol.name..)?.split(|&b| b == 0).next()?;
        (!name.is_empty()).then(|| demangle(&String::from_utf8_lossy(name)))
    }
}

/// The kernel's functions. Only root is told where they are.
#[derive(Default)]
pub struct Kernel(Vec<(u64, String)>);

fn parse_kernel(text: &str) -> Kernel {
    let mut found: Vec<(u64, String)> = text
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let address = u64::from_str_radix(words.next()?, 16).ok()?;
            let code = matches!(words.next()?, "t" | "T" | "w" | "W");
            (code && address != 0).then(|| Some((address, words.next()?.to_string())))?
        })
        .collect();
    found.sort_by_key(|f| f.0);
    Kernel(found)
}

impl Kernel {
    pub fn read() -> Kernel {
        parse_kernel(&std::fs::read_to_string("/proc/kallsyms").unwrap_or_default())
    }

    pub fn at(&self, address: u64) -> Option<&str> {
        let after = self.0.partition_point(|f| f.0 <= address);
        Some(&self.0.get(after.checked_sub(1)?)?.1)
    }
}

/// A name the way it was written in the source, as far as we can tell. C++
/// and Rust encode the path of a function in it.
pub fn demangle(name: &str) -> String {
    // Versions of library functions, such as `memcpy@@GLIBC_2.14`.
    let name = name.split('@').next().unwrap_or(name);
    if name.len() > LONGEST {
        return name.chars().take(LONGEST).collect();
    }
    let found = if let Some(rest) = name.strip_prefix("_R") {
        rust(rest.as_bytes())
    } else if let Some(rest) = name.strip_prefix("_Z") {
        nested(rest.as_bytes())
    } else {
        None
    };
    found.unwrap_or_else(|| name.to_string())
}

/// A length followed by that many characters. `separated` allows the
/// underscore that Rust sets between, if the name starts like a number or with
/// an underscore itself.
fn identifier(bytes: &[u8], at: &mut usize, separated: bool) -> Option<String> {
    let mut length = 0usize;
    let start = *at;
    while let Some(digit @ b'0'..=b'9') = bytes.get(*at) {
        length = length
            .checked_mul(10)?
            .checked_add(usize::from(digit - b'0'))?;
        *at += 1;
        if length == 0 {
            break;
        }
    }
    if start == *at {
        return None;
    }
    if separated && bytes.get(*at) == Some(&b'_') {
        *at += 1;
    }
    let text = bytes.get(*at..at.checked_add(length)?)?;
    *at += length;
    Some(String::from_utf8_lossy(text).into_owned())
}

/// Passes over the arguments of a template.
fn skip_arguments(bytes: &[u8], at: &mut usize) -> Option<()> {
    let mut depth = 0;
    loop {
        match *bytes.get(*at)? {
            b'0'..=b'9' => {
                identifier(bytes, at, false)?;
                continue;
            }
            b'I' | b'N' | b'X' | b'F' | b'J' => depth += 1,
            b'E' => depth -= 1,
            // A constant, up to its end.
            b'L' => *at += bytes[*at..].iter().position(|&b| b == b'E')?,
            // A reference to a part seen before.
            b'S' => match bytes.get(*at + 1)? {
                b'0'..=b'9' | b'A'..=b'Z' | b'_' => {
                    *at += bytes[*at..].iter().position(|&b| b == b'_')?;
                }
                _ => *at += 1,
            },
            b'T' => *at += bytes[*at..].iter().position(|&b| b == b'_')?,
            _ => {}
        }
        *at += 1;
        if depth == 0 {
            return Some(());
        }
    }
}

/// The operators, by the two letters that stand for them.
const OPERATORS: [(&str, &str); 24] = [
    ("nw", " new"),
    ("na", " new[]"),
    ("dl", " delete"),
    ("da", " delete[]"),
    ("aS", "="),
    ("pl", "+"),
    ("mi", "-"),
    ("ml", "*"),
    ("dv", "/"),
    ("eq", "=="),
    ("ne", "!="),
    ("lt", "<"),
    ("gt", ">"),
    ("le", "<="),
    ("ge", ">="),
    ("ls", "<<"),
    ("rs", ">>"),
    ("pL", "+="),
    ("mI", "-="),
    ("cl", "()"),
    ("ix", "[]"),
    ("pt", "->"),
    ("pp", "++"),
    ("mm", "--"),
];

fn operator(bytes: &[u8], at: usize) -> Option<String> {
    let code = bytes.get(at..at + 2)?;
    let found = OPERATORS.iter().find(|o| o.0.as_bytes() == code)?;
    Some(format!("operator{}", found.1))
}

/// The path in a name of C++ or older Rust, after `_Z`.
fn nested(bytes: &[u8]) -> Option<String> {
    // A step between a call through a table and the function it leads to.
    if let [b'T', b'h' | b'v', rest @ ..] = bytes {
        let mut rest = rest;
        while let [b'n' | b'0'..=b'9' | b'_', tail @ ..] = rest {
            rest = tail;
        }
        return nested(rest);
    }
    let mut at = 0;
    if bytes.first() != Some(&b'N') {
        // A plain function: in `std` or only seen in its own file.
        let inside = bytes.starts_with(b"St");
        at += if inside { 2 } else { 0 };
        at += usize::from(bytes.get(at) == Some(&b'L'));
        let name = identifier(bytes, &mut at, false).or_else(|| operator(bytes, at))?;
        return Some(if inside { format!("std::{name}") } else { name });
    }
    at = 1;
    let mut parts: Vec<String> = Vec::new();
    loop {
        match *bytes.get(at)? {
            b'0'..=b'9' => parts.push(identifier(bytes, &mut at, false)?),
            b'E' => break,
            b'I' => skip_arguments(bytes, &mut at)?,
            b'r' | b'V' | b'K' | b'R' | b'O' | b'L' => at += 1,
            b'S' => {
                if bytes.get(at + 1) == Some(&b't') {
                    parts.push("std".to_string());
                    at += 2;
                } else if let Some(b'a' | b'b' | b's' | b'i' | b'o' | b'd') = bytes.get(at + 1) {
                    parts.push("std".to_string());
                    at += 2;
                } else {
                    at += bytes[at..].iter().position(|&b| b == b'_')? + 1;
                }
            }
            kind @ (b'C' | b'D') if bytes.get(at + 1).is_some_and(u8::is_ascii_digit) => {
                let last = parts.last()?.clone();
                parts.push(if kind == b'D' {
                    format!("~{last}")
                } else {
                    last
                });
                at += 2;
            }
            _ => {
                parts.push(operator(bytes, at).unwrap_or_else(|| "operator".to_string()));
                break;
            }
        }
    }
    // Rust ends with a number to tell versions apart.
    let hash = |p: &String| {
        p.len() == 17 && p.starts_with('h') && p[1..].bytes().all(|b| b.is_ascii_hexdigit())
    };
    if parts.last().is_some_and(hash) {
        parts.pop();
    }
    (!parts.is_empty()).then(|| {
        parts
            .iter()
            .map(|p| unescape(p))
            .collect::<Vec<_>>()
            .join("::")
    })
}

/// Older Rust writes signs that names may not have between dollar signs.
fn unescape(part: &str) -> String {
    let mut text = part
        .strip_prefix("_$")
        .map_or_else(|| part.to_string(), |rest| format!("${rest}"));
    if !text.contains('$') && !text.contains("..") {
        return text;
    }
    for (code, sign) in [
        ("$LT$", "<"),
        ("$GT$", ">"),
        ("$u20$", " "),
        ("$u27$", "'"),
        ("$u5b$", "["),
        ("$u5d$", "]"),
        ("$u7b$", "{"),
        ("$u7d$", "}"),
        ("$RF$", "&"),
        ("$BP$", "*"),
        ("$LP$", "("),
        ("$RP$", ")"),
        ("$C$", ","),
        ("..", "::"),
    ] {
        text = text.replace(code, sign);
    }
    text
}

/// The names of newer Rust, after `_R`: only the path, without the types that
/// generic functions were made for.
struct Rust<'a> {
    bytes: &'a [u8],
    at: usize,
    depth: u32,
    /// References to earlier parts could otherwise multiply without end.
    steps: u32,
}

impl Rust<'_> {
    fn eat(&mut self, byte: u8) -> bool {
        let found = self.bytes.get(self.at) == Some(&byte);
        self.at += usize::from(found);
        found
    }

    /// A number in base 62 that ends with an underscore.
    fn base62(&mut self) -> Option<usize> {
        let mut value = 0usize;
        if self.eat(b'_') {
            return Some(0);
        }
        loop {
            let digit = match *self.bytes.get(self.at)? {
                b @ b'0'..=b'9' => b - b'0',
                b @ b'a'..=b'z' => b - b'a' + 10,
                b @ b'A'..=b'Z' => b - b'A' + 36,
                b'_' => break,
                _ => return None,
            };
            value = value.checked_mul(62)?.checked_add(usize::from(digit))?;
            self.at += 1;
        }
        self.at += 1;
        value.checked_add(1)
    }

    fn name(&mut self) -> Option<String> {
        if self.eat(b's') {
            self.base62()?;
        }
        self.eat(b'u');
        identifier(self.bytes, &mut self.at, true)
    }

    /// Reads at an earlier place and comes back.
    fn back<T>(&mut self, read: impl Fn(&mut Self) -> Option<T>) -> Option<T> {
        let to = self.base62()?;
        // Only backwards, so that it ends.
        if to + 1 >= self.at {
            return None;
        }
        let here = std::mem::replace(&mut self.at, to);
        let found = read(self);
        self.at = here;
        found
    }

    fn path(&mut self) -> Option<String> {
        self.depth += 1;
        self.steps += 1;
        if self.depth > 40 || self.steps > STEPS {
            return None;
        }
        let tag = *self.bytes.get(self.at)?;
        self.at += 1;
        let found = match tag {
            b'C' => self.name(),
            b'N' => {
                let space = *self.bytes.get(self.at)?;
                self.at += 1;
                let inside = self.path()?;
                let name = self.name()?;
                Some(match (space, name.is_empty()) {
                    (b'C', _) => format!("{inside}::{{closure}}"),
                    (_, true) => inside,
                    _ => format!("{inside}::{name}"),
                })
            }
            // The methods of a type, of a trait for a type, or a trait's own.
            b'M' | b'X' | b'Y' => {
                if tag != b'Y' {
                    if self.eat(b's') {
                        self.base62()?;
                    }
                    self.path()?;
                }
                let of = self.kind()?;
                Some(if tag == b'M' {
                    of
                } else {
                    format!("<{of} as {}>", self.path()?)
                })
            }
            b'I' => {
                let name = self.path()?;
                while !self.eat(b'E') {
                    self.argument()?;
                }
                Some(name)
            }
            b'B' => self.back(Self::path),
            _ => None,
        };
        self.depth -= 1;
        found
    }

    fn argument(&mut self) -> Option<()> {
        if self.eat(b'L') {
            self.base62()?;
        } else if self.eat(b'K') {
            self.constant()?;
        } else {
            self.kind()?;
        }
        Some(())
    }

    fn constant(&mut self) -> Option<()> {
        if self.eat(b'B') {
            self.base62()?;
        } else if !self.eat(b'p') {
            self.kind()?;
            self.eat(b'n');
            let end = self.bytes.get(self.at..)?.iter().position(|&b| b == b'_')?;
            self.at += end + 1;
        }
        Some(())
    }

    /// A type.
    fn kind(&mut self) -> Option<String> {
        self.depth += 1;
        self.steps += 1;
        if self.depth > 40 || self.steps > STEPS {
            return None;
        }
        let tag = *self.bytes.get(self.at)?;
        self.at += 1;
        let basic = match tag {
            b'a' => "i8",
            b'b' => "bool",
            b'c' => "char",
            b'd' => "f64",
            b'e' => "str",
            b'f' => "f32",
            b'h' => "u8",
            b'i' => "isize",
            b'j' => "usize",
            b'l' => "i32",
            b'm' => "u32",
            b'n' => "i128",
            b'o' => "u128",
            b's' => "i16",
            b't' => "u16",
            b'u' => "()",
            b'v' => "...",
            b'x' => "i64",
            b'y' => "u64",
            b'z' => "!",
            b'p' => "_",
            _ => "",
        };
        let found = if !basic.is_empty() {
            Some(basic.to_string())
        } else {
            match tag {
                b'A' => {
                    let of = self.kind()?;
                    self.constant()?;
                    Some(format!("[{of}]"))
                }
                b'S' => Some(format!("[{}]", self.kind()?)),
                b'T' => {
                    while !self.eat(b'E') {
                        self.kind()?;
                    }
                    Some("(..)".to_string())
                }
                b'R' | b'Q' => {
                    if self.eat(b'L') {
                        self.base62()?;
                    }
                    Some(format!("&{}", self.kind()?))
                }
                b'P' | b'O' => Some(format!("*{}", self.kind()?)),
                // Functions and trait objects: their parts do not matter here.
                b'F' => {
                    if self.eat(b'G') {
                        self.base62()?;
                    }
                    self.eat(b'U');
                    if self.eat(b'K') && !self.eat(b'C') {
                        self.name()?;
                    }
                    while !self.eat(b'E') {
                        self.kind()?;
                    }
                    self.kind()?;
                    Some("fn".to_string())
                }
                b'D' => {
                    if self.eat(b'G') {
                        self.base62()?;
                    }
                    let mut first = None;
                    while !self.eat(b'E') {
                        let name = self.path()?;
                        first.get_or_insert(name);
                        while self.eat(b'p') {
                            self.name()?;
                            self.kind()?;
                        }
                    }
                    if !self.eat(b'L') {
                        return None;
                    }
                    self.base62()?;
                    Some(format!("dyn {}", first.unwrap_or_default()))
                }
                b'B' => self.back(Self::kind),
                _ => {
                    self.at -= 1;
                    self.path()
                }
            }
        };
        self.depth -= 1;
        found
    }
}

fn rust(bytes: &[u8]) -> Option<String> {
    Rust {
        bytes,
        at: 0,
        depth: 0,
        steps: 0,
    }
    .path()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_names() {
        for (mangled, plain) in [
            ("memcpy@@GLIBC_2.14", "memcpy"),
            ("_ZN3foo3barEv", "foo::bar"),
            ("_ZN3FooC1Ei", "Foo::Foo"),
            (
                "_ZNSt6vectorIiSaIiEE9push_backERKi",
                "std::vector::push_back",
            ),
            (
                "_ZN4core3ptr13drop_in_place17h0123456789abcdefE",
                "core::ptr::drop_in_place",
            ),
            (
                "_ZN27_$LT$T$u20$as$u20$Debug$GT$3fmt17h0123456789abcdefE",
                "<T as Debug>::fmt",
            ),
            ("_Z5printPKc", "print"),
            ("_ZdaPv", "operator delete[]"),
            ("_ZSt9terminatev", "std::terminate"),
            ("_ZNSsaSERKSs", "std::operator="),
            ("_ZThn8_N3foo3barEv", "foo::bar"),
            ("_RNvCs1234_5neops4main", "neops::main"),
            ("_RNvCs1234_5neops2_4x", "neops::4x"),
            ("_RNCNvCs1234_5neops4main0B3_", "neops::main::{closure}"),
            (
                "_RNCNCNvCs1234_5neops4main00B5_",
                "neops::main::{closure}::{closure}",
            ),
            ("_RINvNtC3std3mem4swaplEB2_", "std::mem::swap"),
            ("_ZN", "_ZN"),
            ("_R", "_R"),
        ] {
            assert_eq!(demangle(mangled), plain, "{mangled}");
        }
    }

    #[test]
    fn survives_nonsense() {
        for bytes in [
            "_ZN99999999999999999999x",
            "_ZNI",
            "_RB_",
            "_RNvB0_1a",
            "_ZN3fo",
        ] {
            demangle(bytes);
        }
        let mut junk = std::io::Cursor::new(b"\x7fELF\x02\x01".repeat(40));
        Elf::parse(&mut junk);
    }

    #[test]
    fn reads_the_kernels_list() {
        let kernel = parse_kernel(
            "ffff0200 T second\nffff0100 t first\nffff0150 D data\n0000000000000000 T hidden\n",
        );
        assert_eq!(kernel.at(0xffff_01ff), Some("first"));
        assert_eq!(kernel.at(0xffff_0200), Some("second"));
        assert_eq!(kernel.at(1), None);
    }

    #[test]
    fn reads_the_build_id() {
        let mut notes = Vec::new();
        for (kind, content) in [(1u32, [9, 9, 9, 9]), (3, [0xab, 1, 2, 3])] {
            for word in [4, 4, kind] {
                notes.extend(word.to_le_bytes());
            }
            notes.extend(b"GNU\0");
            notes.extend(content);
        }
        assert_eq!(build_id(&notes), Some(&[0xab, 1, 2, 3][..]));
        assert_eq!(build_id(&notes[..10]), None);
    }

    #[test]
    fn finds_its_own_functions() {
        let elf = load("/proc/self/exe").unwrap();
        assert!(!elf.loads.is_empty());
        assert!(elf
            .symbols
            .iter()
            .any(|s| elf.names[s.name..].starts_with(b"main\0")));
    }
}
