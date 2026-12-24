//! What happened, for pages that are open. The newest events are kept for a while, so that a
//! page that lost its connection gets what it missed.

use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use serde_json::Value;

const KEPT: usize = 2000;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Event {
    /// Grows with every event, also across restarts.
    pub seq: u64,
    /// `again` means: forget what you have and load everything.
    #[serde(rename = "type")]
    pub kind: String,
    pub data: Value,
}

struct State {
    /// The number of the newest event.
    last: u64,
    kept: VecDeque<Event>,
}

pub struct Events {
    state: Mutex<State>,
    news: Condvar,
}

impl Default for Events {
    fn default() -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        // Milliseconds, so that a program that started again goes on with higher numbers.
        Self::starting_at(now.map_or(1, |d| d.as_millis() as u64))
    }
}

impl Events {
    fn starting_at(last: u64) -> Self {
        let state = State {
            last,
            kept: VecDeque::new(),
        };
        Self {
            state: Mutex::new(state),
            news: Condvar::new(),
        }
    }

    pub fn push(&self, kind: &str, data: Value) {
        let mut state = self.state.lock().unwrap();
        state.last += 1;
        let event = Event {
            seq: state.last,
            kind: kind.to_string(),
            data,
        };
        state.kept.push_back(event);
        if state.kept.len() > KEPT {
            state.kept.pop_front();
        }
        self.news.notify_all();
    }

    /// Events after `since`, waiting for the first one if there are none yet. A `since` that
    /// is too old, or not from here, gives a single `again`.
    pub fn wait(&self, since: u64, longest: Duration) -> Vec<Event> {
        let state = self.state.lock().unwrap();
        let oldest = state.last - state.kept.len() as u64;
        if since < oldest || since > state.last {
            return vec![Event {
                seq: state.last,
                kind: "again".into(),
                data: Value::Null,
            }];
        }
        let wait = self
            .news
            .wait_timeout_while(state, longest, |state| state.last == since);
        let (state, _) = wait.unwrap();
        let new = state.kept.iter().filter(|event| event.seq > since);
        new.cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: Duration = Duration::from_millis(20);

    fn numbers(events: &[Event]) -> Vec<u64> {
        events.iter().map(|e| e.seq).collect()
    }

    #[test]
    fn a_page_gets_what_it_missed_or_starts_again() {
        let events = Events::starting_at(100);
        for since in [0, 99, 101] {
            let new = events.wait(since, SHORT);
            assert_eq!((new[0].kind.as_str(), new[0].seq), ("again", 100));
        }
        assert!(events.wait(100, SHORT).is_empty());
        events.push("a", Value::Null);
        events.push("b", Value::Null);
        assert_eq!(numbers(&events.wait(100, SHORT)), [101, 102]);
        assert_eq!(numbers(&events.wait(101, SHORT)), [102]);
        for _ in 0..KEPT {
            events.push("c", Value::Null);
        }
        assert_eq!(events.wait(101, SHORT)[0].kind, "again");
        assert_eq!(events.wait(102, SHORT).len(), KEPT);
    }

    #[test]
    fn numbers_go_on_after_a_restart() {
        let events = Events::default();
        assert!(events.wait(0, SHORT)[0].seq > 1_767_225_600_000);
    }
}
