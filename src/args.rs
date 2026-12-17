//! The command line, in the three ways `ps` accepts it: `-ef`, `aux` and
//! `--pid=1`, besides neops's own long options.

use std::collections::VecDeque;

use crate::columns::{self, Column, Format, Key, Order};
use crate::extra;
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
    /// `-j`: add the process group and session.
    pub jobs: bool,
    /// `-F`: add size, memory and processor.
    pub extra: bool,
    /// `Z`: the security label in front.
    pub label: bool,
    /// `e`: the environment behind each command.
    pub environment: bool,
    /// `-c`: the scheduling class in place of niceness.
    pub class: bool,
    /// `S`, `--cumulative`: with what ended children used.
    pub cumulative: bool,
    /// `n`: users and groups by number.
    pub numeric: bool,
    /// `--signames`
    pub signal_names: bool,
    /// `-D`, `--date-format`
    pub date_format: Option<String>,
    /// `--rows`, `--lines`: the height of a page.
    pub rows: Option<usize>,
    /// Something to tell about the settings, without stopping.
    pub warning: Option<String>,
    /// The `linux` manner of `ps`.
    pub linux: bool,
    /// `L`: list the columns there are.
    pub list_columns: bool,
    pub version: bool,
    /// The part of the help that was asked for, `""` for all of it.
    pub topic: String,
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
            jobs: false,
            extra: false,
            label: false,
            environment: false,
            class: false,
            cumulative: false,
            numeric: false,
            signal_names: false,
            date_format: None,
            rows: None,
            warning: None,
            linux: false,
            list_columns: false,
            version: false,
            topic: String::new(),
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
        let mut columns = match &format {
            Format::Custom(columns) => columns.clone(),
            format => self.changed(format),
        };
        for column in &mut columns {
            match column.key {
                Key::User | Key::Ruser | Key::Group | Key::Rgroup | Key::Wchan if self.numeric => {
                    column.right = true;
                }
                Key::Extra(extra) if self.numeric && extra::is_name(extra) => {
                    column.right = true;
                }
                key if self.signal_names && columns::is_signals(key) => {
                    column.width = column.width.max(27);
                    column.right = false;
                }
                _ => {}
            }
        }
        columns
    }

    fn changed(&self, format: &Format) -> Vec<Column> {
        let format = format.clone();
        let mut columns = format.columns();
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
        if self.extra {
            match format {
                Format::Full => {
                    insert(&mut columns, "psr", Key::C);
                    insert(&mut columns, "rss", Key::C);
                    insert(&mut columns, "sz", Key::C);
                }
                Format::Long { rss, .. } => {
                    insert(&mut columns, "psr", Key::Wchan);
                    if !rss {
                        insert(&mut columns, "rss", Key::Wchan);
                    }
                }
                _ => {}
            }
        }
        if self.jobs {
            let parent = columns.iter().any(|c| c.key == Key::Ppid);
            let after = if parent { Key::Ppid } else { Key::Pid };
            insert(&mut columns, "sid", after);
            insert(&mut columns, "pgid", after);
        }
        if let Some(name) = self.thread_column {
            let lwp = name == "lwp";
            let after_parent = long || matches!(format, Format::Full | Format::BsdLong);
            let after = if lwp && (self.jobs || format == Format::BsdJobs) {
                Key::Sid
            } else if lwp && after_parent {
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
        if self.class {
            add_class(&mut columns, matches!(format, Format::BsdLong) || long);
        }
        if self.linux && format == Format::Full {
            columns[0].header = "USER".to_string();
        }
        if self.label {
            columns.splice(0..0, Column::named("label"));
        }
        columns
    }
}

/// `-c`: CLS and PRI take the place of C and niceness.
fn add_class(columns: &mut Vec<Column>, long: bool) {
    let priority = |c: &Column| matches!(c.key, Key::Opri | Key::Priority);
    columns.retain(|c| !matches!(c.key, Key::C | Key::Nice));
    // In the long formats they stand where the priority was.
    let mut at = columns.iter().position(priority).filter(|_| long);
    columns.retain(|c| !(long && priority(c)));
    if at.is_none() {
        // Else behind the numbers that say which process and thread it is.
        let numbers = |c: &Column| {
            matches!(
                c.key,
                Key::Pid | Key::Ppid | Key::Tid | Key::Pgid | Key::Sid | Key::Nlwp
            )
        };
        at = columns.iter().rposition(numbers).map(|last| last + 1);
    }
    // `-c` puts the class to the left, unlike `-o cls`.
    let class = ["class", "pri"].into_iter().filter_map(Column::named);
    let at = at.unwrap_or(0).min(columns.len());
    columns.splice(at..at, class);
}

/// Puts the column called `name` behind the one that shows `after`.
fn insert(columns: &mut Vec<Column>, name: &str, after: Key) {
    let at = columns.iter().position(|c| c.key == after);
    if let (Some(at), Some(column)) = (at, Column::named(name)) {
        columns.insert(at + 1, column);
    }
}

/// The items of a list that is separated by commas or blanks.
fn items(list: &str) -> impl Iterator<Item = &str> {
    list.split([',', ' ']).filter(|item| !item.is_empty())
}

/// What is collected while reading the arguments.
struct Parser<'a> {
    options: Options,
    /// The users and groups there are, by name.
    users: &'a dyn Fn(&str) -> Option<u32>,
    groups: &'a dyn Fn(&str) -> Option<u32>,
    setting: &'a dyn Fn(&str) -> Option<String>,
    custom: Vec<Column>,
    /// `-O` and `O`: columns beside the usual ones.
    preloaded: Vec<Column>,
    /// `O` was used, which shows the name of a program only.
    bsd_preload: bool,
    bsd_jobs: bool,
    memory: bool,
    context: bool,
    signals: bool,
    registers: bool,
    /// How `ps` was told to read the dashes.
    dashes: Dashes,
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

/// Users or groups from a list of names and numbers.
fn ids(list: &str, known: &dyn Fn(&str) -> Option<u32>, missing: &str) -> Result<Vec<u32>, String> {
    items(list)
        .map(|item| {
            let id = known(item).or_else(|| item.parse().ok());
            id.ok_or_else(|| format!("{missing}: '{item}'"))
        })
        .collect()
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
        let users = ids(list, self.users, "user name does not exist")?;
        self.options.select.users.extend(users);
        Ok(())
    }

    fn real_users(&mut self, list: &str) -> Result<(), String> {
        let users = ids(list, self.users, "user name does not exist")?;
        self.options.select.real_users.extend(users);
        Ok(())
    }

    /// `--group` for the effective group, `-G` for the real one.
    fn group_list(&mut self, list: &str, real: bool) -> Result<(), String> {
        let groups = ids(list, self.groups, "group name does not exist")?;
        let select = &mut self.options.select;
        if real {
            select.real_groups.extend(groups);
        } else {
            select.groups.extend(groups);
        }
        Ok(())
    }

    /// `-g`: sessions if the list is all numbers, else groups.
    fn session_or_group(&mut self, list: &str) -> Result<(), String> {
        if items(list).all(|item| item.parse::<u32>().is_ok()) {
            self.sessions(list)
        } else {
            self.group_list(list, false)
        }
    }

    fn sessions(&mut self, list: &str) -> Result<(), String> {
        self.options.select.sessions.extend(numbers(list)?);
        Ok(())
    }

    /// `-q`, `q` and `--quick-pid`.
    fn quick(&mut self, list: &str) -> Result<(), String> {
        if self.options.select.quick.is_some() {
            return Err("q/-q/--quick-pid can only be used once".into());
        }
        self.options.select.quick = Some(numbers(list)?);
        Ok(())
    }

    fn date_format(&mut self, format: &str) -> Result<(), String> {
        if format.is_empty() {
            return Err("date format must follow -D".into());
        }
        self.options.date_format = Some(format!("{format}\0"));
        Ok(())
    }

    /// BSD's `O` sorts by one-letter keys, or else adds columns like `-O`.
    fn sort_or_preload(&mut self, list: &str) -> Result<(), String> {
        let letters = list.strip_prefix(['+', '-']).unwrap_or(list);
        // A single letter is a key even where a column has that name.
        if letters.len() == 1
            || Column::named(list.split([',', '=']).next().unwrap_or("")).is_none()
        {
            if let Some(mut orders) = columns::letter_orders(letters) {
                if list.starts_with('-') {
                    orders[0].descending = true;
                }
                self.options.order.extend(orders);
                return Ok(());
            }
            if letters.len() == 1 || list.starts_with(['+', '-']) {
                return Err("bad sorting code".into());
            }
        }
        self.bsd_preload = true;
        self.preload(list)
    }

    /// `-O` and `O`.
    fn preload(&mut self, list: &str) -> Result<(), String> {
        let chosen = std::mem::take(&mut self.custom);
        self.format(list)?;
        self.preloaded
            .extend(std::mem::replace(&mut self.custom, chosen));
        Ok(())
    }

    /// `-o`: names with optional headers, such as `pid,comm=NAME`.
    fn format(&mut self, list: &str) -> Result<(), String> {
        for item in items(list) {
            let (name, header) = match item.split_once('=') {
                Some((name, header)) => (name, Some(header)),
                None => (item, None),
            };
            let (name, width) = match name.split_once(':') {
                Some((name, width)) => (name, Some(width)),
                None => (name, None),
            };
            let mut column = Column::named(name)
                .ok_or_else(|| format!("unknown user-defined format specifier \"{name}\""))?;
            if let Some(header) = header {
                column = column.titled(header);
            }
            // A width given holds also where the header is wider.
            if let Some(width) = width {
                let width = width.parse().ok().filter(|&w| w > 0);
                column.width = width.ok_or("column widths must be unsigned decimal numbers")?;
            }
            self.custom.push(column);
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
        if name == "help" {
            self.options.help = true;
            self.options.topic = attached
                .map(str::to_string)
                .or_else(|| rest.pop_front_if(|a| !a.starts_with('-')))
                .unwrap_or_default();
            return Ok(());
        }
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
            "sid" => {
                let list = value("a list of sessions")?;
                self.sessions(&list)?;
            }
            "group" => {
                let list = value("a list of groups")?;
                self.group_list(&list, false)?;
            }
            "Group" => {
                let list = value("a list of groups")?;
                self.group_list(&list, true)?;
            }
            "User" => {
                let list = value("a list of users")?;
                self.real_users(&list)?;
            }
            "deselect" => o.select.negate = true,
            "context" => self.context = true,
            "version" => o.version = true,
            "no-headers" | "no-heading" => o.headers = Headers::Never,
            "headers" => o.headers = Headers::Repeat,
            "width" | "cols" | "columns" => {
                let columns = value("a number of columns")?.parse().ok();
                let columns = columns.filter(|&n| n > 0);
                o.width = Width::Columns(columns.ok_or("--width needs a number of columns")?);
            }
            "cumulative" => o.cumulative = true,
            "signames" => o.signal_names = true,
            "quick-pid" => {
                let list = value("a list of process IDs")?;
                self.quick(&list)?;
            }
            "rows" | "lines" => {
                let rows = value("a number of rows")?.parse().ok();
                let rows = rows.filter(|&n| n > 0);
                o.rows = Some(rows.ok_or("number of rows must follow --rows or --lines")?);
            }
            "date-format" => {
                let format = value("a date format")?;
                self.date_format(&format)?;
            }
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
                'F' => {
                    self.full = true;
                    self.options.extra = true;
                }
                'j' => self.options.jobs = true,
                'M' | 'Z' => self.options.label = true,
                'a' => self.options.select.not_leaders_with_tty = true,
                'd' => self.options.select.not_leaders = true,
                'N' => self.options.select.negate = true,
                'V' => self.options.version = true,
                's' => return self.sessions(&value("a list of sessions")?),
                'g' => return self.session_or_group(&value("a list of groups or sessions")?),
                'G' => return self.group_list(&value("a list of groups")?, true),
                'U' => return self.real_users(&value("a list of users")?),
                'O' => return self.preload(&value("a list of columns")?),
                // These mean the same with a dash as without.
                'r' | 'x' | 'v' => self.bsd_flag(flag),
                'h' => self.options.help = true,
                'c' => self.options.class = true,
                'q' => return self.quick(&value("a list of process IDs")?),
                'D' => return self.date_format(&value("a date format")?),
                _ => return Err(format!("unknown option '-{flag}'")),
            }
        }
        Ok(())
    }

    /// The BSD options that `ps` also takes after a dash.
    fn bsd_flag(&mut self, flag: char) {
        self.options.select.bsd = true;
        match flag {
            'r' => self.options.select.running = true,
            'x' => self.options.select.any_tty = true,
            _ => self.memory = true,
        }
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
                // In the BSD manner `h` repeats the header.
                'h' if self.dashes == Dashes::AlwaysBsd => {
                    self.options.headers = Headers::Repeat;
                }
                'h' => self.options.headers = Headers::Never,
                's' => self.signals = true,
                'X' => self.registers = true,
                'S' => self.options.cumulative = true,
                'n' => self.options.numeric = true,
                'g' => self.options.select.usual_too = true,
                'q' => return self.quick(&value("a list of process IDs")?),
                'H' => self.as_processes = true,
                'm' => self.under_processes = true,
                'w' => self.wide = self.wide.saturating_add(1),
                'T' => self.options.select.own_tty = true,
                't' => return self.terminals(optional(left, rest)),
                'r' | 'v' => self.bsd_flag(flag),
                'j' => self.bsd_jobs = true,
                'e' => self.options.environment = true,
                'Z' => self.options.label = true,
                'L' => self.options.list_columns = true,
                'V' => self.options.version = true,
                'O' => return self.sort_or_preload(&value("a list of columns")?),
                'p' => return self.pids(&value("a list of process IDs")?),
                'U' => return self.user_list(&value("a list of users")?),
                'o' => return self.format(&value("a list of columns")?),
                'k' => return self.sort(&value("a list of columns")?),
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
        let custom = !self.custom.is_empty() || !self.preloaded.is_empty();
        if numbered && (self.as_processes || self.under_processes) && custom {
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

    /// `PS_FORMAT`: the columns to show where no option chooses any.
    fn default_format(&mut self) -> Result<(), String> {
        let Some(list) = (self.setting)("PS_FORMAT").filter(|list| !list.is_empty()) else {
            return Ok(());
        };
        match self.format(&list) {
            Ok(()) => {
                let columns = std::mem::take(&mut self.custom);
                self.options.format = Some(Format::Custom(columns));
            }
            Err(error) => {
                self.options.warning = Some(format!("$PS_FORMAT ignored. ({error})"));
            }
        }
        Ok(())
    }

    /// What `-q` cannot be combined with.
    fn check_quick(&self) -> Result<(), String> {
        let o = &self.options;
        if o.select.quick.is_none() {
            return Ok(());
        }
        let refused = |why: &str| Err(format!("q/-q/--quick-pid {why}"));
        if o.select.has_lists() {
            return refused("cannot be combined with other selection options");
        }
        if o.select.negate {
            return refused("cannot be used together with negation switches");
        }
        if !o.order.is_empty() {
            return refused("cannot be used together with sort options");
        }
        if o.tree != Tree::None {
            return refused("cannot be used together with forest type listings");
        }
        Ok(())
    }

    /// Settles what depends on all arguments together.
    fn finish(mut self) -> Result<Options, String> {
        self.settle_threads()?;
        let o = &mut self.options;
        let conflict = "conflicting format options";
        let select = &o.select;
        if (select.any_user || select.any_tty)
            && (select.not_leaders || select.not_leaders_with_tty)
        {
            return Err("process selection options conflict".into());
        }
        if self.long_rss && !self.long {
            return Err("modifier -y without format -l makes no sense".into());
        }
        o.width = match (o.width, self.wide) {
            (Width::Screen, 1) => Width::Wide,
            (Width::Screen, 2..) => Width::Unlimited,
            (width, _) => width,
        };
        self.check_quick()?;
        let o = &mut self.options;
        // Each of these chooses the columns; only `-fl` go together.
        let formats = [
            self.user_format,
            self.bsd_long,
            self.bsd_jobs,
            self.memory,
            self.context,
            self.signals,
            self.registers,
            self.long || self.full,
        ];
        let chosen = formats.iter().filter(|&&chosen| chosen).count();
        let modifiers = o.jobs || o.label || o.class;
        let changes_ps_output = o.threads != Threads::None
            || o.headers != Headers::Once
            || o.width != Width::Screen
            || o.true_names
            || o.environment
            || o.cumulative
            || o.numeric
            || o.signal_names
            || o.date_format.is_some()
            || o.rows.is_some()
            || o.select.quick.is_some()
            || modifiers;
        // `ps` has no place for the priority of `-c` in these.
        let without_priority =
            self.user_format || self.bsd_jobs || self.memory || self.signals || self.registers;
        if o.class && without_priority {
            return Err(conflict.into());
        }
        o.format = if !self.custom.is_empty() || !self.preloaded.is_empty() {
            if self.full
                || self.user_format
                || self.bsd_long
                || self.bsd_jobs
                || self.memory
                || self.context
                || self.signals
                || self.registers
                || self.long
            {
                return Err(conflict.into());
            }
            if modifiers {
                return Err("can not use output modifiers with user-defined output".into());
            }
            let columns = if self.preloaded.is_empty() {
                std::mem::take(&mut self.custom)
            } else {
                // `O` shows the name of the program only.
                let command = if self.bsd_preload { "comm" } else { "args" };
                let named = |name| Column::named(name);
                let mut columns: Vec<Column> = named("pid").into_iter().collect();
                columns.append(&mut self.preloaded);
                columns.extend(
                    ["state", "tname", "time", command]
                        .into_iter()
                        .filter_map(named),
                );
                columns.append(&mut self.custom);
                columns
            };
            Some(Format::Custom(columns))
        } else if chosen > 1 {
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
        } else if self.bsd_jobs {
            Some(Format::BsdJobs)
        } else if self.memory {
            Some(Format::Memory)
        } else if self.context {
            Some(Format::Context)
        } else if self.signals {
            Some(Format::Signals)
        } else if self.registers {
            Some(Format::Registers)
        } else if o.select.bsd {
            Some(Format::BsdDefault)
        } else if changes_ps_output {
            // These only make sense for the output of `ps`.
            Some(Format::Default)
        } else {
            None
        };

        let plain = matches!(
            o.format,
            None | Some(Format::Default) | Some(Format::BsdDefault)
        );
        if plain && !modifiers && !(o.live || o.serve || o.web_check) {
            self.default_format()?;
        }
        let o = &mut self.options;
        // Better to stop than to let someone believe that names are hidden.
        if o.anonymous && !o.serve {
            return Err("--anonymous only works with --serve".to_string());
        }
        if (o.live || o.serve) && o.format.is_some() {
            return Err("--live, --web and --serve have their own columns".to_string());
        }
        if o.serve && (o.select.narrowed() || !o.order.is_empty()) {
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
            o.select.all |= !o.select.narrowed();
        }
        Ok(self.options)
    }
}

/// What single dashes mean.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Dashes {
    Unix,
    /// Read once more as BSD's, after they made no sense.
    BsdAgain,
    /// The user's `ps` is set to the BSD manner.
    AlwaysBsd,
}

/// What the program knows of the system it runs on.
pub struct Lookup<'a> {
    /// The id of a user and of a group name.
    pub users: &'a dyn Fn(&str) -> Option<u32>,
    pub groups: &'a dyn Fn(&str) -> Option<u32>,
    /// An environment variable.
    pub setting: &'a dyn Fn(&str) -> Option<String>,
}

/// Reads the arguments, and what `ps` reads from the environment.
pub fn parse(args: impl Iterator<Item = String>, lookup: &Lookup) -> Result<Options, String> {
    let args: Vec<String> = args.collect();
    let setting = lookup.setting;
    let personality = setting("PS_PERSONALITY").or_else(|| setting("CMD_ENV"));
    let personality = personality.unwrap_or_default();
    let old = setting("I_WANT_A_BROKEN_PS").is_some();
    if old || personality == "bsd" || personality == "old" {
        return read_arguments(args, lookup, Dashes::AlwaysBsd);
    }
    let read = match read_arguments(args.clone(), lookup, Dashes::Unix) {
        // As `ps` does with what it cannot make sense of, such as `-aux` or
        // `-f -o pid`: read it all again, taking every dash for BSD's. That
        // fails too if any option had no dash to begin with.
        Err(error) if !error.starts_with("q/-q") => {
            // `L` and `V` of BSD stand alone.
            let again = read_arguments(args, lookup, Dashes::BsdAgain).ok();
            again.filter(|o| !o.list_columns && !o.version).ok_or(error)
        }
        read => read,
    };
    read.map(|mut options| {
        // This manner heads the column of `-f` differently.
        options.linux = personality == "linux";
        options
    })
}

fn read_arguments(args: Vec<String>, lookup: &Lookup, dashes: Dashes) -> Result<Options, String> {
    let mut args: VecDeque<String> = args.into();
    let mut parser = Parser {
        options: Options::default(),
        users: lookup.users,
        groups: lookup.groups,
        setting: lookup.setting,
        custom: Vec::new(),
        preloaded: Vec::new(),
        bsd_preload: false,
        bsd_jobs: false,
        memory: false,
        context: false,
        signals: false,
        registers: false,
        dashes,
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
    parser.options.select.bsd = dashes == Dashes::AlwaysBsd;
    while let Some(arg) = args.pop_front() {
        if let Some(long) = arg.strip_prefix("--") {
            let (name, value) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            };
            parser.long(name, value, &mut args)?;
        } else if let Some(flags) = arg.strip_prefix('-').filter(|f| !f.is_empty()) {
            if dashes == Dashes::Unix {
                parser.unix(flags, &mut args)?;
            } else {
                parser.bsd(flags, &mut args)?;
            }
        } else if dashes == Dashes::BsdAgain {
            return Err("unsupported option".into());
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
        read_with(line, &[])
    }

    /// As with these environment variables set.
    fn read_with(line: &str, settings: &[(&str, &str)]) -> Result<Options, String> {
        let users = |name: &str| (name == "alice").then_some(1000);
        let groups = |name: &str| (name == "staff").then_some(50);
        let setting = |name: &str| {
            let found = settings.iter().find(|s| s.0 == name);
            found.map(|s| s.1.to_string())
        };
        let lookup = Lookup {
            users: &users,
            groups: &groups,
            setting: &setting,
        };
        parse(line.split_whitespace().map(str::to_string), &lookup)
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
    fn reads_the_options_of_now_and_then() {
        let o = read("-ejH").unwrap();
        assert!(o.jobs && o.tree == Tree::Indented);
        assert_eq!(headers(&o), ["PID", "PGID", "SID", "TTY", "TIME", "CMD"]);
        assert_eq!(
            headers(&read("-j -L").unwrap()),
            ["PID", "PGID", "SID", "LWP", "TTY", "TIME", "CMD"]
        );
        assert_eq!(
            headers(&read("j").unwrap()),
            ["PPID", "PID", "PGID", "SID", "TTY", "TPGID", "STAT", "UID", "TIME", "COMMAND"]
        );
        assert_eq!(read("-s 1,2").unwrap().select.sessions, [1, 2]);
        assert_eq!(read("-g 1").unwrap().select.sessions, [1]);
        assert_eq!(read("-g staff").unwrap().select.groups, [50]);
        assert_eq!(read("--group=staff").unwrap().select.groups, [50]);
        assert_eq!(read("-G staff").unwrap().select.real_groups, [50]);
        assert_eq!(read("-U alice").unwrap().select.real_users, [1000]);
        assert!(read("r").unwrap().select.running);
        assert!(read("-N -u alice").unwrap().select.negate);
        assert!(read("-a").unwrap().select.not_leaders_with_tty);
        assert!(read("-d").unwrap().select.not_leaders);
        assert!(read("eww").unwrap().environment);
        for line in ["-Z", "-M", "Z", "-eZ"] {
            assert_eq!(headers(&read(line).unwrap())[0], "LABEL", "{line}");
        }
        assert_eq!(
            headers(&read("-F").unwrap()),
            ["UID", "PID", "PPID", "C", "SZ", "RSS", "PSR", "STIME", "TTY", "TIME", "CMD"]
        );
        assert_eq!(
            headers(&read("-O %cpu").unwrap()),
            ["PID", "%CPU", "S", "TTY", "TIME", "COMMAND"]
        );
        assert_eq!(headers(&read("v").unwrap())[4], "MAJFL");
        assert!(read("L").unwrap().list_columns);
        for line in ["-V", "V", "--version"] {
            assert!(read(line).unwrap().version, "{line}");
        }
        assert_eq!(read("--help list").unwrap().topic, "list");
        assert!(read("--help").unwrap().help);
    }

    #[test]
    fn reads_it_all_again_as_bsd_when_it_makes_no_sense() {
        let o = read("-aux").unwrap();
        assert!(o.select.any_user && o.select.any_tty);
        assert_eq!(headers(&o)[0], "USER");
        // `-ef` beside columns of one's own is `e` and `f` to `ps`.
        let o = read("-ef -o pid").unwrap();
        assert!(o.environment && o.tree == Tree::Branches && !o.select.all);
        // Not where something had no dash to begin with.
        assert!(read("-f o pid").is_err());
    }

    #[test]
    fn takes_f_beside_own_columns_for_the_tree() {
        for line in ["-f -o pid", "-fO %cpu", "--context -f"] {
            assert_eq!(read(line).unwrap().tree, Tree::Branches, "{line}");
        }
        assert_eq!(read("-ef").unwrap().tree, Tree::None);
    }

    #[test]
    fn reads_the_rare_options() {
        let h = |line: &str| headers(&read(line).unwrap());
        assert_eq!(h("-c"), ["PID", "CLS", "PRI", "TTY", "TIME", "CMD"]);
        assert_eq!(
            h("-ef -c"),
            ["UID", "PID", "PPID", "CLS", "PRI", "STIME", "TTY", "TIME", "CMD"]
        );
        assert_eq!(
            h("-c -L -f")[3..7],
            ["LWP", "NLWP", "CLS", "PRI"].map(String::from)
        );
        assert_eq!(
            h("-ly -c"),
            ["S", "UID", "PID", "PPID", "CLS", "PRI", "RSS", "SZ", "WCHAN", "TTY", "TIME", "CMD"]
        );
        assert_eq!(h("s")[..3], ["UID", "PID", "PENDING"].map(String::from));
        assert_eq!(h("X")[1..4], ["STACKP", "ESP", "EIP"].map(String::from));

        let o = read("-q 3,1 -p 2");
        assert!(o.unwrap_err().contains("other selection options"));
        assert_eq!(read("-q 3,1").unwrap().select.quick, Some(vec![3, 1]));
        assert_eq!(read("q5").unwrap().select.quick, Some(vec![5]));
        assert!(read("S").unwrap().cumulative && read("--cumulative").unwrap().cumulative);
        assert!(read("n").unwrap().numeric && read("-n").unwrap().numeric);
        assert!(read("g").unwrap().select.usual_too);
        assert!(read("--signames s").unwrap().signal_names);
        assert_eq!(read("-D %F").unwrap().date_format.as_deref(), Some("%F\0"));
        assert_eq!(read("--rows 5 --headers").unwrap().rows, Some(5));
    }

    #[test]
    fn takes_the_width_of_a_column() {
        let widths = |line: &str| {
            let columns = read(line).unwrap().columns();
            columns.iter().map(|c| c.width).collect::<Vec<_>>()
        };
        assert_eq!(widths("-o comm:3,user:20"), [3, 20]);
        assert_eq!(headers(&read("-o comm:3=A:5").unwrap()), ["A:5"]);
        for wrong in ["-o comm:0", "-o comm:", "-o comm:x"] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn sorts_by_the_letters_of_old() {
        let keys = |line: &str| {
            let o = read(line).unwrap();
            let orders = o.order.iter().map(|o| (o.key, o.descending));
            orders.collect::<Vec<_>>()
        };
        assert_eq!(keys("O-r"), [(Key::Rss, true)]);
        assert_eq!(keys("Orp"), [(Key::Rss, false), (Key::Pid, false)]);
        // A column's name adds the column instead.
        assert!(keys("O rss").is_empty());
        assert_eq!(headers(&read("O rss").unwrap())[1], "RSS");
        assert!(read("O-r,p").is_err());
        assert!(read("O+rss").is_err());
        assert_eq!(keys("Oc"), [(Key::Args, false)]);
    }

    #[test]
    fn reads_the_settings_of_ps() {
        let format = [("PS_FORMAT", "pid,comm")];
        for line in ["", "-e", "f", "-L"] {
            let o = read_with(line, &format).unwrap();
            assert_eq!(headers(&o), ["PID", "COMMAND"], "{line}");
        }
        for line in ["-f", "u", "-j", "-c", "-o user"] {
            let o = read_with(line, &format).unwrap();
            assert_ne!(headers(&o), ["PID", "COMMAND"], "{line}");
        }
        let o = read_with("", &[("PS_FORMAT", "bogus")]).unwrap();
        assert!(o.warning.unwrap().contains("bogus") && o.format.is_none());

        let bsd = [("PS_PERSONALITY", "bsd")];
        let o = read_with("-ef", &bsd).unwrap();
        assert!(o.environment && o.tree == Tree::Branches && !o.select.all);
        assert_eq!(read_with("h", &bsd).unwrap().headers, Headers::Repeat);
        assert_eq!(
            headers(&read_with("", &bsd).unwrap()),
            ["PID", "TTY", "STAT", "TIME", "COMMAND"]
        );
        let linux = read_with("-f", &[("CMD_ENV", "linux")]).unwrap();
        assert_eq!(headers(&linux)[0], "USER");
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
            "-s 0",
            "-G nobody-here",
            "-U nobody-here",
            "a -d",
            "x -a",
            "-o pid -j",
            "-o pid Z",
            "-o pid -F",
            "v -f",
            "j u",
            "-O pid u",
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
