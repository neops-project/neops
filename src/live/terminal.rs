//! Puts the terminal into full-screen mode and back.

use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Alternate screen, no line wrapping, hidden cursor and mouse reports.
/// `LEAVE` undoes all of it.
const ENTER: &str = "\x1b[?1049h\x1b[?7l\x1b[?25l\x1b[2J";
const MOUSE_ON: &str = "\x1b[?1000h\x1b[?1002h\x1b[?1006h";
const LEAVE: &str = "\x1b[?1006l\x1b[?1002l\x1b[?1000l\x1b[?7h\x1b[?25h\x1b[?1049l";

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

/// Set when the terminal is closed or neops is asked to end.
static QUIT: AtomicBool = AtomicBool::new(false);

extern "C" fn quit(_signal: i32) {
    QUIT.store(true, Ordering::Relaxed);
}

/// Ends the main loop on SIGHUP and SIGTERM instead of dying at once, so that
/// the terminal is restored and kernel tracing removed.
pub fn catch_quit_signals() {
    extern "C" {
        fn signal(number: i32, handler: extern "C" fn(i32)) -> usize;
    }
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        signal(1, quit);
        signal(2, quit);
        signal(15, quit);
    }
}

pub fn quit_requested() -> bool {
    QUIT.load(Ordering::Relaxed)
}

/// Waits until there is something to read, but no longer than `limit`.
pub fn wait_for_input(limit: Duration) -> bool {
    #[repr(C)]
    struct Request {
        fd: i32,
        events: i16,
        returned: i16,
    }
    extern "C" {
        fn poll(requests: *mut Request, count: u64, milliseconds: i32) -> i32;
    }
    // Standard input, and POLLIN.
    let mut request = Request {
        fd: 0,
        events: 1,
        returned: 0,
    };
    // SAFETY: one request is passed and its count is 1.
    unsafe { poll(&mut request, 1, limit.as_millis() as i32) > 0 }
}
