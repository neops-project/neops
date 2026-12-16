//! Drawing primitives: colors, lines of colored text, panels and charts.

// SGR parameters from the 256-color palette. Normal text keeps the terminal's
// own foreground color, so it is readable on dark and light themes.
pub const TEXT: &str = "";
pub const BOLD: &str = "1";
pub const MUTED: &str = "38;5;245";
pub const FAINT: &str = "38;5;240";
pub const BLUE: &str = "38;5;75";
pub const CYAN: &str = "38;5;80";
pub const VIOLET: &str = "38;5;141";
pub const GOOD: &str = "38;5;114";
pub const WARN: &str = "38;5;221";
pub const BAD: &str = "38;5;203";
pub const TITLE: &str = "1;38;5;75";

/// A piece of text in one style.
pub type Span = (&'static str, String);
pub type Line = Vec<Span>;

pub fn span(style: &'static str, text: impl Into<String>) -> Span {
    (style, text.into())
}

pub fn width(line: &[Span]) -> usize {
    line.iter().map(|(_, text)| text.chars().count()).sum()
}

/// Turns a line into a string, with color codes if `color` is set.
pub fn paint(line: &[Span], color: bool) -> String {
    line.iter()
        .map(|(style, text)| {
            if color && !style.is_empty() {
                format!("\x1b[{style}m{text}\x1b[0m")
            } else {
                text.clone()
            }
        })
        .collect()
}

/// Shortens `text` to at most `max` characters.
pub fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else if max == 0 {
        String::new()
    } else {
        let mut short: String = text.chars().take(max - 1).collect();
        short.push('…');
        short
    }
}

/// Breaks text into lines of at most `columns` characters, between words.
pub fn words(text: &str, columns: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= columns => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(truncate(word, columns)),
        }
    }
    lines
}

/// "1 file" or "2 files".
pub fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// Wide characters would push panel borders out of place.
pub fn narrow(text: &str) -> String {
    text.chars()
        .map(|c| if c < '\u{1100}' { c } else { '?' })
        .collect()
}

/// Cuts or pads a line to exactly `columns` characters.
pub fn fit(line: &[Span], columns: usize) -> Line {
    let mut left = columns;
    let mut fitted = Line::new();
    for (style, text) in line {
        let cut = text.chars().count() > left;
        let text = if cut {
            truncate(text, left)
        } else {
            text.clone()
        };
        left -= text.chars().count();
        fitted.push((style, text));
        if cut {
            break;
        }
    }
    fitted.push(span(TEXT, " ".repeat(left)));
    fitted
}

/// The top or bottom edge of a panel, with an optional label set into it.
pub fn edge(left: char, right: char, label: &[Span], columns: usize) -> Line {
    let inner = columns.saturating_sub(2);
    let mut line = vec![span(FAINT, format!("{left}─"))];
    let mut used = 1;
    if !label.is_empty() {
        let room = inner.saturating_sub(4);
        let mut label = fit(label, width(label).min(room));
        label.insert(0, span(TEXT, " "));
        label.push(span(TEXT, " "));
        used += width(&label);
        line.append(&mut label);
    }
    line.push(span(
        FAINT,
        format!("{}{right}", "─".repeat(inner.saturating_sub(used))),
    ));
    line
}

/// One line of panel content between the side borders.
pub fn boxed(content: &[Span], columns: usize) -> Line {
    let mut line = vec![span(FAINT, "│ ")];
    line.extend(fit(content, columns.saturating_sub(4)));
    line.push(span(FAINT, " │"));
    line
}

/// A rounded box of `columns` width around `content`.
pub fn panel(title: &str, content: &[Line], columns: usize) -> Vec<Line> {
    let mut lines = vec![edge('╭', '╮', &[span(TITLE, title)], columns)];
    lines.extend(content.iter().map(|line| boxed(line, columns)));
    lines.push(edge('╰', '╯', &[], columns));
    lines
}

/// Green, yellow or red depending on how high a percentage is.
pub fn heat(percent: f64) -> &'static str {
    if percent >= 80.0 {
        BAD
    } else if percent >= 50.0 {
        WARN
    } else {
        GOOD
    }
}

/// A thin horizontal meter; the filled part is drawn heavier than the track.
pub fn meter(fraction: f64, cells: usize, style: &'static str) -> Line {
    let fraction = fraction.clamp(0.0, 1.0);
    let mut filled = (fraction * cells as f64).round() as usize;
    // Keep small but real values visible.
    if filled == 0 && fraction >= 0.001 {
        filled = 1;
    }
    vec![
        span(style, "━".repeat(filled)),
        span(FAINT, "─".repeat(cells - filled)),
    ]
}

/// Several shares of one bar, such as used and cached memory. Each part has its
/// own character, so that they can be told apart without color too.
pub fn stacked(parts: &[(f64, &'static str, char)], cells: usize) -> Line {
    let mut line = Line::new();
    let (mut sum, mut drawn) = (0.0, 0);
    for &(fraction, style, glyph) in parts {
        sum += fraction.max(0.0);
        // Rounding the running total keeps the segments from drifting.
        let end = ((sum * cells as f64).round() as usize).min(cells);
        line.push(span(style, glyph.to_string().repeat(end - drawn)));
        drawn = end;
    }
    line.push(span(FAINT, "░".repeat(cells - drawn)));
    line
}

/// One block character showing a percentage by its height.
pub fn column(percent: f64) -> char {
    const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    LEVELS[(percent.clamp(0.0, 100.0) / 100.0 * 7.0).round() as usize]
}

/// A column chart `height` lines high for values between 0 and 100. Each value
/// is one column of `bar` characters followed by `gap` spaces.
pub fn chart(values: &[f64], height: usize, bar: usize, gap: usize) -> Vec<Line> {
    const EIGHTHS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    (0..height)
        .rev()
        .map(|row| {
            let text: String = values
                .iter()
                .map(|value| {
                    let total = (value.clamp(0.0, 100.0) / 100.0 * (height * 8) as f64).round();
                    let mut cell = (total as usize).saturating_sub(row * 8).min(8);
                    // A baseline shows that there is a value at all.
                    if row == 0 {
                        cell = cell.max(1);
                    }
                    format!(
                        "{}{}",
                        EIGHTHS[cell].to_string().repeat(bar),
                        " ".repeat(gap)
                    )
                })
                .collect();
            // Color by height, so that peaks stand out.
            let level = (row + 1) as f64 / height as f64;
            let style = if level > 0.75 {
                VIOLET
            } else if level > 0.4 {
                BLUE
            } else {
                CYAN
            };
            vec![span(style, text)]
        })
        .collect()
}

/// A chart over time, `room` wide with the newest value at the right edge.
/// Values are between 0 and 100.
pub fn timeline(values: &[f64], height: usize, room: usize) -> Vec<Line> {
    let shown = &values[values.len().saturating_sub(room)..];
    let empty = room - shown.len();
    let mut lines = chart(shown, height, 1, 0);
    for (row, line) in lines.iter_mut().enumerate() {
        // A dotted baseline where there are no readings yet.
        let fill = if row + 1 == height { "·" } else { " " };
        line.insert(0, span(FAINT, fill.repeat(empty)));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_have_equal_width() {
        let content = [vec![span(TEXT, "x".repeat(50))], vec![]];
        for line in panel("a very long title indeed", &content, 20) {
            assert_eq!(width(&line), 20, "{}", paint(&line, false));
        }
    }

    #[test]
    fn wraps_between_words() {
        assert_eq!(words("a bb ccc dddddd", 4), ["a bb", "ccc", "ddd…"]);
    }

    #[test]
    fn bars_have_the_requested_width() {
        for fraction in [0.0, 0.004, 0.5, 1.0, 3.0] {
            assert_eq!(width(&meter(fraction, 6, GOOD)), 6);
        }
        assert_eq!(paint(&meter(0.5, 4, GOOD), false), "━━──");
        let parts = [(0.33, BLUE, '█'), (0.33, VIOLET, '▓'), (0.9, GOOD, '▒')];
        assert_eq!(width(&stacked(&parts, 10)), 10);
    }

    #[test]
    fn charts_scale_with_the_value() {
        let lines: Vec<String> = chart(&[0.0, 50.0, 100.0], 2, 1, 0)
            .iter()
            .map(|line| paint(line, false))
            .collect();
        assert_eq!(lines, ["  █", "▁██"]);
    }
}
