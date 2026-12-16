//! The last minutes, so that the browser can go back and look again.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use super::json;
use crate::watch::events::Member;

/// How far back it goes.
const SPAN: u64 = 15 * 60 * 1000;
/// And how much it may take, on a busy system less than the span.
const BYTES: usize = 96 << 20;
/// The largest stretch that is handed out at once.
const STRETCH: u64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    State,
    Events,
}

struct Entry {
    at: u64,
    kind: Kind,
    data: Arc<str>,
}

/// How long what an ended process did is still kept.
const GONE: u64 = 60 * 1000;

/// One process at one moment. Small, as there are many of them.
struct Sample {
    at: u64,
    cpu: f32,
    rss: u32,
    threads: u32,
    /// Bytes a second: from and to drives, and over the network.
    rates: [f32; 4],
}

#[derive(Default)]
struct Track {
    age: u64,
    seen: u64,
    samples: VecDeque<Sample>,
}

/// What the timeline draws for one moment.
pub struct Point {
    pub at: u64,
    pub cpu: f64,
    pub memory: f64,
    pub network: f64,
    pub disk: f64,
    /// The program using the most CPU, and how much.
    pub busiest: (String, f64),
}

#[derive(Default)]
pub struct History {
    entries: VecDeque<Entry>,
    points: VecDeque<Point>,
    bytes: usize,
    processes: HashMap<u32, Track>,
    tracked: u64,
}

impl History {
    pub fn add(&mut self, at: u64, kind: Kind, data: Arc<str>) {
        self.bytes += data.len();
        self.entries.push_back(Entry { at, kind, data });
        while let Some(oldest) = self.entries.front() {
            if oldest.at + SPAN >= at && self.bytes <= BYTES {
                break;
            }
            self.bytes -= oldest.data.len();
            self.entries.pop_front();
        }
    }

    /// Keeps the course of each process. `traffic` is what each received and
    /// sent since the last time.
    pub fn track(&mut self, at: u64, members: &[Member], traffic: &mut HashMap<u32, (u64, u64)>) {
        let seconds = (at.saturating_sub(self.tracked) as f32 / 1000.0).max(0.1);
        self.tracked = at;
        for m in members {
            let track = self.processes.entry(m.pid).or_default();
            // The number has been given to a new process.
            if m.age < track.age {
                track.samples.clear();
            }
            (track.age, track.seen) = (m.age, at);
            let (sent, received) = traffic.remove(&m.pid).unwrap_or_default();
            track.samples.push_back(Sample {
                at,
                cpu: m.cpu_percent as f32,
                rss: m.rss_kib as u32,
                threads: m.threads,
                rates: [
                    m.read as f32,
                    m.written as f32,
                    received as f32 / seconds,
                    sent as f32 / seconds,
                ],
            });
            while track.samples.front().is_some_and(|s| s.at + SPAN < at) {
                track.samples.pop_front();
            }
        }
        traffic.clear();
        self.processes.retain(|_, track| track.seen + GONE >= at);
    }

    /// The course of one process after the moment `after`.
    pub fn process(&self, pid: u32, after: u64) -> String {
        let samples = self.processes.get(&pid).map(|t| &t.samples);
        json::list(
            samples
                .into_iter()
                .flatten()
                .filter(|s| s.at > after)
                .map(|s| {
                    let mut values = vec![
                        s.at.to_string(),
                        json::number(f64::from(s.cpu)),
                        s.rss.to_string(),
                        s.threads.to_string(),
                    ];
                    values.extend(s.rates.map(|r| json::number(f64::from(r))));
                    json::list(values)
                }),
        )
    }

    pub fn point(&mut self, point: Point) {
        self.points.push_back(point);
        let start = self.entries.front().map_or(0, |e| e.at);
        while self.points.front().is_some_and(|p| p.at < start) {
            self.points.pop_front();
        }
    }

    /// The course of the main readings, from the moment `after` on.
    pub fn timeline(&self, now: u64, after: u64) -> String {
        let points = self.points.iter().filter(|p| p.at > after).map(|p| {
            json::list([
                p.at.to_string(),
                json::number(p.cpu),
                json::number(p.memory),
                json::number(p.network),
                json::number(p.disk),
                json::string(&p.busiest.0),
                json::number(p.busiest.1),
            ])
        });
        let start = self.points.front().map_or(now, |p| p.at);
        json::object(&[
            ("now", now.to_string()),
            ("start", start.to_string()),
            ("points", json::list(points)),
        ])
    }

    /// What happened between two moments, led by the state at the first.
    pub fn replay(&self, from: u64, to: u64) -> String {
        let to = to.min(from.saturating_add(STRETCH));
        let first = self
            .entries
            .iter()
            .rev()
            .find(|e| e.kind == Kind::State && e.at <= from);
        let after = self.entries.iter().filter(|e| e.at > from && e.at <= to);
        let frames = first.into_iter().chain(after).map(|e| {
            let kind = match e.kind {
                Kind::State => "state",
                Kind::Events => "events",
            };
            format!("{{\"at\":{},\"{kind}\":{}}}", e.at, e.data)
        });
        json::object(&[("to", to.to_string()), ("frames", json::list(frames))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_back_and_forgets_the_oldest() {
        let mut history = History::default();
        history.add(1_000, Kind::State, "{\"a\":1}".into());
        history.add(1_500, Kind::Events, "{\"b\":2}".into());
        history.add(2_000, Kind::State, "{\"a\":3}".into());
        assert_eq!(
            history.replay(1_600, 2_000),
            r#"{"to":2000,"frames":[{"at":1000,"state":{"a":1}},{"at":2000,"state":{"a":3}}]}"#
        );
        history.add(2_000 + SPAN, Kind::State, "{}".into());
        assert!(!history.replay(0, 2_000).contains("\"a\":1"));
    }
}
