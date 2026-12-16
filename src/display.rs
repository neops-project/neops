//! The process list, as a table or as a tree.

use std::collections::HashMap;

use crate::process::{tty_name, Process};
use crate::tree;
use crate::ui::*;

/// The command column is never narrower than this; other columns give way.
const MIN_COMMAND: usize = 24;
const METER: usize = 6;

pub fn format_memory(kib: u64) -> String {
    match kib {
        0 => "-".to_string(),
        k if k < 1024 => format!("{k} K"),
        k if k < 1024 * 1024 => format!("{:.1} M", k as f64 / 1024.0),
        k => format!("{:.1} G", k as f64 / (1024.0 * 1024.0)),
    }
}

pub fn format_time(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn format_uptime(seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60);
    if days > 0 {
        format!("{days}d {hours}h {minutes}m")
    } else {
        format!("{hours}h {minutes}m")
    }
}

/// Splits a command line into the program name (without its path) and the rest.
fn split_command(command: &str) -> (&str, &str) {
    // Kernel threads look like "[kworker/0:1]", where '/' is not a path.
    if command.starts_with('[') {
        return (command, "");
    }
    // Windows programs under Wine have paths like "C:\\Some Folder\\app.exe".
    let windows = command.get(1..3) == Some(":\\");
    let end = windows
        .then(|| command.to_ascii_lowercase().find(".exe").map(|at| at + 4))
        .flatten()
        .or_else(|| command.find(' '))
        .unwrap_or(command.len());
    let (program, args) = command.split_at(end);
    let separators: &[char] = if windows { &['\\', '/'] } else { &['/'] };
    let name = program.rsplit(separators).find(|part| !part.is_empty());
    (name.unwrap_or(program), args)
}

pub fn program_name(command: &str) -> String {
    split_command(command).0.trim_end_matches(':').to_string()
}

pub fn state_label(state: char) -> Span {
    match state {
        'R' => span(GOOD, "● run   "),
        'S' => span(MUTED, "○ sleep "),
        'D' => span(WARN, "◐ disk  "),
        'T' | 't' => span(WARN, "■ stop  "),
        'Z' => span(BAD, "✖ zombie"),
        'I' => span(FAINT, "◌ idle  "),
        _ => span(FAINT, "? other "),
    }
}

/// Which of the optional columns fit, and how wide the user column is.
struct Columns {
    user: usize,
    show_time: bool,
    show_tty: bool,
    show_meters: bool,
}

impl Columns {
    fn fitting(user: usize, room: Option<usize>) -> Self {
        let mut columns = Columns {
            user,
            show_time: true,
            show_tty: true,
            show_meters: true,
        };
        let Some(room) = room else {
            return columns;
        };
        // Drop the least important columns first.
        for drop in 0..3 {
            if columns.width() + MIN_COMMAND <= room {
                break;
            }
            match drop {
                0 => columns.show_tty = false,
                1 => columns.show_time = false,
                _ => columns.show_meters = false,
            }
        }
        columns
    }

    /// Width of everything left of the command.
    fn width(&self) -> usize {
        width(&self.header()) - "COMMAND".len()
    }

    fn header(&self) -> Line {
        let mut text = format!("{:>7}  ", "PID");
        text += &format!("{:<w$}  ", "USER", w = self.user);
        let (cpu, memory) = if self.show_meters {
            (METER + 6, METER + 9)
        } else {
            (5, 8)
        };
        text += &format!("{:<8}  {:<cpu$}  {:<memory$}  ", "STATE", "CPU %", "MEMORY");
        if self.show_time {
            text += &format!("{:>8}  ", "TIME");
        }
        if self.show_tty {
            text += &format!("{:>3}  ", "NI");
            text += &format!("{:<7}  ", "TTY");
        }
        text += "COMMAND";
        vec![span(MUTED, text)]
    }

    fn row(&self, p: &Process, user: &str, branch: &str, largest_rss: u64) -> Line {
        let mut line = vec![span(CYAN, format!("{:>7}  ", p.pid))];
        let user_style = if p.uid == 0 { VIOLET } else { TEXT };
        let user = truncate(user, self.user);
        line.push(span(user_style, format!("{user:<w$}  ", w = self.user)));
        line.push(state_label(p.state));
        line.push(span(TEXT, "  "));

        // Almost idle processes are dimmed so that busy ones stand out.
        let cpu = p.cpu_percent;
        let style = if cpu < 0.05 { FAINT } else { heat(cpu) };
        if self.show_meters {
            line.extend(meter(cpu / 100.0, METER, style));
            line.push(span(TEXT, " "));
        }
        line.push(span(style, format!("{cpu:>5.1}  ")));

        let share = p.rss_kib as f64 / largest_rss as f64;
        if self.show_meters {
            line.extend(meter(share, METER, BLUE));
            line.push(span(TEXT, " "));
        }
        line.push(span(TEXT, format!("{:>8}  ", format_memory(p.rss_kib))));

        if self.show_time {
            line.push(span(MUTED, format!("{:>8}  ", format_time(p.cpu_seconds))));
        }
        if self.show_tty {
            let style = if p.nice == 0 { FAINT } else { WARN };
            line.push(span(style, format!("{:>3}  ", p.nice)));
            line.push(span(FAINT, format!("{:<7}  ", tty_name(p.tty_nr))));
        }

        let (name, args) = split_command(&p.command);
        let style = match p.state {
            'Z' => BAD,
            'R' => GOOD,
            _ => BOLD,
        };
        line.push(span(FAINT, branch));
        line.push(span(style, narrow(name)));
        line.push(span(MUTED, narrow(args)));
        line
    }
}

/// The panel holding the process list, split so that the body can scroll.
pub struct View {
    pub head: Vec<Line>,
    pub body: Vec<Line>,
    /// The process in each line of `body`.
    pub pids: Vec<u32>,
    /// Total width of the panel.
    pub width: usize,
}

/// Builds the list. Without a `width` (in a pipe) it is plain columns with
/// nothing cut off, so that tools like `grep` get clean lines.
pub fn list(
    processes: &[Process],
    users: &HashMap<u32, String>,
    as_tree: bool,
    width_limit: Option<usize>,
) -> View {
    let user_name = |uid: u32| users.get(&uid).cloned().unwrap_or_else(|| uid.to_string());
    let user_width = processes
        .iter()
        .map(|p| user_name(p.uid).chars().count())
        .max()
        .unwrap_or(0)
        .clamp(4, 14);
    // Memory bars are relative to the largest process shown.
    let largest = processes
        .iter()
        .map(|p| p.rss_kib)
        .max()
        .unwrap_or(0)
        .max(1);

    let rows: Vec<(String, &Process)> = if as_tree {
        tree::arrange(processes)
    } else {
        processes.iter().map(|p| (String::new(), p)).collect()
    };

    let room = width_limit.map(|w| w.saturating_sub(4));
    let columns = Columns::fitting(user_width, room);
    let body: Vec<Line> = rows
        .iter()
        .map(|(branch, p)| columns.row(p, &user_name(p.uid), branch, largest))
        .collect();
    let header = columns.header();
    let pids = rows.iter().map(|(_, p)| p.pid).collect();

    let Some(total) = width_limit else {
        return View {
            head: vec![header],
            body,
            pids,
            width: 0,
        };
    };
    let title = if as_tree { "Process tree" } else { "Processes" };

    View {
        head: vec![
            edge('╭', '╮', &[span(TITLE, title)], total),
            boxed(&header, total),
        ],
        body: body.iter().map(|line| boxed(line, total)).collect(),
        pids,
        width: total,
    }
}

/// Marks a line of the body as selected. The arrow shows it without color too.
pub fn highlight(line: &[Span]) -> Line {
    let text: String = line.iter().map(|(_, text)| text.as_str()).collect();
    let inner: String = text
        .chars()
        .skip(2)
        .take(text.chars().count().saturating_sub(4))
        .collect();
    vec![
        span(FAINT, "│"),
        span("1;38;5;255;48;5;24", format!("▶{inner} ")),
        span(FAINT, "│"),
    ]
}

/// The bottom edge of the list, with totals and optionally the rows shown.
pub fn footer(processes: &[Process], range: Option<String>, columns: usize) -> Line {
    let running = processes.iter().filter(|p| p.state == 'R').count();
    let zombies = processes.iter().filter(|p| p.state == 'Z').count();
    let zombie_style = if zombies > 0 { BAD } else { MUTED };
    let mut label = vec![
        span(
            MUTED,
            match processes.len() {
                1 => "1 process · ".to_string(),
                count => format!("{count} processes · "),
            },
        ),
        span(GOOD, format!("{running} running")),
        span(MUTED, " · "),
        span(zombie_style, format!("{zombies} zombie")),
    ];
    if let Some(range) = range {
        label.push(span(BLUE, format!(" · {range}")));
    }
    edge('╰', '╯', &label, columns)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::process;

    #[test]
    fn list_lines_fill_the_width() {
        let processes = [process(1, 0), process(2, 1)];
        for limit in [Some(60), Some(90), Some(200)] {
            for as_tree in [false, true] {
                let view = list(&processes, &HashMap::new(), as_tree, limit);
                let foot = footer(&processes, None, view.width);
                for line in view.head.iter().chain(&view.body).chain([&foot]) {
                    assert_eq!(width(line), view.width, "{}", paint(line, false));
                }
            }
        }
    }

    #[test]
    fn piped_output_has_no_borders() {
        let view = list(&[process(1, 0)], &HashMap::new(), false, None);
        for line in view.head.iter().chain(&view.body) {
            assert!(!paint(line, false).contains('│'));
        }
    }

    #[test]
    fn drops_columns_in_narrow_terminals() {
        assert!(Columns::fitting(8, Some(200)).show_tty);
        let narrow = Columns::fitting(8, Some(76));
        assert!(!narrow.show_tty && !narrow.show_time && !narrow.show_meters);
    }

    #[test]
    fn highlighting_keeps_the_width() {
        let view = list(&[process(7, 0)], &HashMap::new(), false, Some(80));
        let marked = highlight(&view.body[0]);
        assert_eq!(width(&marked), 80);
        assert!(paint(&marked, false).starts_with("│▶"));
        assert_eq!(view.pids, [7]);
    }

    #[test]
    fn formats_values() {
        assert_eq!(format_memory(512), "512 K");
        assert_eq!(format_memory(1536), "1.5 M");
        assert_eq!(format_time(65), "1:05");
        assert_eq!(format_time(3661), "1:01:01");
        assert_eq!(split_command("/usr/bin/vim a/b"), ("vim", " a/b"));
        assert_eq!(split_command("[kworker/0:1]"), ("[kworker/0:1]", ""));
        assert_eq!(
            split_command("C:\\Program Files\\A\\my app.EXE -x"),
            ("my app.EXE", " -x")
        );
    }
}
