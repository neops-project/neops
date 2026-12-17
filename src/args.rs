//! The command line, in the three ways `ps` accepts it: `-ef`, `aux` and
//! `--pid=1`, besides neops's own long options.

use std::collections::VecDeque;

use crate::columns::{self, Column, Format, Key, Order};
use crate::select::{self, Selection};
use crate::serve;
use crate::table::{Headers, Threads, Tree, Width};
use crate::Sort;

#[derive(Debug, Clone)]
pub struct Options {
    pub select: Selection,
    /// `None` if no option chose the columns.
    pub format: Option<Format>,
    pub order: Vec<Order>,
    /// The order of the task manager; `None` if the user did not choose one.
    pub sort: Option<Sort>,
    pub tree: Tree,
    pub threads: Threads,
    /// `lwp` for `-L` or `spid` for `-T`: the column with the thread numbers.
    pub thread_column: Option<&'static str>,
    pub headers: Headers,
    pub width: Width,
    /// `c`: commands by their name, without arguments.
    pub true_names: bool,
    pub live: bool,
    /// Start the task manager in the live web.
    pub web: bool,
    pub web_check: bool,
    /// Serve the city to a browser.
    pub serve: bool,
    /// Hide what tells who and where from the city.
    pub anonymous: bool,
    pub port: u16,
    pub no_mouse: bool,
    pub compact: bool,
    pub color: bool,
    pub help: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            select: Selection::default(),
            format: None,
            order: Vec::new(),
            sort: None,
            tree: Tree::None,
            threads: Threads::None,
            thread_column: None,
            headers: Headers::Once,
            width: Width::Screen,
            true_names: false,
            live: false,
            web: false,
            web_check: false,
            serve: false,
            anonymous: false,
            port: serve::DEFAULT_PORT,
            no_mouse: false,
            compact: false,
            color: true,
            help: false,
        }
    }
}

impl Options {
    /// The order of the task manager's table.
    pub fn sorting(&self) -> Sort {
        // A live table is most useful with the busiest processes on top.
        let default = if self.live && self.tree == Tree::None {
            Sort::Cpu
        } else {
            Sort::Pid
        };
        self.sort.unwrap_or(default)
    }

    /// The columns of a `ps` format, with what other options change about them.
    pub fn columns(&self) -> Vec<Column> {
        let format = self.format.clone().unwrap_or(Format::Default);
        let mut columns = format.columns();
        if matches!(format, Format::Custom(_)) {
            return columns;
        }
        let long = matches!(format, Format::Long { .. });
        // A BSD option beside `-f` or `-l` changes how `ps` shows time and
        // command.
        if self.select.bsd && (long || format == Format::Full) {
            for column in &mut columns {
                let other = match column.key {
                    Key::Time => Column::named("bsdtime"),
                    Key::Comm => Column::named("cmd"),
                    _ => None,
                };
                if let Some(other) = other {
                    *column = other;
                }
            }
            if format == Format::Full {
                insert(&mut columns, "stat", Key::Tty);
            }
        }
        if let Some(name) = self.thread_column {
            let lwp = name == "lwp";
            let after_parent = long || matches!(format, Format::Full | Format::BsdLong);
            let after = if lwp && after_parent {
                Key::Ppid
            } else {
                Key::Pid
            };
            insert(&mut columns, name, after);
            // `-L` also counts the threads in the two wide formats.
            match format {
                Format::Full if lwp => insert(&mut columns, "nlwp", Key::C),
                Format::User if lwp => insert(&mut columns, "nlwp", Key::Cpu),
                _ => {}
            }
        }
        columns
    }
}

/// Puts the column called `name` behind the one that shows `after`.
fn insert(columns: &mut Vec<Column>, name: &str, after: Key) {
    let at = columns.iter().position(|c| c.key == after);
    if let (Some(at), Some(column)) = (at, Column::named(name)) {
        columns.insert(at + 1, column);
    }
}

/// Options of `ps` that neops knows about but does not have yet.
const LATER_SHORT: &str = "jsgGadUNMZFOVqSDcn";
const LATER_BSD: &str = "rgeZvOLjsXSnV";
const LATER_LONG: [&str; 10] = [
    "sid",
    "group",
    "Group",
    "User",
    "deselect",
    "context",
    "cumulative",
    "rows",
    "lines",
    "version",
];

fn later(option: &str) -> String {
    format!("neops does not support '{option}' yet (see docs/ROADMAP.md)")
}

/// The items of a list that is separated by commas or blanks.
fn items(list: &str) -> impl Iterator<Item = &str> {
    list.split([',', ' ']).filter(|item| !item.is_empty())
}

/// What is collected while reading the arguments.
struct Parser<'a> {
    options: Options,
    /// The users there are, by name.
    users: &'a dyn Fn(&str) -> Option<u32>,
    custom: Vec<Column>,
    full: bool,
    user_format: bool,
    /// `-l`, `-y` and `l`.
    long: bool,
    long_rss: bool,
    bsd_long: bool,
    /// `-L`, `-T`, `H` and `m`.
    lwp: bool,
    spid: bool,
    as_processes: bool,
    under_processes: bool,
    /// How often `w` was given.
    wide: u8,
}

/// Process numbers from a list.
fn numbers(list: &str) -> Result<Vec<u32>, String> {
    let syntax = "process ID list syntax error";
    let numbers: Vec<u32> = items(list)
        .map(|item| item.parse().map_err(|_| syntax))
        .collect::<Result<_, _>>()?;
    match numbers.as_slice() {
        [] => Err(syntax.into()),
        found if found.contains(&0) => Err("process ID out of range".into()),
        _ => Ok(numbers),
    }
}

/// The argument after an option whose value may be left out.
fn optional(left: &str, rest: &mut VecDeque<String>) -> Option<String> {
    if !left.is_empty() {
        return Some(left.to_string());
    }
    let value = rest
        .front()
        .is_some_and(|a| a == "-" || !a.starts_with('-'));
    rest.pop_front_if(|_| value)
}

impl Parser<'_> {
    fn pids(&mut self, list: &str) -> Result<(), String> {
        self.options.select.pids.extend(numbers(list)?);
        Ok(())
    }

    fn names(&mut self, list: &str) -> Result<(), String> {
        let names = items(list).map(|name| name.as_bytes().to_vec());
        self.options.select.names.extend(names);
        Ok(())
    }

    /// `-t`, `t` and `--tty`; without a value they mean this terminal.
    fn terminals(&mut self, list: Option<String>) -> Result<(), String> {
        let Some(list) = list else {
            self.options.select.own_tty = true;
            return Ok(());
        };
        for item in items(&list) {
            let number = select::terminal_number(item).ok_or("TTY could not be found")?;
            self.options.select.ttys.push(number);
        }
        Ok(())
    }

    fn user_list(&mut self, list: &str) -> Result<(), String> {
        for item in items(list) {
            let uid = (self.users)(item).or_else(|| item.parse().ok());
            let uid = uid.ok_or_else(|| format!("user name does not exist: '{item}'"))?;
            self.options.select.users.push(uid);
        }
        Ok(())
    }

    /// `-o`: names with optional headers, such as `pid,comm=NAME`.
    fn format(&mut self, list: &str) -> Result<(), String> {
        for item in items(list) {
            let (name, header) = match item.split_once('=') {
                Some((name, header)) => (name, Some(header)),
                None => (item, None),
            };
            let column = Column::named(name)
                .ok_or_else(|| format!("unknown user-defined format specifier \"{name}\""))?;
            self.custom.push(match header {
                Some(header) => column.titled(header),
                None => column,
            });
        }
        Ok(())
    }

    fn sort(&mut self, list: &str) -> Result<(), String> {
        let orders = columns::orders(list);
        let orders = orders.ok_or_else(|| format!("unknown sort specifier in '{list}'"))?;
        self.options.order.extend(orders);
        Ok(())
    }

    /// A long option such as `--pid=1`.
    fn long(
        &mut self,
        name: &str,
        attached: Option<&str>,
        rest: &mut VecDeque<String>,
    ) -> Result<(), String> {
        let mut value = |what: &str| {
            attached
                .map(str::to_string)
                .or_else(|| rest.pop_front())
                .ok_or_else(|| format!("--{name} needs {what}"))
        };
        let o = &mut self.options;
        match name {
            "all" => o.select.all = true,
            "tree" | "forest" => o.tree = Tree::Branches,
            "live" => o.live = true,
            "web" => (o.live, o.web) = (true, true),
            "web-check" => o.web_check = true,
            "serve" => o.serve = true,
            "anonymous" => o.anonymous = true,
            "port" => {
                let port = value("a number from 1 to 65535")?.parse().ok();
                o.port = port
                    .filter(|&p| p > 0)
                    .ok_or("--port needs a number from 1 to 65535")?;
            }
            "no-mouse" => o.no_mouse = true,
            "compact" => o.compact = true,
            "no-color" => o.color = false,
            "help" => o.help = true,
            "pid" => self.pids(&value("a list of process IDs")?)?,
            "user" => self.user_list(&value("a list of users")?)?,
            "format" => self.format(&value("a list of columns")?)?,
            "sort" => self.sort(&value("a list of columns")?)?,
            "ppid" => {
                let parents = numbers(&value("a list of process IDs")?)?;
                o.select.parents.extend(parents);
            }
            "tty" => {
                let list = value("a list of terminals")?;
                self.terminals(Some(list))?;
            }
            "no-headers" | "no-heading" => o.headers = Headers::Never,
            "headers" => o.headers = Headers::Repeat,
            "width" | "cols" | "columns" => {
                let columns = value("a number of columns")?.parse().ok();
                let columns = columns.filter(|&n| n > 0);
                o.width = Width::Columns(columns.ok_or("--width needs a number of columns")?);
            }
            _ if LATER_LONG.contains(&name) => return Err(later(&format!("--{name}"))),
            _ => return Err(format!("unknown option '--{name}'")),
        }
        Ok(())
    }

    /// Joined options after one dash, such as `-ef` or `-p1`.
    fn unix(&mut self, flags: &str, rest: &mut VecDeque<String>) -> Result<(), String> {
        for (at, flag) in flags.char_indices() {
            let left = &flags[at + flag.len_utf8()..];
            // An option with a value takes what is left, or the next argument.
            let mut value = |what: &str| {
                Some(left.to_string())
                    .filter(|left| !left.is_empty())
                    .or_else(|| rest.pop_front())
                    .ok_or_else(|| format!("-{flag} needs {what}"))
            };
            match flag {
                'e' | 'A' => self.options.select.all = true,
                'f' => self.full = true,
                'l' => self.long = true,
                'y' => self.long_rss = true,
                'H' => self.options.tree = Tree::Indented,
                'L' => self.lwp = true,
                'T' => self.spid = true,
                'm' => self.under_processes = true,
                'w' => self.wide = self.wide.saturating_add(1),
                'p' => return self.pids(&value("a list of process IDs")?),
                'u' => return self.user_list(&value("a list of users")?),
                'C' => return self.names(&value("a list of command names")?),
                'o' => return self.format(&value("a list of columns")?),
                't' => {
                    let list = optional(left, rest);
                    // As `ps` does, `-t` alone also takes its BSD format.
                    self.options.select.bsd |= list.is_none();
                    return self.terminals(list);
                }
                's' => {
                    return Err("-s selects sessions in ps, which neops does not do yet; \
                                to sort use --sort"
                        .to_string())
                }
                'h' => self.options.help = true,
                _ if LATER_SHORT.contains(flag) => return Err(later(&format!("-{flag}"))),
                _ => return Err(format!("unknown option '-{flag}'")),
            }
        }
        Ok(())
    }

    /// BSD options, without a dash, such as `aux`.
    fn bsd(&mut self, flags: &str, rest: &mut VecDeque<String>) -> Result<(), String> {
        let unknown = || format!("unknown option '{flags}'");
        // A bare list of numbers names processes.
        if flags.starts_with(|c: char| c.is_ascii_digit()) {
            self.options.select.bsd = true;
            return self.pids(flags);
        }
        for (at, flag) in flags.char_indices() {
            let left = &flags[at + flag.len_utf8()..];
            let mut value = |what: &str| {
                Some(left.to_string())
                    .filter(|left| !left.is_empty())
                    .or_else(|| rest.pop_front())
                    .ok_or_else(|| format!("{flag} needs {what}"))
            };
            self.options.select.bsd = true;
            match flag {
                'a' => self.options.select.any_user = true,
                'x' => self.options.select.any_tty = true,
                'u' => self.user_format = true,
                'l' => self.bsd_long = true,
                'f' => self.options.tree = Tree::Branches,
                'c' => self.options.true_names = true,
                'h' => self.options.headers = Headers::Never,
                'H' => self.as_processes = true,
                'm' => self.under_processes = true,
                'w' => self.wide = self.wide.saturating_add(1),
                'T' => self.options.select.own_tty = true,
                't' => return self.terminals(optional(left, rest)),
                'p' => return self.pids(&value("a list of process IDs")?),
                'U' => return self.user_list(&value("a list of users")?),
                'o' => return self.format(&value("a list of columns")?),
                'k' => return self.sort(&value("a list of columns")?),
                _ if LATER_BSD.contains(flag) => return Err(later(&flag.to_string())),
                _ => return Err(unknown()),
            }
        }
        Ok(())
    }

    /// The thread options together, and what they cannot be combined with.
    fn settle_threads(&mut self) -> Result<(), String> {
        if self.lwp && self.spid {
            return Err("thread flags conflict; can't use both -L and -T".into());
        }
        if self.as_processes && self.under_processes {
            return Err("thread flags conflict; can't use H with m or -m".into());
        }
        let numbered = self.lwp || self.spid;
        if numbered && (self.as_processes || self.under_processes) && !self.custom.is_empty() {
            return Err("-L/-T with H/m/-m and -o is nonsense".into());
        }
        let o = &mut self.options;
        o.thread_column = match (self.lwp, self.spid) {
            (true, _) => Some("lwp"),
            (_, true) => Some("spid"),
            _ => None,
        };
        o.threads = if self.under_processes {
            Threads::Under
        } else if self.as_processes || numbered {
            Threads::Rows
        } else {
            Threads::None
        };
        if o.threads != Threads::None && o.tree != Tree::None {
            return Err("thread display conflicts with forest display".into());
        }
        Ok(())
    }

    /// Settles what depends on all arguments together.
    fn finish(mut self) -> Result<Options, String> {
        self.settle_threads()?;
        let o = &mut self.options;
        let conflict = "conflicting format options";
        if self.long_rss && !self.long {
            return Err("modifier -y without format -l makes no sense".into());
        }
        o.width = match (o.width, self.wide) {
            (Width::Screen, 1) => Width::Wide,
            (Width::Screen, 2..) => Width::Unlimited,
            (width, _) => width,
        };
        // Only these two go together: `-fl`.
        let formats = [self.user_format, self.bsd_long, self.long || self.full];
        let changes_ps_output = o.threads != Threads::None
            || o.headers != Headers::Once
            || o.width != Width::Screen
            || o.true_names;
        o.format = if !self.custom.is_empty() {
            if self.user_format || self.bsd_long || self.long {
                return Err(conflict.into());
            }
            Some(Format::Custom(self.custom))
        } else if formats.iter().filter(|&&chosen| chosen).count() > 1 {
            return Err(conflict.into());
        } else if self.long {
            Some(Format::Long {
                full: self.full,
                rss: self.long_rss,
            })
        } else if self.full {
            Some(Format::Full)
        } else if self.user_format {
            Some(Format::User)
        } else if self.bsd_long {
            Some(Format::BsdLong)
        } else if o.select.bsd {
            Some(Format::BsdDefault)
        } else if changes_ps_output {
            // These only make sense for the output of `ps`.
            Some(Format::Default)
        } else {
            None
        };

        // Better to stop than to let someone believe that names are hidden.
        if o.anonymous && !o.serve {
            return Err("--anonymous only works with --serve".to_string());
        }
        if (o.live || o.serve) && o.format.is_some() {
            return Err("--live, --web and --serve have their own columns".to_string());
        }
        if o.serve && (o.select.has_lists() || !o.order.is_empty()) {
            return Err("--serve shows the whole machine".to_string());
        }
        if o.live {
            // The task manager sorts by three of the columns.
            o.sort = match o.order.first() {
                None => None,
                Some(order) => Some(match order.key {
                    Key::Pid => Sort::Pid,
                    Key::Cpu => Sort::Cpu,
                    Key::Rss | Key::Mem => Sort::Memory,
                    _ => return Err("--live sorts by pid, cpu or mem".to_string()),
                }),
            };
            // Only the processes of one terminal would make a rather empty
            // screen.
            o.select.all |= !o.select.has_lists();
        }
        Ok(self.options)
    }
}

/// Reads the arguments. `users` gives the id of a user name.
pub fn parse(
    args: impl Iterator<Item = String>,
    users: &dyn Fn(&str) -> Option<u32>,
) -> Result<Options, String> {
    let mut args: VecDeque<String> = args.collect();
    let mut parser = Parser {
        options: Options::default(),
        users,
        custom: Vec::new(),
        full: false,
        user_format: false,
        long: false,
        long_rss: false,
        bsd_long: false,
        lwp: false,
        spid: false,
        as_processes: false,
        under_processes: false,
        wide: 0,
    };
    while let Some(arg) = args.pop_front() {
        if let Some(long) = arg.strip_prefix("--") {
            let (name, value) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            };
            parser.long(name, value, &mut args)?;
        } else if let Some(flags) = arg.strip_prefix('-').filter(|f| !f.is_empty()) {
            // `-aux` is `aux` to `ps`, unless there is a user called x.
            if flags == "aux" && users("x").is_none() {
                parser.bsd(flags, &mut args)?;
            } else {
                parser.unix(flags, &mut args)?;
            }
        } else {
            parser.bsd(&arg, &mut args)?;
        }
    }
    parser.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Options, String> {
        let users = |name: &str| (name == "alice").then_some(1000);
        parse(line.split_whitespace().map(str::to_string), &users)
    }

    fn headers(options: &Options) -> Vec<String> {
        options.columns().into_iter().map(|c| c.header).collect()
    }

    #[test]
    fn reads_the_usual_forms() {
        let o = read("-ef").unwrap();
        assert!(o.select.all && !o.select.bsd);
        assert_eq!(o.format, Some(Format::Full));
        let o = read("aux").unwrap();
        assert!(o.select.any_user && o.select.any_tty && o.select.bsd);
        assert_eq!(o.format, Some(Format::User));
        assert_eq!(read("-aux").unwrap().select, read("aux").unwrap().select);
        assert_eq!(read("ax").unwrap().format, Some(Format::BsdDefault));
        for line in ["-p 1,2", "-p1,2", "--pid=1,2", "--pid 1,2", "p 1,2", "1 2"] {
            assert_eq!(read(line).unwrap().select.pids, [1, 2], "{line}");
        }
        for line in ["-u alice", "-ualice", "--user=alice", "U alice", "-u 1000"] {
            assert_eq!(read(line).unwrap().select.users, [1000], "{line}");
        }
        let o = read("-eo pid,ppid=PARENT,cmd --sort=-%mem").unwrap();
        assert!(o.select.all);
        assert_eq!(headers(&o), ["PID", "PARENT", "CMD"]);
        assert_eq!(o.order.len(), 1);
        assert_eq!(
            read("-o pid= -o comm=")
                .unwrap()
                .format
                .map(|f| f.columns().len()),
            Some(2)
        );
        assert_eq!(read("-ejH").unwrap_err(), later("-j"));
        assert_eq!(read("-eH").unwrap().tree, Tree::Indented);
        assert_eq!(read("auxf").unwrap().tree, Tree::Branches);
    }

    #[test]
    fn reads_the_options_of_regular_use() {
        let o = read("-C sh,a-very-long-program-name").unwrap();
        assert_eq!(o.select.names, [&b"sh"[..], b"a-very-long-program-name"]);
        assert_eq!(read("--ppid=1,2").unwrap().select.parents, [1, 2]);
        assert_eq!(read("-t ?").unwrap().select.ttys, [0]);
        assert!(read("T").unwrap().select.own_tty);
        assert!(read("-t -e").unwrap().select.own_tty);
        let o = read("-eLf").unwrap();
        assert!(o.select.all && o.threads == Threads::Rows);
        assert_eq!(
            headers(&o),
            ["UID", "PID", "PPID", "LWP", "C", "NLWP", "STIME", "TTY", "TIME", "CMD"]
        );
        assert_eq!(
            headers(&read("-T").unwrap()),
            ["PID", "SPID", "TTY", "TIME", "CMD"]
        );
        assert_eq!(read("-em").unwrap().threads, Threads::Under);
        assert_eq!(read("axH").unwrap().threads, Threads::Rows);
        assert_eq!(read("auxw").unwrap().width, Width::Wide);
        for line in ["auxww", "-ef -ww"] {
            assert_eq!(read(line).unwrap().width, Width::Unlimited, "{line}");
        }
        assert_eq!(read("--cols 40").unwrap().width, Width::Columns(40));
        assert_eq!(read("-e --no-headers").unwrap().headers, Headers::Never);
        assert_eq!(read("h").unwrap().headers, Headers::Never);
        assert_eq!(read("-e --headers").unwrap().headers, Headers::Repeat);
        assert_eq!(
            headers(&read("-ly").unwrap()),
            [
                "S", "UID", "PID", "PPID", "C", "PRI", "NI", "RSS", "SZ", "WCHAN", "TTY", "TIME",
                "CMD"
            ]
        );
        assert!(headers(&read("-ef w").unwrap()).contains(&"STAT".to_string()));
        assert!(read("axc").unwrap().true_names);
    }

    #[test]
    fn refuses_what_it_cannot_do() {
        for line in [
            "-p",
            "-p abc",
            "-u nobody-here",
            "-o nosuch",
            "--sort=nosuch",
            "-ef u",
            "-o pid u",
            "--bogus",
            "bogus",
            "-s cpu",
            "--anonymous",
            "--live --anonymous",
            "--live -o pid",
            "--serve -p 1",
            "--live --sort=etime",
            "-L -T",
            "-L --forest",
            "H -m",
            "-y",
            "-l u",
            "-p 0",
            "-t nosuch-terminal",
            "-C",
            "--width 0",
            "--live -L",
        ] {
            assert!(read(line).is_err(), "{line}");
        }
    }

    #[test]
    fn keeps_the_options_of_neops() {
        let o = read("--serve --anonymous --port 8000").unwrap();
        assert!(o.serve && o.anonymous && o.port == 8000);
        let o = read("--live --sort mem").unwrap();
        assert!(o.select.all);
        assert_eq!(o.sort, Some(Sort::Memory));
        assert_eq!(read("--tree").unwrap().tree, Tree::Branches);
    }
}
