//! The panel about one selected process, and the history it draws from.

use std::collections::{HashMap, VecDeque};

use crate::display::{format_memory, format_time, program_name, state_label};
use crate::process::{Details, Process};
use crate::ui::*;

/// How many readings are kept for each process.
const SAMPLES: usize = 120;

#[derive(Clone, Copy)]
pub struct Sample {
    pub cpu: f64,
    pub rss_kib: u64,
}

/// Recent readings of every process, so that opening the panel shows what
/// happened before. The key is pid and start time, as pids get reused.
#[derive(Default)]
pub struct History {
    samples: HashMap<(u32, u64), VecDeque<Sample>>,
}

impl History {
    pub fn record(&mut self, processes: &[Process]) {
        let mut kept = HashMap::with_capacity(processes.len());
        for p in processes {
            let key = (p.pid, p.start_time);
            let mut samples: VecDeque<Sample> = self.samples.remove(&key).unwrap_or_default();
            if samples.len() == SAMPLES {
                samples.pop_front();
            }
            samples.push_back(Sample {
                cpu: p.cpu_percent,
                rss_kib: p.rss_kib,
            });
            kept.insert(key, samples);
        }
        // Processes that have exited are forgotten.
        self.samples = kept;
    }

    pub fn of(&self, p: &Process) -> Vec<Sample> {
        self.samples
            .get(&(p.pid, p.start_time))
            .map(|samples| samples.iter().copied().collect())
            .unwrap_or_default()
    }
}

/// The names from the first process down to `pid`.
fn ancestry(pid: u32, processes: &[Process]) -> Vec<String> {
    let by_pid: HashMap<u32, &Process> = processes.iter().map(|p| (p.pid, p)).collect();
    let mut names = Vec::new();
    let mut next = by_pid.get(&pid);
    // The limit guards against loops caused by reused pids.
    while let Some(p) = next {
        if names.len() >= 32 {
            break;
        }
        names.push(program_name(&p.command));
        next = by_pid.get(&p.ppid);
    }
    names.reverse();
    names
}

/// A round upper end for the CPU chart, so that small loads stay visible.
/// Processes with several threads can use more than 100 %.
fn cpu_scale(peak: f64) -> f64 {
    [10.0, 25.0, 50.0, 100.0]
        .into_iter()
        .find(|&scale| peak <= scale)
        .unwrap_or_else(|| (peak / 100.0).ceil() * 100.0)
}

/// How memory changed over the readings, ignoring changes below 1 %.
fn trend(samples: &[Sample]) -> Span {
    let (Some(first), Some(last)) = (samples.first(), samples.last()) else {
        return span(MUTED, "");
    };
    let change = last.rss_kib as i64 - first.rss_kib as i64;
    let size = change.unsigned_abs();
    if size < (last.rss_kib / 100).max(1024) {
        span(MUTED, "steady")
    } else if change > 0 {
        span(WARN, format!("+{} rising", format_memory(size)))
    } else {
        span(GOOD, format!("-{} falling", format_memory(size)))
    }
}

/// Breaks text into at most `lines` lines of `columns` characters.
fn wrap(text: &str, columns: usize, lines: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut wrapped: Vec<String> = chars
        .chunks(columns.max(1))
        .take(lines)
        .map(|chunk| chunk.iter().collect())
        .collect();
    if chars.len() > columns * lines {
        if let Some(last) = wrapped.last_mut() {
            *last = truncate(&format!("{last}…"), columns);
        }
    }
    wrapped
}

/// The range shown by the memory chart. It zooms in on the readings, but at
/// least a tenth of their size, so that noise does not look like a trend.
fn memory_axis(samples: &[Sample]) -> (f64, f64) {
    let values = samples.iter().map(|s| s.rss_kib);
    let low = values.clone().min().unwrap_or(0) as f64;
    let high = values.max().unwrap_or(0) as f64;
    let size = (high - low).max(high / 10.0).max(1024.0);
    let bottom = ((low + high - size) / 2.0).max(0.0);
    (bottom, bottom + size)
}

/// Two charts next to each other: CPU on the left, memory on the right.
fn charts(samples: &[Sample], height: usize, room: usize) -> Vec<Line> {
    let each = room.saturating_sub(3) / 2;
    let shown = &samples[samples.len().saturating_sub(each)..];

    let now = shown.last().map_or(0.0, |s| s.cpu);
    let scale = cpu_scale(shown.iter().map(|s| s.cpu).fold(0.0, f64::max));
    let cpu: Vec<f64> = shown.iter().map(|s| s.cpu / scale * 100.0).collect();

    let memory_now = shown.last().map_or(0, |s| s.rss_kib);
    let (bottom, top) = memory_axis(shown);
    let memory: Vec<f64> = shown
        .iter()
        .map(|s| (s.rss_kib as f64 - bottom) / (top - bottom) * 100.0)
        .collect();

    let mut title = fit(
        &[
            span(BOLD, format!("CPU {now:.1}%")),
            span(FAINT, format!("  scale {scale}%")),
        ],
        each,
    );
    title.push(span(TEXT, "   "));
    let mut memory_title = vec![
        span(BOLD, format!("Memory {}  ", format_memory(memory_now))),
        trend(shown),
    ];
    let axis = span(
        FAINT,
        format!(
            "  axis {} to {}",
            format_memory(bottom as u64),
            format_memory(top as u64)
        ),
    );
    if width(&memory_title) + width(std::slice::from_ref(&axis)) <= each {
        memory_title.push(axis);
    }
    title.extend(fit(&memory_title, each));

    let mut lines = vec![title];
    let left = timeline(&cpu, height, each);
    let right = timeline(&memory, height, each);
    for (mut line, other) in left.into_iter().zip(right) {
        line.push(span(TEXT, "   "));
        line.extend(other);
        lines.push(line);
    }
    lines
}

/// Resident memory split into what only this process uses, files and sharing.
fn memory_split(p: &Process, details: &Details, room: usize) -> [Line; 2] {
    let total = p.rss_kib.max(1) as f64;
    let parts = [
        (details.anonymous_kib, VIOLET, '█', "private"),
        (details.file_kib, CYAN, '▓', "files"),
        (details.shared_kib, BLUE, '▒', "shared"),
    ];
    let bar: Vec<_> = parts
        .iter()
        .map(|&(kib, style, glyph, _)| (kib as f64 / total, style, glyph))
        .collect();
    let mut legend: Line = parts
        .iter()
        .flat_map(|&(kib, style, glyph, name)| {
            [
                span(style, format!("{glyph} ")),
                span(TEXT, format!("{name} {}   ", format_memory(kib))),
            ]
        })
        .collect();
    legend.push(span(MUTED, "swapped out "));
    let style = if details.swap_kib > 0 { WARN } else { TEXT };
    legend.push(span(style, format_memory(details.swap_kib)));
    [stacked(&bar, room), legend]
}

fn label(name: &str, value: String) -> Line {
    vec![
        span(MUTED, format!("{name} ")),
        span(TEXT, format!("{value}   ")),
    ]
}

/// Places items after each other, starting a new line when one does not fit.
fn flow(items: Vec<Line>, room: usize) -> Vec<Line> {
    let mut lines = vec![Line::new()];
    for mut item in items {
        let used = width(&lines[lines.len() - 1]);
        // The spaces at the end of an item may hang over the edge.
        if used > 0 && used + width(&item).saturating_sub(3) > room {
            lines.push(Line::new());
        }
        let last = lines.len() - 1;
        lines[last].append(&mut item);
    }
    for line in &mut lines {
        if let Some((_, text)) = line.last_mut() {
            text.truncate(text.trim_end().len());
        }
    }
    lines
}

/// What the panel shows about a process.
pub struct Subject<'a> {
    pub process: &'a Process,
    /// `None` if the process exited while being read.
    pub details: Option<Details>,
    pub user: String,
    pub samples: Vec<Sample>,
}

/// Draws the panel. `small` leaves out what a short terminal has no room for.
pub fn render(subject: &Subject, all: &[Process], columns: usize, small: bool) -> Vec<Line> {
    let room = columns.saturating_sub(4);
    let p = subject.process;
    let details = subject.details.clone().unwrap_or_default();

    let facts = vec![
        vec![state_label(p.state), span(TEXT, "  ")],
        label("user", subject.user.clone()),
        label("threads", details.threads.to_string()),
        label("on core", details.core.to_string()),
        label("nice", details.nice.to_string()),
        label("age", format_time(details.age_seconds)),
        label("CPU time", format_time(p.cpu_seconds)),
    ];

    let names: Vec<String> = ancestry(p.pid, all).iter().map(|n| narrow(n)).collect();
    let mut content = flow(facts, room);
    content.push(vec![span(MUTED, "parents "), span(TEXT, names.join(" › "))]);
    content.extend(charts(&subject.samples, if small { 2 } else { 4 }, room));

    let split = memory_split(p, &details, room);
    if small {
        content.push(split[1].clone());
    } else {
        content.extend(split);
    }

    let files = details
        .open_files
        .map_or("no permission".to_string(), |n| n.to_string());
    let kernel = vec![
        label("open files", files),
        label(
            "context switches",
            format!(
                "{} voluntary, {} forced",
                details.voluntary_switches, details.forced_switches
            ),
        ),
        label("virtual memory", format_memory(details.virtual_kib)),
    ];
    content.extend(flow(kernel, room));

    let command_lines = if small { 1 } else { 3 };
    content.extend(
        wrap(&narrow(&p.command), room, command_lines)
            .into_iter()
            .map(|line| vec![span(BOLD, line)]),
    );

    let title = format!("{} · PID {}", narrow(&program_name(&p.command)), p.pid);
    panel(&title, &content, columns)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::process;

    #[test]
    fn keeps_history_only_for_running_processes() {
        let mut history = History::default();
        let processes = [process(1, 0), process(2, 1)];
        for _ in 0..SAMPLES + 5 {
            history.record(&processes);
        }
        assert_eq!(history.of(&processes[0]).len(), SAMPLES);
        history.record(&processes[..1]);
        assert!(history.of(&processes[1]).is_empty());
    }

    #[test]
    fn follows_parents() {
        let processes = [process(1, 0), process(2, 1), process(3, 2)];
        assert_eq!(ancestry(3, &processes), ["p1", "p2", "p3"]);
        let looped = [process(5, 6), process(6, 5)];
        assert_eq!(ancestry(5, &looped).len(), 32);
    }

    #[test]
    fn describes_trends_and_scales() {
        let sample = |rss_kib| Sample { cpu: 0.0, rss_kib };
        assert_eq!(trend(&[sample(100_000), sample(100_500)]).1, "steady");
        assert!(trend(&[sample(10_000), sample(20_000)])
            .1
            .ends_with("rising"));
        // Steady memory is drawn half high, growth uses the whole height.
        let (bottom, top) = memory_axis(&[sample(100_000), sample(100_000)]);
        assert_eq!((bottom, top), (95_000.0, 105_000.0));
        let grown = [sample(100_000), sample(200_000)];
        assert_eq!(memory_axis(&grown), (100_000.0, 200_000.0));
        assert_eq!(cpu_scale(3.0), 10.0);
        assert_eq!(cpu_scale(230.0), 300.0);
        assert_eq!(wrap("abcdefgh", 3, 2), ["abc", "de…"]);
    }

    #[test]
    fn panel_fills_the_width() {
        let processes = [process(1, 0)];
        let subject = Subject {
            process: &processes[0],
            details: Some(Details::default()),
            user: "root".to_string(),
            samples: vec![
                Sample {
                    cpu: 5.0,
                    rss_kib: 100
                };
                200
            ],
        };
        let narrow = render(&subject, &processes, 80, false);
        let text: String = narrow.iter().map(|line| paint(line, false)).collect();
        assert!(text.contains("CPU time 0:00"), "{text}");
        assert!(!text.contains('…'), "{text}");
        for columns in [60, 80, 141] {
            for small in [false, true] {
                for line in render(&subject, &processes, columns, small) {
                    assert_eq!(width(&line), columns, "{}", paint(&line, false));
                }
            }
        }
    }
}
