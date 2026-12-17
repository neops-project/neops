//! Prints chosen columns: exactly like `ps` into a pipe, with the look of neops
//! on a terminal.

use crate::columns::{locale, value, Column, Context, Key};
use crate::display;
use crate::process::Process;
use crate::ui::*;

/// The last column of a boxed table is at least this wide.
const MIN_LAST: usize = 8;
const METER: usize = 6;

/// How parents and children are shown.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Tree {
    #[default]
    None,
    /// `--forest`, `f` and `--tree`: branches.
    Branches,
    /// `-H`: indented.
    Indented,
}

/// A process with what is drawn in front of its command.
pub type Row<'a> = (String, &'a Process);

fn pad(text: &str, width: usize, right: bool) -> String {
    let blank = " ".repeat(width.saturating_sub(locale::cells(text)));
    if right {
        blank + text
    } else {
        text.to_string() + &blank
    }
}

/// Text columns are cut to their width, except where a line may run on.
fn cut(column: &Column, text: String, last: bool) -> String {
    let text_column = matches!(column.key, Key::Comm | Key::Args | Key::Cgroup | Key::Wchan);
    if text_column && !last {
        let mut left = column.width;
        let fits = |&c: &char| {
            let places = locale::cell(c);
            let fits = places <= left;
            left = left.saturating_sub(places);
            fits
        };
        text.chars().take_while(fits).collect()
    } else {
        text
    }
}

/// Puts the cells of a line in their places. As `ps` does, a value that is too
/// long takes its room from the padding of the columns after it.
fn join(columns: &[Column], texts: &[String]) -> String {
    let mut line = String::new();
    let (mut length, mut place) = (0, 0);
    for (i, (column, text)) in columns.iter().zip(texts).enumerate() {
        let taken = locale::cells(text);
        // Where the text should begin: a right-aligned one ends at its place.
        let start = match column.right {
            true => (place + column.width).saturating_sub(taken),
            false => place,
        };
        let gap = match i {
            0 => start,
            _ => start.saturating_sub(length).max(1),
        };
        // Nothing follows an empty last column, not even blanks.
        if i + 1 < columns.len() || !text.is_empty() {
            line.extend(std::iter::repeat_n(' ', gap));
        }
        line.push_str(text);
        length += gap + taken;
        place += column.width + 1;
    }
    line
}

fn header_line(columns: &[Column]) -> Option<String> {
    if columns.iter().all(|c| c.header.is_empty()) {
        return None;
    }
    let headers: Vec<String> = columns.iter().map(|c| c.header.clone()).collect();
    Some(join(columns, &headers))
}

/// The cells of a row, with the tree in front of the command.
fn texts(columns: &[Column], row: &Row, context: &Context) -> Vec<String> {
    let (branch, process) = row;
    let tree_at = columns.iter().position(Column::names_the_command);
    columns
        .iter()
        .enumerate()
        .map(|(i, column)| {
            let mut text = value(column, process, context);
            if Some(i) == tree_at {
                text = format!("{branch}{text}");
            }
            cut(column, text, i + 1 == columns.len())
        })
        .collect()
}

/// The lines as `ps` prints them.
pub fn plain(columns: &[Column], rows: &[Row], context: &Context) -> Vec<String> {
    let lines = rows
        .iter()
        .map(|row| join(columns, &texts(columns, row, context)));
    header_line(columns).into_iter().chain(lines).collect()
}

/// The color of a value.
fn style(column: &Column, p: &Process, text: &str) -> &'static str {
    let percent = || text.trim().parse::<f64>().unwrap_or(0.0);
    match column.key {
        Key::Pid => CYAN,
        Key::User | Key::Ruser if p.uid == 0 => VIOLET,
        Key::Cpu | Key::C if percent() < 0.05 => FAINT,
        Key::Cpu | Key::C => heat(percent()),
        Key::Mem | Key::Rss | Key::Vsz => TEXT,
        Key::Stat | Key::State => match p.state {
            'R' => GOOD,
            'D' | 'T' | 't' => WARN,
            'Z' => BAD,
            _ => MUTED,
        },
        Key::Tty if p.tty_nr == 0 => FAINT,
        Key::Nice if p.nice != 0 => WARN,
        Key::Comm | Key::Args => match p.state {
            'Z' => BAD,
            'R' => GOOD,
            _ => BOLD,
        },
        Key::Time | Key::BsdTime | Key::Ppid => MUTED,
        _ => TEXT,
    }
}

/// Which columns get a bar in front of the number.
fn metered(column: &Column) -> bool {
    matches!(column.key, Key::Cpu | Key::Mem) && !column.header.is_empty()
}

/// The table in a box of at most `total` characters, with bars where there is
/// room. Narrow terminals and queries without headers get colors only.
pub fn colored(columns: &[Column], rows: &[Row], context: &Context, total: usize) -> Vec<Line> {
    let fixed = |meters: bool| -> usize {
        let before = &columns[..columns.len().saturating_sub(1)];
        before
            .iter()
            .map(|c| c.width + 1 + if meters && metered(c) { METER + 1 } else { 0 })
            .sum()
    };
    let room = total.saturating_sub(4);
    let last = columns.last().map_or(0, |c| c.width.min(MIN_LAST));
    let meters = fixed(true) + last <= room;
    let boxed_table = header_line(columns).is_some() && fixed(meters) + last <= room;
    // Where the last column has to end.
    let limit = if boxed_table { room } else { total };

    let lines: Vec<Line> = rows
        .iter()
        .map(|row| {
            let (branch, process) = row;
            let mut line = Line::new();
            let tree_at = columns.iter().position(Column::names_the_command);
            for (i, column) in columns.iter().enumerate() {
                if i > 0 {
                    line.push(span(TEXT, " "));
                }
                let text = value(column, process, context);
                let color = style(column, process, &text);
                if meters && metered(column) {
                    let share = text.trim().parse::<f64>().unwrap_or(0.0) / 100.0;
                    let bar = if column.key == Key::Cpu { color } else { BLUE };
                    line.extend(meter(share, METER, bar));
                    line.push(span(TEXT, " "));
                }
                let branch = if Some(i) == tree_at {
                    branch.as_str()
                } else {
                    ""
                };
                if i + 1 == columns.len() {
                    let left = limit.saturating_sub(width(&line));
                    let text = narrow(&text);
                    let shown = truncate(&format!("{branch}{text}"), left);
                    let drawn = shown.chars().count().min(branch.chars().count());
                    line.push(span(FAINT, shown.chars().take(drawn).collect::<String>()));
                    let rest: String = shown.chars().skip(drawn).collect();
                    line.push(span(color, pad(&rest, 0, column.right)));
                } else {
                    let text = cut(column, format!("{branch}{}", narrow(&text)), false);
                    line.push(span(color, pad(&text, column.width, column.right)));
                }
            }
            line
        })
        .collect();

    let mut header = Line::new();
    for (i, column) in columns.iter().enumerate() {
        let extra = if meters && metered(column) {
            METER + 1
        } else {
            0
        };
        let wide = column.width + extra;
        let text = if i + 1 == columns.len() && !column.right {
            column.header.clone()
        } else {
            // With a bar the title stands over the bar, not over the number.
            pad(&column.header, wide, column.right && extra == 0)
        };
        if i > 0 {
            header.push(span(TEXT, " "));
        }
        header.push(span(MUTED, text));
    }

    if !boxed_table {
        // As `ps` does, what does not fit on the screen is cut off.
        let head = header_line(columns).map(|_| header);
        let cut = |line: Line| {
            if width(&line) > total {
                fit(&line, total)
            } else {
                line
            }
        };
        return head.into_iter().chain(lines).map(cut).collect();
    }
    let processes: Vec<Process> = rows.iter().map(|r| r.1.clone()).collect();
    let mut all = vec![
        edge('╭', '╮', &[span(TITLE, "Processes")], total),
        boxed(&header, total),
    ];
    all.extend(lines.iter().map(|line| boxed(line, total)));
    all.push(display::footer(&processes, None, total));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::columns::Format;
    use crate::tree::tests::process;
    use std::collections::HashMap;

    fn rows(processes: &[Process]) -> Vec<Row<'_>> {
        processes.iter().map(|p| (String::new(), p)).collect()
    }

    #[test]
    fn prints_like_ps() {
        let processes = [process(1, 0)];
        let context = Context::new(HashMap::new());
        let lines = plain(&Format::Default.columns(), &rows(&processes), &context);
        assert_eq!(lines[0], "    PID TTY          TIME CMD");
        assert_eq!(lines[1], "      1 ?        00:00:00 p1");
        // Without headers there is no header line.
        let bare = vec![Column::named("pid").map(|c| c.titled("")).unwrap()];
        assert_eq!(plain(&bare, &rows(&processes), &context), ["      1"]);
    }

    #[test]
    fn boxed_lines_fill_the_width() {
        let processes = [process(1, 0), process(2, 1)];
        let context = Context::new(HashMap::new());
        // 80 is the classic terminal, in which `aux` has to fit.
        for total in [80, 100, 160] {
            let lines = colored(&Format::User.columns(), &rows(&processes), &context, total);
            for line in &lines {
                assert_eq!(width(line), total, "{}", paint(line, false));
            }
        }
        for line in colored(&Format::User.columns(), &rows(&processes), &context, 50) {
            assert!(width(&line) <= 50, "{}", paint(&line, false));
        }
    }
}
