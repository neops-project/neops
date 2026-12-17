//! The command line, in the three ways `ps` accepts it: `-ef`, `aux` and
//! `--pid=1`, besides neops's own long options.

use crate::columns::{self, Column, Format, Key, Order};
use crate::select::Selection;
use crate::serve;
use crate::table::Tree;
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
}

/// Options of `ps` that neops knows about but does not have yet.
const LATER_SHORT: &str = "CLTmwlytjsgGadUNMZFOVqSDcn";
const LATER_BSD: &str = "rTtgehwZvOLljsXScnmHV";
const LATER_LONG: [&str; 18] = [
    "no-headers",
    "no-heading",
    "headers",
    "cols",
    "columns",
    "width",
    "ppid",
    "tty",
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
}

impl Parser<'_> {
    fn pids(&mut self, list: &str) -> Result<(), String> {
        let mut any = false;
        for item in items(list) {
            let pid = item.parse().ok().filter(|&pid| pid > 0);
            self.options
                .select
                .pids
                .push(pid.ok_or("process ID list syntax error")?);
            any = true;
        }
        any.then_some(())
            .ok_or("process ID list syntax error".into())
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
        rest: &mut dyn Iterator<Item = String>,
    ) -> Result<(), String> {
        let mut value = |what: &str| {
            attached
                .map(str::to_string)
                .or_else(|| rest.next())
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
            _ if LATER_LONG.contains(&name) => return Err(later(&format!("--{name}"))),
            _ => return Err(format!("unknown option '--{name}'")),
        }
        Ok(())
    }

    /// Joined options after one dash, such as `-ef` or `-p1`.
    fn unix(&mut self, flags: &str, rest: &mut dyn Iterator<Item = String>) -> Result<(), String> {
        for (at, flag) in flags.char_indices() {
            // An option with a value takes what is left, or the next argument.
            let mut value = |what: &str| {
                let left = &flags[at + flag.len_utf8()..];
                Some(left.to_string())
                    .filter(|left| !left.is_empty())
                    .or_else(|| rest.next())
                    .ok_or_else(|| format!("-{flag} needs {what}"))
            };
            match flag {
                'e' | 'A' => self.options.select.all = true,
                'f' => self.full = true,
                'H' => self.options.tree = Tree::Indented,
                'p' => return self.pids(&value("a list of process IDs")?),
                'u' => return self.user_list(&value("a list of users")?),
                'o' => return self.format(&value("a list of columns")?),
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
    fn bsd(&mut self, flags: &str, rest: &mut dyn Iterator<Item = String>) -> Result<(), String> {
        let unknown = || format!("unknown option '{flags}'");
        // A bare list of numbers names processes.
        if flags.starts_with(|c: char| c.is_ascii_digit()) {
            self.options.select.bsd = true;
            return self.pids(flags);
        }
        for (at, flag) in flags.char_indices() {
            let mut value = |what: &str| {
                let left = &flags[at + flag.len_utf8()..];
                Some(left.to_string())
                    .filter(|left| !left.is_empty())
                    .or_else(|| rest.next())
                    .ok_or_else(|| format!("{flag} needs {what}"))
            };
            self.options.select.bsd = true;
            match flag {
                'a' => self.options.select.any_user = true,
                'x' => self.options.select.any_tty = true,
                'u' => self.user_format = true,
                'f' => self.options.tree = Tree::Branches,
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

    /// Settles what depends on all arguments together.
    fn finish(mut self) -> Result<Options, String> {
        let o = &mut self.options;
        let conflict = "conflicting format options";
        o.format = if !self.custom.is_empty() {
            if self.user_format {
                return Err(conflict.into());
            }
            Some(Format::Custom(self.custom))
        } else if self.full && self.user_format {
            return Err(conflict.into());
        } else if self.full {
            Some(Format::Full)
        } else if self.user_format {
            Some(Format::User)
        } else if o.select.bsd {
            Some(Format::BsdDefault)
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
    mut args: impl Iterator<Item = String>,
    users: &dyn Fn(&str) -> Option<u32>,
) -> Result<Options, String> {
    let mut parser = Parser {
        options: Options::default(),
        users,
        custom: Vec::new(),
        full: false,
        user_format: false,
    };
    while let Some(arg) = args.next() {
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
        let format = options.format.clone().unwrap_or(Format::Default);
        format.columns().into_iter().map(|c| c.header).collect()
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
