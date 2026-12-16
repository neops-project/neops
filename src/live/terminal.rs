//! Puts the terminal into full-screen mode and back.

use std::io::{self, Write};
use std::process::{Command, Stdio};

/// Alternate screen, no line wrapping, hidden cursor and mouse reports.
/// `LEAVE` undoes all of it.
const ENTER: &str = "\x1b[?1049h\x1b[?7l\x1b[?25l\x1b[2J";
const MOUSE_ON: &str = "\x1b[?1000h\x1b[?1006h";
const LEAVE: &str = "\x1b[?1006l\x1b[?1000l\x1b[?7h\x1b[?25h\x1b[?1049l";

fn stty(args: &[&str]) -> io::Result<String> {
    let output = Command::new("stty")
        .args(args)
        .stdin(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("stty failed"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Restores the terminal when dropped, also after an error or a panic.
pub struct Terminal {
    saved: String,
}

impl Terminal {
    pub fn enter(mouse: bool) -> io::Result<Self> {
        let terminal = Terminal {
            saved: stty(&["-g"])?,
        };
        // Deliver single key presses without echo, let reads time out after
        // 0.1 s, and receive Ctrl+C as a key so that we can clean up.
        stty(&["-icanon", "-echo", "-isig", "min", "0", "time", "1"])?;
        print!("{ENTER}");
        if mouse {
            print!("{MOUSE_ON}");
        }
        Ok(terminal)
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // Nothing useful can be done if restoring fails.
        let mut out = io::stdout();
        let _ = out.write_all(LEAVE.as_bytes());
        let _ = out.flush();
        let _ = stty(&[&self.saved]);
    }
}
