//! neops: a small, modern take on `ps`.

mod actions;
mod args;
mod canvas;
mod columns;
mod dashboard;
mod detail;
mod display;
mod extra;
mod files;
mod live;
mod memory;
mod process;
mod select;
mod serve;
mod services;
mod sockets;
mod system;
mod table;
mod tree;
mod ui;
mod watch;

use std::env;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::time::Duration;

pub use args::Options;
use process::Process;
use table::{Headers, Page, Row, Shows, Threads, Tree, Width};

const HELP: &str = "\
neops - a modern ps

Usage: neops [OPTIONS]

Without options, shows your processes on the current terminal (like ps).
Options can be written as for ps: -ef, aux, --pid=1.

Which processes:
  -e, -A, --all        all processes
  a  x                 BSD style: of all users; also without a terminal
  -a, -d               all but session leaders; -a also needs a terminal
  g                    your usual ones too, beside those that are named
  r                    only those that are running
  -N, --deselect       all the others instead

Chosen by list:
  -p, --pid <LIST>     these process IDs; a bare number works too
  -u, --user <LIST>    the processes of these users
  -U, --User <LIST>    by real user
  -C <LIST>            the processes of these programs
      --ppid <LIST>    the children of these processes
  -q, q, --quick-pid <LIST>  just these, in this order
  -s, --sid <LIST>     the processes of these sessions
  -g <LIST>            by session, or by group if it has names
      --group <LIST>   by effective group
  -G, --Group <LIST>   by real group
  -t, --tty <LIST>     the processes on these terminals; T or t: on this one

Which columns:
  -f                   full: user, parent, start, command
  u                    BSD style: user, processor, memory, state (ps aux)
  -l                   long: flags, state, priority, size and what it waits
                       for; -ly shows resident memory; l is the BSD form
  -o, --format <LIST>  columns of your choice, such as pid,%mem,comm:20=NAME
  j, -j                jobs: with process group and session
  -F                   like -f, with size, memory and processor
  v                    virtual memory
  -O <LIST>, O <LIST>  usual columns with yours after the PID
  O[-]<KEYS>           sort by one-letter keys, as in O-r (memory)
  c                    commands by name, without arguments
  e                    show the environment behind each command
  Z, -Z, -M, --context the security label
  s, X                 signals; registers
  -c                   scheduling class in place of niceness
  S, --cumulative      count what ended children used
  n                    users and groups by number
      --signames       signals by name
  -D, --date-format <F>  how lstart is written
  L                    list the names there are for -o

Threads:
  -L, -T               one row for each thread, with its number (LWP, SPID)
  H                    threads as if they were processes
  -m, m                threads below their process

Headers and width:
      --no-headers, h  leave out the header line
      --headers        repeat the header on every page
  w, -w                wide lines (132); twice, ww: never cut
      --width <N>      cut lines at N characters; also --cols, --columns

Order and tree:
      --sort <LIST>    by columns, such as -%mem,pid; cpu and mem put the
                       biggest first
      --tree, --forest show the process tree; f does the same
  -H                   indent children under their parents

Other ways to look:
      --live           interactive task manager; starts with all processes,
                       press ? for its keys and q to quit
      --web            like --live, starting in the live web (sudo shows more)
      --web-check      try what the live web can watch and print the result
      --serve          show the machine as a 3D city in a web browser
      --anonymous      with --serve: hide user names, addresses, file paths
                       and command arguments, for showing it to others
      --port <PORT>    port for --serve (default 7420)
      --no-mouse       leave the mouse to the terminal in --live
      --compact        leave out the dashboard with the diagrams
      --no-color       disable colors
  -V, --version        show the version
  -h, --help [TOPIC]   this help, or simple, list, output, threads or misc";

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Sort {
    Pid,
    Cpu,
    Memory,
}

/// Asks the kernel for the size (columns, rows) of the terminal on standard
/// output.
fn terminal_size() -> Option<(usize, usize)> {
    #[repr(C)]
    #[derive(Default)]
    struct WinSize {
        rows: u16,
        columns: u16,
        x_pixels: u16,
        y_pixels: u16,
    }
    const TIOCGWINSZ: u64 = 0x5413;
    extern "C" {
        fn ioctl(fd: i32, request: u64, ...) -> i32;
    }

    let mut size = WinSize::default();
    // SAFETY: TIOCGWINSZ only writes one `WinSize` to the pointer we pass.
    let result = unsafe { ioctl(1, TIOCGWINSZ, &mut size as *mut WinSize) };
    (result == 0 && size.columns > 0).then_some((size.columns as usize, size.rows as usize))
}

fn sort(processes: &mut [Process], by: Sort) {
    processes.sort_by(|a, b| match by {
        Sort::Pid => a.pid.cmp(&b.pid),
        Sort::Cpu => b.cpu_percent.total_cmp(&a.cpu_percent),
        Sort::Memory => b.rss_kib.cmp(&a.rss_kib),
    });
}

/// The processes as a tree, in the order and with the drawing of `ps`.
fn rows(processes: &[Process], tree: Tree) -> Vec<Row<'_>> {
    if tree == Tree::None {
        return processes.iter().map(Row::new).collect();
    }
    // `ps` lists separate trees from the last to the first.
    let mut trees: Vec<Vec<Row>> = Vec::new();
    // Under process 1, `--forest` draws no branch.
    let mut below_first = false;
    for (path, p) in tree::walk(processes) {
        if path.is_empty() {
            below_first = p.pid == 1;
            trees.push(Vec::new());
        }
        let skipped = usize::from(below_first && tree == Tree::Branches);
        let branch = match (tree, path.get(skipped..).and_then(<[bool]>::split_last)) {
            (Tree::Indented, _) => "  ".repeat(path.len()),
            (_, None) => String::new(),
            (_, Some((_, above))) => {
                let rails = above.iter().map(|&last| if last { "    " } else { " |  " });
                rails.chain([" \\_ "]).collect()
            }
        };
        if let Some(rows) = trees.last_mut() {
            rows.push(Row {
                branch,
                ..Row::new(p)
            });
        }
    }
    trees.into_iter().rev().flatten().collect()
}

/// The threads of each listed process. With `-L` and `H` they are sorted all
/// together, so they come back as one group.
fn read_threads(
    processes: &[Process],
    options: &Options,
    context: &columns::Context,
) -> Vec<Vec<Process>> {
    if options.threads == Threads::None {
        return Vec::new();
    }
    let uptime = process::uptime_seconds();
    let of = |p: &Process| {
        let threads = process::read_threads(p.pid, uptime);
        // It may have ended since it was listed.
        if threads.is_empty() {
            vec![p.clone()]
        } else {
            threads
        }
    };
    if options.threads == Threads::Under {
        return processes.iter().map(of).collect();
    }
    let mut all: Vec<Process> = processes.iter().flat_map(of).collect();
    // Without keys they are already in the order of the processes, and the
    // threads of each by number.
    if !options.order.is_empty() {
        columns::sort(&mut all, &options.order, false, context);
    }
    vec![all]
}

/// Each process followed by its threads.
fn under<'a>(processes: &'a [Process], threads: &'a [Vec<Process>]) -> Vec<Row<'a>> {
    let groups = processes.iter().zip(threads);
    groups
        .flat_map(|(process, threads)| {
            // `ps` puts the first thread's share of the processor on this line,
            // not the sum of all of them.
            let first = threads.iter().find(|t| t.tid == process.pid);
            let head = Row {
                shows: Shows::Process,
                ..Row::new(first.unwrap_or(process))
            };
            let tail = threads.iter().map(|thread| Row {
                shows: Shows::Thread,
                ..Row::new(thread)
            });
            std::iter::once(head).chain(tail)
        })
        .collect()
}

/// How the table is laid out, on a terminal `screen` wide or into a pipe.
fn page(options: &Options, screen: Option<usize>) -> Page {
    let number = |name: &str| env::var(name).ok()?.parse().ok().filter(|&n| n > 0);
    // `COLUMNS` stands for the width of the screen, and for one in a pipe.
    let screen = number("COLUMNS").or(screen);
    let width = match (options.width, screen) {
        (Width::Columns(columns), _) => Some(columns),
        (Width::Screen, screen) => screen,
        (Width::Wide, screen) => screen.map(|columns| columns.max(132)),
        (Width::Unlimited, _) => None,
    };
    let rows = options.rows.or_else(|| number("LINES")).or_else(|| {
        let terminal = io::stdout().is_terminal();
        terminal_size().filter(|_| terminal).map(|(_, rows)| rows)
    });
    Page {
        header: options.headers != Headers::Never,
        // Into a pipe `ps` takes a page to be 24 rows.
        // A page of one row holds no processes, so it is not repeated.
        every: (options.headers == Headers::Repeat)
            .then(|| rows.unwrap_or(24))
            .filter(|&rows| rows > 1),
        width,
        // A box around lines that wrap would fall apart.
        frame: options.width == Width::Screen,
    }
}

/// Lists the processes once. `false` if there was none to list.
fn run(options: &Options, out: &mut impl Write) -> io::Result<bool> {
    let is_terminal = io::stdout().is_terminal();
    let color = options.color && is_terminal && env::var_os("NO_COLOR").is_none();
    let width = terminal_size()
        .filter(|_| is_terminal)
        .map(|(columns, _)| columns);
    // On a terminal without a choice of columns, neops has its own view.
    let own_view = width.filter(|_| options.format.is_none());

    // The diagrams are for looking around, not for looking something up.
    let mut monitor = own_view
        .filter(|_| !options.compact && !options.select.has_lists())
        .map(|columns| (columns, system::Monitor::new()));
    if monitor.is_some() {
        // CPU usage is measured between two readings.
        std::thread::sleep(Duration::from_millis(200));
    }

    let mut processes = process::read_all()?;
    // As with `ps`, this setting leaves out the threads of the kernel.
    if env::var_os("LIBPROC_HIDE_KERNEL").is_some() {
        processes.retain(|p| p.pid != 2 && p.ppid != 2);
    }
    let mut lines = match &mut monitor {
        Some((columns, monitor)) => {
            dashboard::render(&monitor.snapshot(), &[], &processes, *columns)
        }
        None => Vec::new(),
    };
    options.select.apply(&mut processes);
    let users = process::user_names();
    let mut context = columns::Context::new(users.clone());
    context.true_names = options.true_names;
    context.environment = options.environment;
    context.cumulative = options.cumulative;
    context.numeric = options.numeric;
    context.signal_names = options.signal_names;
    context.date_format = options.date_format.clone();
    let in_tree = options.tree != Tree::None && own_view.is_none();
    // `-q` keeps the order in which the processes were named.
    if options.select.quick.is_none() {
        columns::sort(&mut processes, &options.order, in_tree, &context);
    }

    match own_view {
        Some(columns) => {
            let tree = options.tree != Tree::None;
            let view = display::list(&processes, &users, tree, Some(columns));
            lines.extend(view.head);
            lines.extend(view.body);
            lines.push(display::footer(&processes, None, view.width));
        }
        None => {
            let columns = options.columns();
            let threads = read_threads(&processes, options, &context);
            let rows = match options.threads {
                Threads::None => rows(&processes, options.tree),
                Threads::Rows => threads.iter().flatten().map(Row::new).collect(),
                Threads::Under => under(&processes, &threads),
            };
            let page = page(options, width);
            match width {
                Some(_) => lines = table::colored(&columns, &rows, &context, &page),
                None => {
                    for line in table::plain(&columns, &rows, &context, &page) {
                        writeln!(out, "{line}")?;
                    }
                }
            }
        }
    }
    for line in &lines {
        writeln!(out, "{}", ui::paint(line, color))?;
    }
    Ok(!processes.is_empty())
}

/// The parts of the help, by the names `ps` gives them, and the headings
/// they cover.
const TOPICS: [(&str, &[&str]); 6] = [
    ("simple", &["Which processes"]),
    ("list", &["Chosen by list"]),
    (
        "output",
        &["Which columns", "Order and tree", "Headers and width"],
    ),
    ("threads", &["Threads"]),
    ("misc", &["Other ways to look"]),
    ("all", &[""]),
];

/// The help, or the part of it about `topic`.
fn help(topic: &str) -> Option<String> {
    if topic.is_empty() {
        return Some(HELP.to_string());
    }
    // A topic may be given by its first letter.
    let (_, headings) = TOPICS
        .iter()
        .find(|t| t.0 == topic || (topic.len() == 1 && t.0.starts_with(topic)))?;
    let parts = HELP
        .split("\n\n")
        .filter(|part| headings.iter().any(|h| part.starts_with(h)));
    Some(parts.collect::<Vec<_>>().join("\n\n"))
}

fn main() -> ExitCode {
    let users = |name: &str| {
        let found = process::user_names().into_iter().find(|u| u.1 == name);
        found.map(|u| u.0)
    };
    let groups = |name: &str| {
        let found = process::group_names().into_iter().find(|g| g.1 == name);
        found.map(|g| g.0)
    };
    let setting = |name: &str| env::var(name).ok();
    let lookup = args::Lookup {
        users: &users,
        groups: &groups,
        setting: &setting,
    };
    let options = match args::parse(env::args().skip(1), &lookup) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("neops: {message}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    if options.help {
        match help(&options.topic) {
            Some(text) => println!("{text}"),
            None => {
                eprintln!(
                    "neops: unknown help topic '{}'; there are {}",
                    options.topic,
                    TOPICS.map(|topic| topic.0).join(", ")
                );
                return ExitCode::from(2);
            }
        }
        return ExitCode::SUCCESS;
    }
    if options.version {
        println!("neops {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if options.list_columns {
        let mut out = io::stdout().lock();
        for (name, header) in columns::names() {
            // Stop quietly if the reader has had enough, such as `head`.
            if writeln!(out, "{name:<12} {header:<8}").is_err() {
                break;
            }
        }
        return ExitCode::SUCCESS;
    }

    if let Some(warning) = &options.warning {
        eprintln!("neops: {warning}");
    }

    if options.web_check {
        live::check_web();
        return ExitCode::SUCCESS;
    }
    let result = if options.serve {
        serve::run(options.port, options.anonymous).map(|()| true)
    } else if options.live {
        live::run(options).map(|()| true)
    } else {
        let mut out = io::BufWriter::new(io::stdout().lock());
        run(&options, &mut out).and_then(|found| out.flush().map(|()| found))
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        // As with `ps`: nothing matched.
        Ok(false) => ExitCode::from(1),
        // The reader went away, e.g. `neops -e | head`.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("neops: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words that look like options, such as `-e` or `--sort`.
    fn options(text: &str) -> Vec<&str> {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .filter(|word| word.len() > 1 && word.starts_with('-'))
            .collect()
    }

    /// The man page must not fall behind the program.
    #[test]
    fn man_page_lists_every_option() {
        // Without the changes of font, and with plain dashes.
        let mut page = include_str!("../man/neops.1").to_string();
        for font in ["\\fB", "\\fI", "\\fR", "\\fP"] {
            page = page.replace(font, " ");
        }
        let page = page.replace("\\-", "-");
        let listed = options(&page);
        for option in options(HELP) {
            assert!(listed.contains(&option), "{option} is not in man/neops.1");
        }
    }
}
