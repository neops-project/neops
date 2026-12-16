//! The windows that open on top of a view.

use super::input::Key;
use crate::actions::{Signal, Target};
use crate::canvas::Rect;
use crate::ui::*;

const WIDTH: usize = 62;
const BUTTON: &str = "1;38;5;255;48;5;238";
const DANGER: &str = "1;38;5;255;48;5;160";

#[derive(Debug, Clone, PartialEq)]
pub enum Dialog {
    /// Asks before a signal is sent.
    Confirm {
        target: Target,
        signal: Signal,
        warning: Option<&'static str>,
    },
    /// A list of signals to choose from.
    Signals {
        target: Target,
        selected: usize,
        warning: Option<&'static str>,
    },
    Priority {
        target: Target,
        nice: i32,
    },
    Help,
}

/// What to do after a key press in a dialog.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Stay,
    Close,
    Send(Target, Signal),
    Renice(Target, i32),
}

/// A drawn dialog with the places that can be clicked, each acting like a key.
pub struct Drawing {
    pub lines: Vec<Line>,
    pub buttons: Vec<(Rect, Key)>,
}

impl Dialog {
    pub fn handle(&mut self, key: Key) -> Outcome {
        if matches!(key, Key::Escape | Key::Backspace) {
            return Outcome::Close;
        }
        match self {
            Dialog::Help => match key {
                Key::Click { .. } | Key::ScrollUp | Key::ScrollDown => Outcome::Stay,
                Key::Drag { .. } | Key::Release { .. } | Key::Pointer { .. } => Outcome::Stay,
                _ => Outcome::Close,
            },
            // Only an explicit yes sends the signal; Enter does not.
            Dialog::Confirm { target, signal, .. } => match key {
                Key::Char('y' | 'Y') => Outcome::Send(target.clone(), *signal),
                Key::Char('n' | 'N' | 'q') | Key::Enter => Outcome::Close,
                _ => Outcome::Stay,
            },
            Dialog::Signals {
                target,
                selected,
                warning,
            } => match key {
                Key::Up => {
                    *selected = selected.saturating_sub(1);
                    Outcome::Stay
                }
                Key::Down => {
                    *selected = (*selected + 1).min(Signal::ALL.len() - 1);
                    Outcome::Stay
                }
                Key::Enter | Key::Char('1'..='6') => {
                    if let Key::Char(digit) = key {
                        *selected = digit as usize - '1' as usize;
                    }
                    // Choosing a signal still asks for confirmation.
                    *self = Dialog::Confirm {
                        target: target.clone(),
                        signal: Signal::ALL[*selected],
                        warning: *warning,
                    };
                    Outcome::Stay
                }
                Key::Char('q') => Outcome::Close,
                _ => Outcome::Stay,
            },
            Dialog::Priority { target, nice } => match key {
                Key::Left => {
                    *nice = (*nice - 1).max(-20);
                    Outcome::Stay
                }
                Key::Right => {
                    *nice = (*nice + 1).min(19);
                    Outcome::Stay
                }
                Key::Enter => Outcome::Renice(target.clone(), *nice),
                Key::Char('q') => Outcome::Close,
                _ => Outcome::Stay,
            },
        }
    }

    pub fn render(&self, columns: usize) -> Drawing {
        let width = WIDTH.min(columns);
        let mut content: Vec<Line> = Vec::new();
        // Line of the content, column inside it, width and key of each button.
        let mut buttons: Vec<(usize, usize, usize, Key)> = Vec::new();
        let mut button_row = |content: &mut Vec<Line>, parts: &[(&'static str, &str, Key)]| {
            let mut line = Line::new();
            for &(style, label, key) in parts {
                let text = format!(" {label} ");
                buttons.push((content.len(), width_of(&line), text.chars().count(), key));
                line.push(span(style, text));
                line.push(span(TEXT, "  "));
            }
            content.push(line);
        };
        let about = |target: &Target| {
            vec![
                span(BOLD, narrow(&target.name)),
                span(MUTED, format!("  PID {}", target.pid)),
            ]
        };

        let title = match self {
            Dialog::Confirm {
                target,
                signal,
                warning,
            } => {
                content.push(about(target));
                content.push(vec![
                    span(WARN, signal.name()),
                    span(TEXT, format!("  {}", signal.description())),
                ]);
                if let Some(warning) = warning {
                    content.push(vec![span(BAD, *warning)]);
                }
                content.push(Line::new());
                button_row(
                    &mut content,
                    &[
                        (DANGER, "y  yes, send it", Key::Char('y')),
                        (BUTTON, "n  cancel", Key::Char('n')),
                    ],
                );
                "Are you sure?"
            }
            Dialog::Signals {
                target, selected, ..
            } => {
                content.push(about(target));
                content.push(Line::new());
                for (i, signal) in Signal::ALL.iter().enumerate() {
                    let marked = i == *selected;
                    let style = if marked { BUTTON } else { TEXT };
                    let arrow = if marked { "▶" } else { " " };
                    buttons.push((content.len(), 0, width, Key::Char((b'1' + i as u8) as char)));
                    content.push(vec![
                        span(style, format!("{arrow} {} {:<8}", i + 1, signal.name())),
                        span(MUTED, format!(" {}", signal.description())),
                    ]);
                }
                "Send a signal"
            }
            Dialog::Priority { target, nice } => {
                content.push(about(target));
                content.push(Line::new());
                let mut slider = vec![span(MUTED, "high ")];
                for value in -20..=19 {
                    slider.push(if value == *nice {
                        span(TITLE, "█")
                    } else {
                        span(FAINT, "─")
                    });
                }
                slider.push(span(MUTED, " low"));
                content.push(slider);
                content.push(vec![span(BOLD, format!("nice {nice}"))]);
                content.push(vec![span(
                    WARN,
                    "Without root you cannot raise the priority again.",
                )]);
                content.push(Line::new());
                button_row(
                    &mut content,
                    &[
                        (BUTTON, "←", Key::Left),
                        (BUTTON, "→", Key::Right),
                        (DANGER, "enter  apply", Key::Enter),
                        (BUTTON, "esc  cancel", Key::Escape),
                    ],
                );
                "Priority"
            }
            Dialog::Help => {
                for (keys, what) in [
                    ("Enter, →", "go into what is selected"),
                    ("Esc, ←", "back the way you came (or right click)"),
                    ("1-6, Tab", "switch tabs; same number again: its top"),
                    ("↑↓ ← →", "move around in pictures"),
                    ("g v", "family graph, or memory of a process"),
                    ("e", "explain the selection (System view)"),
                    ("/", "search by name, command, user or PID"),
                    ("k", "end a process (SIGTERM)"),
                    ("K", "force it to end (SIGKILL)"),
                    ("z", "freeze or resume"),
                    ("s", "choose another signal"),
                    ("n", "change the priority"),
                    ("c m p", "sort by CPU, memory or PID"),
                    ("t", "table or tree"),
                    ("a", "all processes or this terminal"),
                    ("d", "show or hide the diagrams"),
                    ("space", "pause"),
                    ("+ -", "speed; in the web: zoom (0 fits all)"),
                    ("web", "drag; wheel zooms; ⇧arrows o p u"),
                    ("mouse, q", "click things and use the wheel; quit"),
                ] {
                    content.push(vec![span(CYAN, format!("{keys:<10}")), span(TEXT, what)]);
                }
                "Keys"
            }
        };

        let lines = panel(title, &content, width);
        // Skip the top border and the left border with its space.
        let buttons = buttons
            .into_iter()
            .map(|(line, column, w, key)| {
                let area = Rect {
                    x: column + 2,
                    y: line + 1,
                    w,
                    h: 1,
                };
                (area, key)
            })
            .collect();
        Drawing { lines, buttons }
    }
}

fn width_of(line: &Line) -> usize {
    crate::ui::width(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Target {
        Target {
            pid: 42,
            start_time: 7,
            name: "demo".to_string(),
        }
    }

    #[test]
    fn only_yes_sends_a_signal() {
        let mut dialog = Dialog::Confirm {
            target: target(),
            signal: Signal::Kill,
            warning: None,
        };
        assert_eq!(dialog.handle(Key::Enter), Outcome::Close);
        assert_eq!(dialog.handle(Key::Char('n')), Outcome::Close);
        assert_eq!(dialog.handle(Key::Char('x')), Outcome::Stay);
        assert_eq!(
            dialog.handle(Key::Char('y')),
            Outcome::Send(target(), Signal::Kill)
        );
    }

    #[test]
    fn choosing_a_signal_asks_first() {
        let mut dialog = Dialog::Signals {
            target: target(),
            selected: 0,
            warning: None,
        };
        dialog.handle(Key::Down);
        dialog.handle(Key::Down);
        assert_eq!(dialog.handle(Key::Enter), Outcome::Stay);
        assert!(matches!(
            dialog,
            Dialog::Confirm {
                signal: Signal::Stop,
                ..
            }
        ));
    }

    #[test]
    fn dialogs_have_one_width() {
        let dialog = Dialog::Priority {
            target: target(),
            nice: 0,
        };
        for line in dialog.render(100).lines {
            assert_eq!(width(&line), WIDTH);
        }
    }
}
