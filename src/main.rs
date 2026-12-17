//! neops: a small, modern take on `ps`.

mod actions;
mod canvas;
mod dashboard;
mod detail;
mod display;
mod files;
mod live;
mod memory;
mod process;
mod serve;
mod services;
mod sockets;
mod system;
mod tree;
mod ui;
mod watch;

use std::env;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::time::Duration;

use process::Process;

const HELP: &str = "\
neops - a modern ps

Usage: neops [OPTIONS]

Without options, shows your processes on the current terminal (like ps).

Options:
  -e, -A, --all        show all processes
  -s, --sort <KEY>     sort by pid (default), cpu or mem
      --tree, --forest show the process tree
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
enum Sort {
    Pid,
    Cpu,
    Memory,
}

struct Options {
    all: bool,
    /// `None` if the user did not choose an order.
    sort: Option<Sort>,
    tree: bool,
    live: bool,
    /// Start the task manager in the live web.
    web: bool,
    web_check: bool,
    /// Serve the city to a browser.
    serve: bool,
    /// Hide what tells who and where from the city.
    anonymous: bool,
    port: u16,
    no_mouse: bool,
    compact: bool,
    color: bool,
    help: bool,
}

impl Options {
    fn sort(&self) -> Sort {
        // A live table is most useful with the busiest processes on top.
        let default = if self.live && !self.tree {
            Sort::Cpu
        } else {
            Sort::Pid
        };
        self.sort.unwrap_or(default)
    }
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        all: false,
        sort: None,
        tree: false,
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
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-e" | "-A" | "--all" => options.all = true,
            "-s" | "--sort" => {
                options.sort = match args.next().as_deref() {
                    Some("pid") => Some(Sort::Pid),
                    Some("cpu") => Some(Sort::Cpu),
                    Some("mem") => Some(Sort::Memory),
                    _ => return Err("--sort needs one of: pid, cpu, mem".to_string()),
                }
            }
            "--tree" | "--forest" => options.tree = true,
            "--live" => options.live = true,
            "--web" => (options.live, options.web) = (true, true),
            "--web-check" => options.web_check = true,
            "--serve" => options.serve = true,
            "--anonymous" => options.anonymous = true,
            "--port" => {
                let port = args.next().and_then(|p| p.parse().ok()).filter(|&p| p > 0);
                options.port = port.ok_or("--port needs a number from 1 to 65535")?;
            }
            "--no-mouse" => options.no_mouse = true,
            "--compact" => options.compact = true,
            "--no-color" => options.color = false,
            "-h" | "--help" => options.help = true,
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    // Better to stop than to let someone believe that names are hidden.
    if options.anonymous && !options.serve {
        return Err("--anonymous only works with --serve".to_string());
    }
    // Only the processes of one terminal would make a rather empty screen.
    options.all |= options.live;
    Ok(options)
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

/// Unless `all` is set, keeps what plain `ps` would show: processes of the same
/// user on the same terminal as us.
fn select(processes: &mut Vec<Process>, all: bool) {
    if all {
        return;
    }
    let own_pid = std::process::id();
    let own = processes
        .iter()
        .find(|p| p.pid == own_pid)
        .map(|p| (p.uid, p.tty_nr));
    if let Some((uid, tty_nr)) = own {
        processes.retain(|p| p.uid == uid && p.tty_nr == tty_nr);
    }
}

fn sort(processes: &mut [Process], by: Sort) {
    processes.sort_by(|a, b| match by {
        Sort::Pid => a.pid.cmp(&b.pid),
        Sort::Cpu => b.cpu_percent.total_cmp(&a.cpu_percent),
        Sort::Memory => b.rss_kib.cmp(&a.rss_kib),
    });
}

fn run(options: &Options, out: &mut impl Write) -> io::Result<()> {
    let is_terminal = io::stdout().is_terminal();
    let color = options.color && is_terminal && env::var_os("NO_COLOR").is_none();
    let width = terminal_size()
        .filter(|_| is_terminal)
        .map(|(columns, _)| columns);

    // The diagrams are for people, so they are left out of pipes.
    let mut monitor = width
        .filter(|_| !options.compact)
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
    select(&mut processes, options.all);
    sort(&mut processes, options.sort());

    let view = display::list(&processes, &process::user_names(), options.tree, width);
    lines.extend(view.head);
    lines.extend(view.body);
    if width.is_some() {
        lines.push(display::footer(&processes, None, view.width));
    }
    for line in &lines {
        writeln!(out, "{}", ui::paint(line, color))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let options = match parse_args(env::args().skip(1)) {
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
        serve::run(options.port, options.anonymous)
    } else if options.live {
        live::run(options)
    } else {
        let mut out = io::BufWriter::new(io::stdout().lock());
        run(&options, &mut out).and_then(|()| out.flush())
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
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

    #[test]
    fn anonymous_needs_serve() {
        let parse = |args: &[&str]| parse_args(args.iter().map(|a| a.to_string()));
        assert!(parse(&["--serve", "--anonymous"]).is_ok_and(|o| o.anonymous));
        assert!(parse(&["--anonymous"]).is_err());
        assert!(parse(&["--live", "--anonymous"]).is_err());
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
