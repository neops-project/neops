//! The last minutes, so that the browser can go back and look again.

use std::collections::VecDeque;
use std::sync::Arc;

use super::json;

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
