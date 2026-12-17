//! What the kernel has to say, from `/dev/kmsg`. Most systems only let root
//! read it.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;

use super::{anon, json};

const HIDDEN: &str = "hidden in anonymous mode";
use crate::process::sanitize;

/// Messages kept; the newest ones.
const KEPT: usize = 12;
/// Notices and everything worse; the rest is chatter.
const NOTICE: u8 = 5;
/// `O_NONBLOCK`: do not wait for the next message.
const NONBLOCK: i32 = 0o4000;

#[derive(Debug, PartialEq)]
struct Line {
    number: u64,
    level: u8,
    /// Seconds after the machine started.
    at: u64,
    text: String,
}

/// One record, such as `6,339,5140900,-;NET: Registered PF_INET6`.
fn parse(record: &str) -> Option<Line> {
    let (head, text) = record.split_once(';')?;
    let mut fields = head.split(',');
    let priority: u32 = fields.next()?.parse().ok()?;
    let number = fields.next()?.parse().ok()?;
    let micros: u64 = fields.next()?.parse().ok()?;
    Some(Line {
        number,
        level: (priority & 7) as u8,
        at: micros / 1_000_000,
        // Further lines only give details for programs to read.
        text: sanitize(text.lines().next()?),
    })
}

pub struct KernelLog {
    /// Missing if we may not read it.
    file: Option<File>,
    recent: VecDeque<Line>,
}

impl KernelLog {
    pub fn open() -> Self {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(NONBLOCK)
            .open("/dev/kmsg")
            .ok();
        KernelLog {
            file,
            recent: VecDeque::new(),
        }
    }

    /// Takes what came since the last time, and returns the newest messages as
    /// JSON, or `null` if the log cannot be read.
    pub fn read(&mut self) -> String {
        let Some(file) = &mut self.file else {
            return "null".to_string();
        };
        let mut record = [0; 8192];
        // Each read gives one message. The first time there are thousands.
        for _ in 0..20_000 {
            match file.read(&mut record) {
                Ok(0) => break,
                Ok(length) => {
                    let text = String::from_utf8_lossy(&record[..length]);
                    if let Some(line) = parse(&text).filter(|l| l.level <= NOTICE) {
                        self.recent.push_back(line);
                        if self.recent.len() > KEPT {
                            self.recent.pop_front();
                        }
                    }
                }
                // Messages were overwritten before we got to them.
                Err(e) if e.kind() == ErrorKind::BrokenPipe => {}
                Err(_) => break,
            }
        }
        json::list(self.recent.iter().map(|line| {
            json::list([
                line.number.to_string(),
                line.level.to_string(),
                line.at.to_string(),
                // Messages of the kernel can name anything: devices and their serial
                // numbers, networks, files.
                json::string(if anon::active() { HIDDEN } else { &line.text }),
            ])
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_record() {
        let line = parse("12,7,5140900,-;usb 1-2: gone\n SUBSYSTEM=usb\n").unwrap();
        assert_eq!(
            line,
            Line {
                number: 7,
                level: 4,
                at: 5,
                text: "usb 1-2: gone".to_string(),
            }
        );
        assert_eq!(parse("no record"), None);
    }
}
