//! Decodes what the terminal sends for keys and the mouse.

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Key {
    Char(char),
    Enter,
    Escape,
    Backspace,
    Tab,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    CtrlC,
    /// A left click, counted from the top left corner at 0.
    Click {
        column: usize,
        row: usize,
    },
    /// The mouse moved with the left button held down.
    Drag {
        column: usize,
        row: usize,
    },
    Release {
        column: usize,
        row: usize,
    },
    /// Where the pointer was when the wheel was turned; sent just before.
    Pointer {
        column: usize,
        row: usize,
    },
    ScrollUp,
    ScrollDown,
    ShiftUp,
    ShiftDown,
    ShiftLeft,
    ShiftRight,
}

/// An SGR mouse report, the part after `ESC [ <`: `button;column;row` and then
/// `M` for press or `m` for release.
fn mouse(report: &str) -> Option<Vec<Key>> {
    let pressed = report.ends_with('M');
    let mut numbers = report.trim_end_matches(['M', 'm']).split(';');
    let mut next = || numbers.next()?.parse::<usize>().ok();
    let (button, column, row) = (next()?, next()?, next()?);
    let (column, row) = (column.checked_sub(1)?, row.checked_sub(1)?);
    Some(match button {
        0 if pressed => vec![Key::Click { column, row }],
        0 => vec![Key::Release { column, row }],
        // 32 is added while the mouse moves.
        32 => vec![Key::Drag { column, row }],
        // The right button goes back.
        2 if pressed => vec![Key::Escape],
        64 => vec![Key::Pointer { column, row }, Key::ScrollUp],
        65 => vec![Key::Pointer { column, row }, Key::ScrollDown],
        _ => return None,
    })
}

/// Decodes the bytes of one read, which may hold several events.
pub fn parse(bytes: &[u8]) -> Vec<Key> {
    let text = String::from_utf8_lossy(bytes);
    let mut chars = text.chars().peekable();
    let mut keys = Vec::new();
    while let Some(c) = chars.next() {
        let key = match c {
            '\x1b' if matches!(chars.peek(), Some('[' | 'O')) => {
                chars.next();
                // Parameters, then one final character.
                let mut sequence = String::new();
                for c in chars.by_ref() {
                    sequence.push(c);
                    if ('@'..='~').contains(&c) && !(c == '<' && sequence.len() == 1) {
                        break;
                    }
                }
                match sequence.as_str() {
                    "A" => Some(Key::Up),
                    "B" => Some(Key::Down),
                    "C" => Some(Key::Right),
                    "D" => Some(Key::Left),
                    "5~" => Some(Key::PageUp),
                    "6~" => Some(Key::PageDown),
                    "1;2A" => Some(Key::ShiftUp),
                    "1;2B" => Some(Key::ShiftDown),
                    "1;2C" => Some(Key::ShiftRight),
                    "1;2D" => Some(Key::ShiftLeft),
                    "H" | "1~" => Some(Key::Home),
                    "F" | "4~" => Some(Key::End),
                    s => {
                        keys.extend(s.strip_prefix('<').and_then(mouse).into_iter().flatten());
                        None
                    }
                }
            }
            '\x1b' => Some(Key::Escape),
            '\x7f' | '\x08' => Some(Key::Backspace),
            '\r' | '\n' => Some(Key::Enter),
            '\t' => Some(Key::Tab),
            '\x03' => Some(Key::CtrlC),
            c if !c.is_control() => Some(Key::Char(c)),
            _ => None,
        };
        keys.extend(key);
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_keys() {
        assert_eq!(
            parse("m\x1b[A\x1b[6~ä\n\x1b".as_bytes()),
            [
                Key::Char('m'),
                Key::Up,
                Key::PageDown,
                Key::Char('ä'),
                Key::Enter,
                Key::Escape
            ]
        );
        // Unknown and incomplete sequences are ignored.
        assert_eq!(parse(b"\x1b[15~\x1b["), []);
    }

    #[test]
    fn decodes_the_mouse() {
        assert_eq!(
            parse(b"\x1b[<0;10;3M\x1b[<32;12;3M\x1b[<0;12;3m\x1b[<2;1;1M\x1b[<65;4;5Mq"),
            [
                Key::Click { column: 9, row: 2 },
                Key::Drag { column: 11, row: 2 },
                Key::Release { column: 11, row: 2 },
                Key::Escape,
                Key::Pointer { column: 3, row: 4 },
                Key::ScrollDown,
                Key::Char('q')
            ]
        );
        assert_eq!(parse(b"\x1b[1;2A\x1b[1;2D"), [Key::ShiftUp, Key::ShiftLeft]);
    }
}
