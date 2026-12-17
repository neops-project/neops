//! neops: a small, modern take on `ps`.

mod actions;
mod args;
mod canvas;
mod columns;
mod dashboard;
mod detail;
mod display;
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
use columns::Format;
use process::Process;
use table::Tree;

const HELP: &str = "\
neops - a modern ps

Usage: neops [OPTIONS]

Without options, shows your processes on the current terminal (like ps).
Options can be written as for ps: -ef, aux, --pid=1.

Which processes:
  -e, -A, --all        all processes
  -p, --pid <LIST>     these process IDs; a bare number works too
  -u, --user <LIST>    the processes of these users
  a  x                 BSD style: of all users; also without a terminal

Which columns:
  -f                   full: user, parent, start, command
  u                    BSD style: user, processor, memory, state (ps aux)
  -o, --format <LIST>  columns of your choice, such as pid,%mem,comm=NAME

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
  -h, --help           show this help";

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
fn rows(processes: &[Process], tree: Tree) -> Vec<table::Row<'_>> {
    if tree == Tree::None {
        return processes.iter().map(|p| (String::new(), p)).collect();
    }
    // `ps` lists separate trees from the last to the first.
    let mut trees: Vec<Vec<table::Row>> = Vec::new();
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
            rows.push((branch, p));
        }
    }
    trees.into_iter().rev().flatten().collect()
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
    let mut lines = match &mut monitor {
        Some((columns, monitor)) => {
            dashboard::render(&monitor.snapshot(), &[], &processes, *columns)
        }
        None => Vec::new(),
    };
    options.select.apply(&mut processes);
    let users = process::user_names();
    let context = columns::Context::new(users.clone());
    let in_tree = options.tree != Tree::None && own_view.is_none();
    columns::sort(&mut processes, &options.order, in_tree, &context);

    match own_view {
        Some(columns) => {
            let tree = options.tree != Tree::None;
            let view = display::list(&processes, &users, tree, Some(columns));
            lines.extend(view.head);
            lines.extend(view.body);
            lines.push(display::footer(&processes, None, view.width));
        }
        None => {
            let columns = options.format.clone().unwrap_or(Format::Default).columns();
            let rows = rows(&processes, options.tree);
            match width {
                Some(total) => lines = table::colored(&columns, &rows, &context, total),
                None => {
                    for line in table::plain(&columns, &rows, &context) {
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

fn main() -> ExitCode {
    let users = |name: &str| {
        let found = process::user_names().into_iter().find(|u| u.1 == name);
        found.map(|u| u.0)
    };
    let options = match args::parse(env::args().skip(1), &users) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("neops: {message}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    if options.help {
        println!("{HELP}");
        return ExitCode::SUCCESS;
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
