//! Charts of the whole machine over time.

use std::collections::VecDeque;

use super::sampler::Series;
use crate::display::format_memory;
use crate::system::Snapshot;
use crate::ui::*;

pub fn format_rate(bytes: f64) -> String {
    match bytes {
        b if b < 1024.0 => format!("{b:.0} B/s"),
        b if b < 1024.0 * 1024.0 => format!("{:.1} K/s", b / 1024.0),
        b => format!("{:.1} M/s", b / (1024.0 * 1024.0)),
    }
}

fn latest(series: &VecDeque<f64>) -> f64 {
    series.back().copied().unwrap_or(0.0)
}

/// A panel with a chart of values between 0 and `scale`.
fn graph(
    title: &str,
    heading: Line,
    series: &VecDeque<f64>,
    scale: f64,
    height: usize,
    columns: usize,
) -> Vec<Line> {
    let values: Vec<f64> = series.iter().map(|v| v / scale * 100.0).collect();
    let mut content = vec![heading];
    content.extend(timeline(&values, height, columns.saturating_sub(4)));
    panel(title, &content, columns)
}

/// A chart of a transfer rate, scaled to its peak.
fn rate_graph(title: &str, series: &VecDeque<f64>, height: usize, columns: usize) -> Vec<Line> {
    let shown = series.iter().rev().take(columns.saturating_sub(4));
    let peak = shown.copied().fold(0.0, f64::max);
    let heading = vec![
        span(BOLD, format!("{:<12}", format_rate(latest(series)))),
        span(MUTED, format!("peak {}", format_rate(peak))),
    ];
    // Small trickles are not blown up to the full height.
    graph(
        title,
        heading,
        series,
        peak.max(16.0 * 1024.0),
        height,
        columns,
    )
}

/// One short chart per core, several next to each other.
fn cores(snapshot: &Snapshot, series: &Series, columns: usize) -> Vec<Line> {
    let room = columns.saturating_sub(4);
    let count = snapshot.cpu_cores.len();
    let per_row = (room / 24).clamp(1, count.max(1));
    let cell = room / per_row;
    let spark = cell.saturating_sub(12);

    let mut content = vec![Line::new(); count.div_ceil(per_row)];
    for (i, &load) in snapshot.cpu_cores.iter().enumerate() {
        let history = series.cores.get(i);
        let recent: String = history
            .map(|h| {
                let skip = h.len().saturating_sub(spark);
                h.iter().skip(skip).map(|&v| column(v)).collect()
            })
            .unwrap_or_default();
        let rows = content.len();
        let part = [
            span(MUTED, format!("{i:>2} ")),
            span(heat(load), format!("{recent:·>spark$}")),
            span(TEXT, format!(" {load:>5.1}%")),
        ];
        content[i % rows].extend(fit(&part, cell));
    }
    panel("Cores", &content, columns)
}

fn side_by_side(mut left: Vec<Line>, right: Vec<Line>) -> Vec<Line> {
    for (line, mut other) in left.iter_mut().zip(right) {
        line.append(&mut other);
    }
    left
}

pub fn render(snapshot: &Snapshot, series: &Series, columns: usize, rows: usize) -> Vec<Line> {
    let core_panel = cores(snapshot, series, columns);
    // What is left is shared by three rows of charts, each with three lines
    // of border and heading.
    let height = (rows.saturating_sub(core_panel.len() + 9) / 3).clamp(2, 8);
    let half = columns / 2;

    let memory = &snapshot.memory;
    let cpu_heading = vec![
        span(BOLD, format!("{:.1}% ", snapshot.cpu_total)),
        span(MUTED, format!("load {}", snapshot.load)),
    ];
    let memory_heading = vec![
        span(BOLD, format!("{:.1}% ", latest(&series.memory))),
        span(
            MUTED,
            format!(
                "{} of {}, swap {}",
                format_memory(memory.used_kib),
                format_memory(memory.total_kib),
                format_memory(memory.swap_used_kib)
            ),
        ),
    ];

    let mut lines = side_by_side(
        graph("CPU", cpu_heading, &series.cpu, 100.0, height, half),
        graph(
            "Memory",
            memory_heading,
            &series.memory,
            100.0,
            height,
            columns - half,
        ),
    );
    lines.extend(core_panel);
    lines.extend(side_by_side(
        rate_graph("Network ↓ received", &series.received, height, half),
        rate_graph("Network ↑ sent", &series.sent, height, columns - half),
    ));
    lines.extend(side_by_side(
        rate_graph("Disk read", &series.read, height, half),
        rate_graph("Disk written", &series.written, height, columns - half),
    ));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Memory;

    #[test]
    fn panels_fill_the_width() {
        let snapshot = Snapshot {
            hostname: String::new(),
            uptime_seconds: 0,
            load: "1 2 3".to_string(),
            cpu_total: 5.0,
            cpu_cores: vec![10.0; 14],
            memory: Memory::default(),
            pressure: None,
        };
        let series = Series::default();
        for columns in [80, 121] {
            for line in render(&snapshot, &series, columns, 40) {
                assert_eq!(width(&line), columns, "{}", paint(&line, false));
            }
        }
        assert_eq!(format_rate(2048.0), "2.0 K/s");
    }
}
