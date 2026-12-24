//! Collects readings. Every source has its own thread, so a source that hangs, fails or
//! crashes affects only its own metrics. Every two seconds the latest values become one line
//! of history and go to every open page.

use std::{
    collections::{BTreeMap, VecDeque},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde::Serialize;
use serde_json::Value;
use tokio::sync::{broadcast, watch};

use crate::{
    defaults, now,
    sources::{METRICS, Reading, Source},
};

/// The values of all metrics at one moment, in the order of `METRICS`.
pub type Values = [Option<f64>; METRICS.len()];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub at: u64,
    pub values: Values,
}

/// How a source is doing, for the tiles that use it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Health {
    Starting,
    Ok,
    /// The server does not have this hardware.
    Absent,
    Error {
        error: String,
    },
}

#[derive(Debug, PartialEq, Serialize)]
pub struct SourceState {
    #[serde(flatten)]
    pub health: Health,
    pub metrics: &'static [&'static str],
    pub details: Value,
}

struct Slot {
    name: &'static str,
    metrics: &'static [&'static str],
    patience: Duration,
    /// When the last answer came, and when the current look began.
    answered: u64,
    began: u64,
    health: Health,
    values: Vec<(&'static str, f64)>,
    details: Value,
}

pub struct Hub {
    slots: Vec<Mutex<Slot>>,
    lines: RwLock<VecDeque<Line>>,
    updates: broadcast::Sender<Line>,
    /// Told when a list or the health of a source changed, so pages need not wait.
    news: watch::Sender<()>,
    /// One for each source.
    hurry: Vec<Hurry>,
}

/// Ends the wait of a source early.
#[derive(Default)]
struct Hurry {
    asked: Mutex<bool>,
    wake: Condvar,
    /// When the last look that came to an end began.
    looked: AtomicU64,
}

/// Looks once, and turns a crash into an error.
fn look(source: &mut dyn Source) -> Result<Reading, String> {
    catch_unwind(AssertUnwindSafe(|| source.read()))
        .unwrap_or_else(|_| Err("this reading crashed; it will be tried again".into()))
}

/// Wait before the next look. It grows while a source keeps failing.
fn wait_after(failures: u32) -> Duration {
    (defaults::READ_EVERY * 2_u32.pow(failures.min(5))).min(defaults::LONGEST_RETRY)
}

impl Hub {
    /// Starts one thread for each source.
    pub fn start(sources: Vec<Box<dyn Source>>) -> Arc<Self> {
        let slots = sources
            .iter()
            .map(|source| {
                Mutex::new(Slot {
                    name: source.name(),
                    metrics: source.metrics(),
                    patience: source.patience(),
                    answered: 0,
                    began: now(),
                    health: Health::Starting,
                    values: Vec::new(),
                    details: Value::Null,
                })
            })
            .collect();
        let hurry = sources.iter().map(|_| Default::default()).collect();
        let hub = Arc::new(Self {
            hurry,
            slots,
            lines: RwLock::default(),
            updates: broadcast::channel(16).0,
            news: watch::channel(()).0,
        });
        for (index, mut source) in sources.into_iter().enumerate() {
            let hub = hub.clone();
            let name = source.name().to_string();
            thread::Builder::new()
                .name(name)
                .stack_size(256 * 1024)
                .spawn(move || {
                    let mut failures = 0;
                    loop {
                        let began = now();
                        hub.slots[index].lock().unwrap().began = began;
                        let result = look(source.as_mut());
                        failures = if result.is_err() { failures + 1 } else { 0 };
                        let absent = result == Ok(Reading::Absent);
                        if hub.slots[index].lock().unwrap().store(result, now()) {
                            hub.news.send_replace(());
                        }
                        let wait = if absent {
                            defaults::ABSENT_EVERY
                        } else if failures > 0 {
                            wait_after(failures).min(source.retry()).max(source.every())
                        } else {
                            source.every()
                        };
                        let hurry = &hub.hurry[index];
                        hurry.looked.store(began, Ordering::Relaxed);
                        let asked = hurry.asked.lock().unwrap();
                        let waited = hurry.wake.wait_timeout_while(asked, wait, |asked| !*asked);
                        if std::mem::take(&mut *waited.unwrap().0) {
                            source.hurry();
                        }
                    }
                })
                .expect("could not start a thread");
        }
        hub
    }

    /// Takes the latest values as a new line of history.
    pub fn collect(&self, at: u64) -> Line {
        let mut values = Values::default();
        for slot in &self.slots {
            let slot = slot.lock().unwrap();
            if slot.health_at(at) == Health::Ok {
                for (name, value) in &slot.values {
                    if let Some(i) = METRICS.iter().position(|m| m == name) {
                        values[i] = Some(*value).filter(|v| v.is_finite());
                    }
                }
            }
        }
        let line = Line { at, values };
        let mut lines = self.lines.write().unwrap();
        // The server's clock was set back. Times must only grow, so the hour starts again.
        if lines.back().is_some_and(|last| last.at >= at) {
            lines.clear();
        }
        if lines.len() >= defaults::READINGS_KEPT {
            lines.pop_front();
        }
        lines.push_back(line);
        drop(lines);
        // An error only means that no page is open.
        let _ = self.updates.send(line);
        line
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Line> {
        self.updates.subscribe()
    }

    pub fn news(&self) -> watch::Receiver<()> {
        self.news.subscribe()
    }

    /// Has a source look now, and waits until it did. False if that takes too long or fails.
    pub async fn look_now(&self, name: &str) -> bool {
        let Some(index) = self
            .slots
            .iter()
            .position(|slot| slot.lock().unwrap().name == name)
        else {
            return false;
        };
        let asked = now();
        let until = Instant::now() + defaults::STATE_TIME;
        while Instant::now() < until {
            let hurry = &self.hurry[index];
            *hurry.asked.lock().unwrap() = true;
            hurry.wake.notify_one();
            tokio::time::sleep(Duration::from_millis(50)).await;
            // A look that was under way may have seen things as they were before.
            if hurry.looked.load(Ordering::Relaxed) >= asked {
                return self.slots[index].lock().unwrap().health_at(now()) == Health::Ok;
            }
        }
        false
    }

    /// Lines after `since`, oldest first.
    pub fn lines_after(&self, since: u64) -> Vec<Line> {
        let lines = self.lines.read().unwrap();
        lines.iter().filter(|l| l.at > since).copied().collect()
    }

    /// What a page needs whose newest reading is `since`. The second value is true if the
    /// page must forget what it has, because the server's clock was set back since then.
    pub fn catch_up(&self, since: u64) -> (Vec<Line>, bool) {
        let newest = self.lines.read().unwrap().back().map(|line| line.at);
        let again = newest.is_some_and(|newest| newest < since);
        (self.lines_after(if again { 0 } else { since }), again)
    }

    pub fn states(&self, at: u64) -> BTreeMap<&'static str, SourceState> {
        self.slots
            .iter()
            .map(|slot| {
                let slot = slot.lock().unwrap();
                let state = SourceState {
                    health: slot.health_at(at),
                    metrics: slot.metrics,
                    details: slot.details.clone(),
                };
                (slot.name, state)
            })
            .collect()
    }
}

impl Slot {
    /// Keeps the answer. True if a list or the health is not what it was.
    fn store(&mut self, result: Result<Reading, String>, at: u64) -> bool {
        self.answered = at;
        let before = self.health.clone();
        let mut changed = false;
        match result {
            Ok(Reading::Ready { values, details }) => {
                self.health = Health::Ok;
                self.values = values;
                changed = self.details != details;
                self.details = details;
            }
            // A counter that started again says nothing new.
            Ok(Reading::Starting) => self.health = Health::Starting,
            Ok(Reading::Absent) => self.health = Health::Absent,
            Err(error) => {
                eprintln!("{}: {error}", self.name);
                self.health = Health::Error { error };
            }
        }
        changed || self.health != before
    }

    /// The state at `at`. A look that never comes back turns into an error.
    fn health_at(&self, at: u64) -> Health {
        let limit = self.patience.as_millis() as u64;
        let looking = self.began > self.answered || self.answered == 0;
        if looking && at.saturating_sub(self.began) > limit {
            return Health::Error {
                error: "no answer; still waiting for this reading".into(),
            };
        }
        self.health.clone()
    }
}

/// Averages of the lines inside one minute, for the longer history.
pub fn averages(lines: &[Line]) -> Values {
    std::array::from_fn(|i| {
        let known: Vec<f64> = lines.iter().filter_map(|l| l.values[i]).collect();
        (!known.is_empty()).then(|| known.iter().sum::<f64>() / known.len() as f64)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    struct Fake(
        &'static str,
        &'static [&'static str],
        fn() -> Result<Reading, String>,
    );

    impl Source for Fake {
        fn name(&self) -> &'static str {
            self.0
        }
        fn metrics(&self) -> &'static [&'static str] {
            self.1
        }
        fn read(&mut self) -> Result<Reading, String> {
            (self.2)()
        }
    }

    fn ready(values: Vec<(&'static str, f64)>) -> Result<Reading, String> {
        Ok(Reading::Ready {
            values,
            details: Value::Null,
        })
    }

    fn wait_for(what: impl Fn() -> bool) {
        let start = Instant::now();
        while !what() {
            assert!(start.elapsed() < Duration::from_secs(5), "waited too long");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_source_that_hangs_crashes_or_fails_leaves_the_others_working() {
        let hub = Hub::start(vec![
            Box::new(Fake("hangs", &["disk"], || {
                loop {
                    thread::park();
                }
            })),
            Box::new(Fake("crashes", &["temp"], || panic!("on purpose"))),
            Box::new(Fake("fails", &["memp"], || Err("no such file".into()))),
            Box::new(Fake("absent", &["rx"], || Ok(Reading::Absent))),
            Box::new(Fake("works", &["cpu", "load"], || {
                ready(vec![("cpu", 12.5), ("load", f64::NAN)])
            })),
        ]);
        let state = |name, at| hub.states(at).remove(name).unwrap().health;
        wait_for(|| {
            let states = hub.states(now());
            let waiting = |s: &SourceState| s.health == Health::Starting;
            states.values().filter(|s| waiting(s)).count() == 1
        });
        let at = now();
        assert_eq!(state("works", at), Health::Ok);
        assert_eq!(state("absent", at), Health::Absent);
        assert_eq!(state("hangs", at), Health::Starting);
        assert!(
            matches!(state("crashes", at), Health::Error { error } if error.contains("crashed"))
        );
        assert!(matches!(state("fails", at), Health::Error { error } if error == "no such file"));

        let line = hub.collect(at);
        assert_eq!(line.values[0], Some(12.5));
        assert_eq!(
            line.values.iter().flatten().count(),
            1,
            "NaN is not a value"
        );
        assert!(
            matches!(state("hangs", at + 6_100), Health::Error { error } if error.contains("no answer"))
        );
    }

    #[tokio::test]
    async fn a_look_that_is_asked_for_comes_at_once_and_is_hurried() {
        struct Slow(u32, bool);
        impl Source for Slow {
            fn name(&self) -> &'static str {
                "slow"
            }
            fn metrics(&self) -> &'static [&'static str] {
                &[]
            }
            fn every(&self) -> Duration {
                Duration::from_secs(3600)
            }
            fn retry(&self) -> Duration {
                Duration::from_secs(3600)
            }
            fn hurry(&mut self) {
                self.1 = true;
            }
            fn read(&mut self) -> Result<Reading, String> {
                self.0 += 1;
                let hurried = std::mem::take(&mut self.1);
                match self.0 {
                    3 => Err("gone".into()),
                    looks => Ok(Reading::Ready {
                        values: vec![],
                        details: serde_json::json!({ "looks": looks, "hurried": hurried }),
                    }),
                }
            }
        }
        let other = Fake("other", &[], || Ok(Reading::Absent));
        let hub = Hub::start(vec![Box::new(other), Box::new(Slow(0, false))]);
        let details = || hub.states(now())["slow"].details.clone();
        wait_for(|| !details().is_null());
        assert_eq!(details()["hurried"], false);
        assert!(hub.look_now("slow").await);
        let first = details()["looks"].as_u64().unwrap();
        assert!(first >= 2 && details()["hurried"] == true);
        assert!(!hub.look_now("slow").await, "the look failed");
        assert!(!hub.look_now("nothing").await);
    }

    fn slot(answered: u64, began: u64) -> Slot {
        Slot {
            name: "x",
            metrics: &["cpu"],
            patience: defaults::STALE_AFTER,
            answered,
            began,
            health: Health::Ok,
            values: vec![],
            details: Value::Null,
        }
    }

    #[test]
    fn only_a_look_in_progress_can_be_late() {
        assert_eq!(slot(1_000, 900).health_at(100_000), Health::Ok);
        assert_eq!(slot(1_000, 3_000).health_at(9_000), Health::Ok);
        assert_ne!(slot(1_000, 3_000).health_at(9_001), Health::Ok);
    }

    #[test]
    fn history_has_a_limit_and_catches_up() {
        let hub = Hub::start(vec![]);
        let mut updates = hub.subscribe();
        for at in 1..=(defaults::READINGS_KEPT as u64 + 5) {
            hub.collect(at);
        }
        assert!(
            updates.try_recv().is_err(),
            "a slow page is told it missed some"
        );
        let all = hub.lines_after(0);
        assert_eq!(all.len(), defaults::READINGS_KEPT);
        assert_eq!(all[0].at, 6);
        assert_eq!(
            hub.lines_after(1_803)
                .iter()
                .map(|l| l.at)
                .collect::<Vec<_>>(),
            [1_804, 1_805]
        );
    }

    #[test]
    fn a_clock_set_back_starts_the_hour_again() {
        let hub = Hub::start(vec![]);
        assert_eq!(hub.catch_up(50), (vec![], false));
        hub.collect(1_000);
        hub.collect(2_000);
        assert!(!hub.catch_up(2_000).1);
        assert_eq!(hub.catch_up(1_000).0.len(), 1);
        hub.collect(500);
        let (lines, again) = hub.catch_up(2_000);
        assert!(again);
        assert_eq!(lines.iter().map(|l| l.at).collect::<Vec<_>>(), [500]);
        hub.collect(700);
        assert_eq!(hub.lines_after(0).len(), 2);
    }

    #[test]
    fn pages_hear_about_changes_and_only_those() {
        let mut slot = slot(0, 0);
        let list = |n: u64| {
            Ok(Reading::Ready {
                values: vec![],
                details: n.into(),
            })
        };
        assert!(slot.store(list(1), 1));
        assert!(!slot.store(list(1), 2));
        assert!(slot.store(list(2), 3));
        assert!(slot.store(Err("broken".into()), 4));
        assert_eq!(slot.details, 2, "the last list stays");
        assert!(!slot.store(Err("broken".into()), 5));
        assert!(slot.store(list(2), 6));

        let hub = Hub::start(vec![]);
        let mut news = hub.news();
        assert!(!news.has_changed().unwrap());
        hub.news.send_replace(());
        assert!(news.has_changed().unwrap());
        news.mark_unchanged();
        let hub = Hub::start(vec![Box::new(Fake("a", &[], || Ok(Reading::Absent)))]);
        let news = hub.news();
        wait_for(|| news.has_changed().unwrap() || hub.states(0)["a"].health == Health::Absent);
    }

    #[test]
    fn waits_grow_to_a_limit() {
        assert_eq!(wait_after(0), Duration::from_secs(2));
        assert_eq!(wait_after(1), Duration::from_secs(4));
        assert_eq!(wait_after(3), Duration::from_secs(16));
        assert_eq!(wait_after(500), Duration::from_secs(60));
    }

    #[test]
    fn averages_skip_missing_values() {
        let line = |cpu| {
            let mut values = Values::default();
            values[0] = cpu;
            Line { at: 0, values }
        };
        let result = averages(&[line(Some(10.0)), line(None), line(Some(20.0))]);
        assert_eq!(result[0], Some(15.0));
        assert_eq!(result[1], None);
    }
}
