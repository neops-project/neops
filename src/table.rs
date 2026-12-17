//! Prints chosen columns: exactly like `ps` into a pipe, with the look of neops
//! on a terminal.

use crate::columns::{self, locale, of, value, Column, Context, Key, Of};
use crate::display;
use crate::extra;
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

/// Where threads appear.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Threads {
    #[default]
    None,
    /// `-L`, `-T` and `H`: each thread as a row of its own.
    Rows,
    /// `m`: below their process.
    Under,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Headers {
    #[default]
    Once,
    /// `--no-headers`, `h`.
    Never,
    /// `--headers`: again on every page.
    Repeat,
}

/// How wide a line may be.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Width {
    #[default]
    Screen,
    /// `--width`.
    Columns(usize),
    /// `w`: at least 132.
    Wide,
    /// `ww`.
    Unlimited,
}

/// What of a process a row is about.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shows {
    All,
    /// With the threads below: only what they share.
    Process,
    /// Only what is its own.
    Thread,
}

/// A process or thread with what is drawn in front of its command.
pub struct Row<'a> {
    pub branch: String,
    pub process: &'a Process,
    pub shows: Shows,
}

impl<'a> Row<'a> {
    pub fn new(process: &'a Process) -> Self {
        Row {
            branch: String::new(),
            process,
            shows: Shows::All,
        }
    }

    /// The text of one cell, without the tree.
    fn cell(&self, column: &Column, context: &Context) -> String {
        let blank = match self.shows {
            Shows::All => false,
            Shows::Process => of(column.key) == Of::Thread,
            Shows::Thread => of(column.key) == Of::Process,
        };
        if blank {
            "-".to_string()
        } else {
            value(column, self.process, context)
        }
    }
}

/// How the table is laid out.
#[derive(Debug, Clone, Copy)]
pub struct Page {
    pub header: bool,
    /// The height of a page, if the header is repeated on each.
    pub every: Option<usize>,
    /// Where lines are cut, if anywhere.
    pub width: Option<usize>,
    /// Whether a box is drawn around it on a terminal.
    pub frame: bool,
}

fn pad(text: &str, width: usize, right: bool) -> String {
    let blank = " ".repeat(width.saturating_sub(locale::cells(text)));
    if right {
        blank + text
    } else {
        text.to_string() + &blank
    }
}

/// Columns of text, which are cut when they do not fit.
fn is_text(column: &Column) -> bool {
    match column.key {
        Key::Comm | Key::Args | Key::Cgroup | Key::Wchan => true,
        Key::Extra(extra) => extra::is_text(extra),
        _ => false,
    }
}

/// The first `room` places of a text.
fn first(text: &str, room: usize) -> String {
    let mut left = room;
    let fits = |&c: &char| {
        let places = locale::cell(c);
        let fits = places <= left;
        left = left.saturating_sub(places);
        fits
    };
    text.chars().take_while(fits).collect()
}

/// Values are cut to their column, except where a line may run on.
fn cut(column: &Column, text: String, last: bool) -> String {
    let name = match column.key {
        Key::User | Key::Ruser | Key::Group | Key::Rgroup => true,
        Key::Extra(extra) => extra::is_name(extra),
        _ => false,
    };
    if last || locale::cells(&text) <= column.width {
        text
    } else if is_text(column) {
        first(&text, column.width)
    } else if columns::is_signals(column.key) {
        // Whole names that leave room for a plus sign.
        let fit = text.get(..column.width).and_then(|start| start.rfind(','));
        fit.map_or(text.clone(), |end| format!("{}+", &text[..end]))
    } else if name {
        // Names that do not fit end in a plus sign, as with `ps`.
        first(&text, column.width.saturating_sub(1)) + "+"
    } else {
        text
    }
}

/// The places `ps` believes a value takes. It counts the bytes of the dates it
/// translates, so that one in another script moves the columns after it.
fn measured(column: &Column, text: &str) -> usize {
    match column.key {
        Key::Lstart | Key::StartTime => text.len(),
        _ => locale::cells(text),
    }
}

/// Puts the cells of a line in their places. As `ps` does, a value that is too
/// long takes its room from the padding of the columns after it. `taken` says
/// how long a text is.
fn join(
    columns: &[Column],
    texts: &[String],
    width: Option<usize>,
    measure: fn(&Column, &str) -> usize,
) -> String {
    let mut line = String::new();
    let (mut length, mut place) = (0, 0);
    for (i, (column, text)) in columns.iter().zip(texts).enumerate() {
        let taken = measure(column, text);
        // Where the text should begin: a right-aligned one ends where its column
        // does, but one that is too wide does not begin before the column.
        let start = match column.right {
            true => place + column.width.saturating_sub(taken),
            false => place,
        };
        let gap = match i {
            0 => start,
            _ => start.saturating_sub(length).max(1),
        };
        let last = i + 1 == columns.len();
        let mut text = text.clone();
        let mut taken = taken;
        // `ps` ends a line that is too long at the next multiple of the width
        // that leaves the text some room.
        if let Some(width) = width.filter(|_| last && is_text(column)) {
            let before = length + gap;
            let end = (before + 3).div_ceil(width).saturating_mul(width);
            text = first(&text, end - before);
            taken = locale::cells(&text);
        }
        line.extend(std::iter::repeat_n(' ', gap));
        line.push_str(&text);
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
    Some(join(columns, &headers, None, |_, text| locale::cells(text)))
}

/// The cells of a row, with the tree in front of the command.
fn texts(columns: &[Column], row: &Row, context: &Context) -> Vec<String> {
    let tree_at = columns.iter().position(Column::names_the_command);
    columns
        .iter()
        .enumerate()
        .map(|(i, column)| {
            let mut text = row.cell(column, context);
            if Some(i) == tree_at {
                text = format!("{}{text}", row.branch);
            }
            cut(column, text, i + 1 == columns.len())
        })
        .collect()
}

/// Puts the header above the lines, or above every page of them.
fn headed<L: Clone>(header: Option<L>, lines: Vec<L>, every: Option<usize>) -> Vec<L> {
    let Some(header) = header else {
        return lines;
    };
    let per_page = every.map_or(usize::MAX, |rows| rows.saturating_sub(1).max(1));
    if lines.is_empty() {
        return vec![header];
    }
    let pages = lines.chunks(per_page);
    pages
        .flat_map(|page| std::iter::once(header.clone()).chain(page.iter().cloned()))
        .collect()
}

/// The lines as `ps` prints them.
pub fn plain(columns: &[Column], rows: &[Row], context: &Context, page: &Page) -> Vec<String> {
    let lines = rows
        .iter()
        .map(|row| {
            let texts = texts(columns, row, context);
            join(columns, &texts, page.width, measured)
        })
        .collect();
    let header = header_line(columns).filter(|_| page.header);
    headed(header, lines, page.every)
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

/// The table in a box as wide as the page, with bars where there is room.
/// Narrow terminals, wide output and queries without headers get colors only.
pub fn colored(columns: &[Column], rows: &[Row], context: &Context, page: &Page) -> Vec<Line> {
    let total = page.width.unwrap_or(usize::MAX);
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
    let headed_table = page.header && header_line(columns).is_some();
    let boxed_table = page.frame && headed_table && fixed(meters) + last <= room;
    // Where the last column has to end.
    let limit = if boxed_table { room } else { total };

    let lines: Vec<Line> = rows
        .iter()
        .map(|row| {
            let (branch, process) = (&row.branch, row.process);
            let mut line = Line::new();
            let tree_at = columns.iter().position(Column::names_the_command);
            for (i, column) in columns.iter().enumerate() {
                if i > 0 {
                    line.push(span(TEXT, " "));
                }
                let text = row.cell(column, context);
                let color = if text == "-" {
                    FAINT
                } else {
                    style(column, process, &text)
                };
                if meters && metered(column) && text == "-" {
                    line.push(span(TEXT, " ".repeat(METER + 1)));
                } else if meters && metered(column) {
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
                    let before = width(&line);
                    // A width that was asked for works as it does for `ps`.
                    let end = if page.frame {
                        limit
                    } else {
                        (before + 3).div_ceil(total).saturating_mul(total)
                    };
                    let left = end.saturating_sub(before);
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

    let header = headed_table.then_some(header);
    let lines = headed(header.clone(), lines, page.every);
    if !boxed_table {
        // As `ps` does, what does not fit on the screen is cut off.
        let cut = |line: Line| {
            if page.frame && width(&line) > total {
                fit(&line, total)
            } else {
                line
            }
        };
        return lines.into_iter().map(cut).collect();
    }
    let counted = rows
        .iter()
        .filter(|row| row.shows != Shows::Thread && row.process.tid == row.process.pid);
    let processes: Vec<Process> = counted.map(|row| row.process.clone()).collect();
    let mut all = vec![edge('╭', '╮', &[span(TITLE, "Processes")], total)];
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
        processes.iter().map(Row::new).collect()
    }

    fn page(width: Option<usize>) -> Page {
        Page {
            header: true,
            every: None,
            width,
            frame: true,
        }
    }

    #[test]
    fn prints_like_ps() {
        let processes = [process(1, 0)];
        let context = Context::new(HashMap::new());
        let columns = Format::Default.columns();
        let lines = plain(&columns, &rows(&processes), &context, &page(None));
        assert_eq!(lines[0], "    PID TTY          TIME CMD");
        assert_eq!(lines[1], "      1 ?        00:00:00 p1");
        // Without headers there is no header line.
        let bare = vec![Column::named("pid").map(|c| c.titled("")).unwrap()];
        assert_eq!(
            plain(&bare, &rows(&processes), &context, &page(None)),
            ["      1"]
        );
    }

    #[test]
    fn repeats_and_cuts_like_ps() {
        let mut processes = [process(1, 0), process(2, 1), process(3, 1)];
        processes[0].name = "a-long-name".to_string();
        let context = Context::new(HashMap::new());
        let columns = [Column::named("pid"), Column::named("comm")];
        let columns: Vec<Column> = columns.into_iter().flatten().collect();
        let mut paged = page(None);
        paged.every = Some(3);
        let lines = plain(&columns, &rows(&processes), &context, &paged);
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[0], lines[3]);
        // Too narrow for the numbers: the text ends at a multiple of the width.
        let lines = plain(&columns, &rows(&processes), &context, &page(Some(5)));
        assert_eq!(lines[0], "    PID COMMAND");
        assert_eq!(lines[1].len(), 15);
    }

    #[test]
    fn shortens_signal_names_as_ps_does() {
        let mut column = Column::named("caught").unwrap();
        (column.width, column.right) = (27, false);
        let text = "TRAP,BUS,FPE,KILL,USR1,SEGV,PIPE".to_string();
        assert_eq!(cut(&column, text.clone(), false), "TRAP,BUS,FPE,KILL,USR1+");
        assert_eq!(cut(&column, text.clone(), true), text);
    }

    #[test]
    fn a_width_asked_for_does_not_cut_headers() {
        let processes = [process(1, 0)];
        let context = Context::new(HashMap::new());
        let columns = Format::User.columns();
        let mut narrow = page(Some(40));
        narrow.frame = false;
        let lines = colored(&columns, &rows(&processes), &context, &narrow);
        assert!(paint(&lines[0], false).ends_with("COMMAND"));
        assert!(paint(&lines[1], false).contains("/usr/bin/p1"));
    }

    #[test]
    fn boxed_lines_fill_the_width() {
        let processes = [process(1, 0), process(2, 1)];
        let context = Context::new(HashMap::new());
        // 80 is the classic terminal, in which `aux` has to fit.
        for total in [80, 100, 160] {
            let columns = Format::User.columns();
            let lines = colored(&columns, &rows(&processes), &context, &page(Some(total)));
            for line in &lines {
                assert_eq!(width(line), total, "{}", paint(line, false));
            }
        }
        let columns = Format::User.columns();
        for line in colored(&columns, &rows(&processes), &context, &page(Some(50))) {
            assert!(width(&line) <= 50, "{}", paint(&line, false));
        }
    }
}
