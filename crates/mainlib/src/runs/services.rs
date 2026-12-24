//! Services and timers, asked from `systemctl`. Its list is cheap, so that is read each time.
//! Details cost more, and are read when the list changed or have become old.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use serde::Serialize;
use serde_json::json;

use super::{Seen, times};
use crate::{
    command::run,
    defaults, now,
    sources::{Reading, Source},
};

const DETAILS: &str = "-p Id,Description,LoadState,ActiveState,SubState,Result,ExecMainStatus,\
StateChangeTimestamp,UnitFileState,MainPID,MemoryCurrent,NRestarts,NextElapseUSecRealtime,\
NextElapseUSecMonotonic,LastTriggerUSec,Unit,TimersCalendar,TimersMonotonic";

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Service {
    pub name: String,
    pub about: String,
    /// In plain words: running, finished, stopped, failed, starting, stopping.
    pub state: &'static str,
    /// Why it stopped, if something went wrong.
    pub why: Option<String>,
    pub since: Option<u64>,
    /// Whether it starts with the server, as systemd says it: enabled, disabled, static and so on.
    pub boot: String,
    pub pid: Option<u64>,
    pub memory: Option<u64>,
    pub restarts: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Timer {
    pub name: String,
    pub about: String,
    pub schedule: Vec<String>,
    pub next: Option<u64>,
    pub last: Option<u64>,
    /// The service it starts.
    pub starts: String,
}

const OWN: [&str; 2] = ["mainlib-helper@", "mainlib-watch@"];

type Block<'a> = HashMap<&'a str, Vec<&'a str>>;

/// Splits the answer of `systemctl show` into units, each with its properties.
fn blocks(text: &str) -> Vec<Block<'_>> {
    let mut blocks = vec![Block::new()];
    for line in text.lines() {
        match line.split_once('=') {
            Some((name, value)) => blocks
                .last_mut()
                .unwrap()
                .entry(name)
                .or_default()
                .push(value),
            None if line.is_empty() => blocks.push(Block::new()),
            None => {}
        }
    }
    blocks.retain(|block| block.contains_key("Id"));
    blocks
}

fn get<'a>(block: &Block<'a>, name: &str) -> &'a str {
    let values = block.get(name);
    values.and_then(|v| v.first()).copied().unwrap_or_default()
}

/// The state in one plain word.
fn state(active: &str, sub: &str) -> &'static str {
    match (active, sub) {
        ("active", "exited") => "finished",
        ("active" | "reloading", _) => "running",
        ("activating", "auto-restart") => "restarting",
        ("activating", _) => "starting",
        ("deactivating", _) => "stopping",
        ("failed", _) => "failed",
        _ => "stopped",
    }
}

fn why(result: &str, exit: &str) -> Option<String> {
    let words = match result {
        "" | "success" => return None,
        "exit-code" => return Some(format!("it ended with error {exit}")),
        "signal" => "a signal ended it",
        "core-dump" => "it crashed",
        "timeout" => "it took too long to start or stop",
        "watchdog" => "it stopped answering",
        "oom-kill" => "the server ran out of memory",
        "start-limit-hit" => "it failed too often in a short time",
        "resources" => "the server could not give it what it needs",
        other => return Some(other.replace('-', " ")),
    };
    Some(words.into())
}

fn service(block: &Block) -> Service {
    let number = |name| get(block, name).parse::<u64>().ok();
    let state = state(get(block, "ActiveState"), get(block, "SubState"));
    let up = matches!(state, "running" | "starting" | "stopping");
    let failing = matches!(state, "failed" | "restarting");
    let exit = get(block, "ExecMainStatus");
    Service {
        name: get(block, "Id").trim_end_matches(".service").into(),
        about: get(block, "Description").into(),
        state,
        why: why(get(block, "Result"), exit).filter(|_| failing),
        since: times::moment(get(block, "StateChangeTimestamp")),
        boot: get(block, "UnitFileState").into(),
        pid: number("MainPID").filter(|pid| *pid > 0),
        // Without a limit to it, systemd says a number near 2^64 or "[not set]".
        memory: number("MemoryCurrent").filter(|bytes| up && *bytes < 1 << 60),
        restarts: number("NRestarts").unwrap_or(0),
    }
}

/// `{ OnCalendar=daily ; next_elapse=… }` becomes `daily`.
fn schedule(entry: &str) -> Option<String> {
    let entry = entry.trim_start_matches("{ ").split(" ; ").next()?;
    let (kind, value) = entry.split_once('=')?;
    Some(match kind {
        "OnBootUSec" | "OnStartupUSec" => format!("{value} after the server starts"),
        "OnUnitActiveUSec" | "OnUnitInactiveUSec" => format!("every {value}"),
        "OnActiveUSec" => format!("{value} after it is turned on"),
        _ => value.into(),
    })
}

fn timer(block: &Block, booted: Option<u64>) -> Timer {
    let schedules = ["TimersCalendar", "TimersMonotonic"];
    let schedules = schedules.iter().filter_map(|name| block.get(name));
    let after = times::span(get(block, "NextElapseUSecMonotonic"));
    let next = times::moment(get(block, "NextElapseUSecRealtime"));
    Timer {
        name: get(block, "Id").trim_end_matches(".timer").into(),
        about: get(block, "Description").into(),
        schedule: schedules.flatten().filter_map(|s| schedule(s)).collect(),
        next: next.or(booted.zip(after).map(|(booted, after)| booted + after)),
        last: times::moment(get(block, "LastTriggerUSec")),
        starts: get(block, "Unit").trim_end_matches(".service").into(),
    }
}

/// Services that could be started and are not in memory, from `systemctl list-unit-files`.
fn never_started(text: &str, known: &[Service]) -> Vec<Service> {
    let lines = text.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        Some((words.next()?.strip_suffix(".service")?, words.next()?))
    });
    lines
        .filter(|(name, boot)| {
            matches!(*boot, "enabled" | "disabled")
                && !name.ends_with('@')
                && !known.iter().any(|s| s.name == *name)
        })
        .map(|(name, boot)| Service {
            name: name.into(),
            about: String::new(),
            state: "stopped",
            why: None,
            since: None,
            boot: boot.into(),
            pid: None,
            memory: None,
            restarts: 0,
        })
        .collect()
}

pub struct Services {
    root: PathBuf,
    seen: Arc<Seen>,
    /// The list that the details belong to, and when they were read.
    list: String,
    read_at: Option<Instant>,
    details: serde_json::Value,
}

impl Services {
    pub fn new(root: &Path, seen: Arc<Seen>) -> Self {
        Self {
            root: root.to_path_buf(),
            seen,
            list: String::new(),
            read_at: None,
            details: serde_json::Value::Null,
        }
    }

    fn booted(&self) -> Option<u64> {
        let text = std::fs::read_to_string(self.root.join("proc/uptime")).ok()?;
        let seconds: f64 = text.split(' ').next()?.parse().ok()?;
        now().checked_sub((seconds * 1000.0) as u64)
    }
}

fn systemctl(args: &[&str]) -> Result<String, String> {
    let output = run("systemctl", args, defaults::COMMAND_TIME)?;
    output.ok_or("systemctl is missing")?.good("systemctl")
}

impl Source for Services {
    fn name(&self) -> &'static str {
        "services"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &[]
    }

    fn every(&self) -> Duration {
        defaults::SERVICES_EVERY
    }

    fn read(&mut self) -> Result<Reading, String> {
        if !self.root.join("run/systemd/system").exists() {
            return Ok(Reading::Absent);
        }
        let list = systemctl(&[
            "list-units",
            "--all",
            "--type=service,timer",
            "--plain",
            "--no-legend",
            "--full",
            "--no-pager",
        ])?;
        let old = self
            .read_at
            .is_none_or(|at| at.elapsed() > defaults::DETAILS_EVERY);
        if old || list != self.list {
            let mut args = vec!["show", "*.service", "*.timer", "--no-pager"];
            args.extend(DETAILS.split(' '));
            let text = systemctl(&args)?;
            let files = systemctl(&[
                "list-unit-files",
                "--type=service",
                "--plain",
                "--no-legend",
                "--no-pager",
            ])?;
            let mut units = blocks(&text);
            // Names that others only mention, and that are not on this server.
            units.retain(|unit| get(unit, "LoadState") == "loaded");
            let (timers, services): (Vec<_>, Vec<_>) = units
                .iter()
                .partition(|unit| get(unit, "Id").ends_with(".timer"));
            let mut services: Vec<_> = services.into_iter().map(service).collect();
            services.extend(never_started(&files, &services));
            // The dashboard's own helpers, which come and go with each question.
            services.retain(|s| !OWN.iter().any(|own| s.name.starts_with(own)));
            services.sort_by(|a, b| a.name.cmp(&b.name));
            let booted = self.booted();
            let mut timers: Vec<_> = timers.into_iter().map(|t| timer(t, booted)).collect();
            timers.sort_by_key(|t| (t.next.unwrap_or(u64::MAX), t.name.clone()));
            *self.seen.services.lock().unwrap() = Some(services.clone());
            self.details = json!({ "services": services, "timers": timers });
            self.list = list;
            self.read_at = Some(Instant::now());
        }
        Ok(Reading::Ready {
            values: Vec::new(),
            details: self.details.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOW: &str = "\
MainPID=65
Result=success
NRestarts=2
ExecMainStatus=0
MemoryCurrent=2379776
Id=web.service
Description=The web server
LoadState=loaded
ActiveState=active
SubState=running
UnitFileState=enabled
StateChangeTimestamp=Thu 2026-12-24 04:57:17 UTC

Result=exit-code
ExecMainStatus=3
MemoryCurrent=18446744073709551615
MainPID=0
Id=broken.service
ActiveState=failed
SubState=failed
StateChangeTimestamp=

Unit=clean.service
TimersMonotonic={ OnUnitActiveUSec=1d ; next_elapse=0 }
TimersMonotonic={ OnBootUSec=15min ; next_elapse=18min 11.470152s }
NextElapseUSecRealtime=
NextElapseUSecMonotonic=1min 30s
LastTriggerUSec=
Id=clean.timer
ActiveState=active

Unit=backup.service
TimersCalendar={ OnCalendar=*-*-* 03:00:00 ; next_elapse=Fri 2026-12-25 03:00:00 UTC }
NextElapseUSecRealtime=Fri 2026-12-25 03:00:00 UTC
NextElapseUSecMonotonic=infinity
LastTriggerUSec=Thu 2026-12-24 03:00:00 UTC
Id=backup.timer
";

    #[test]
    fn services_are_told_in_plain_words() {
        let units = blocks(SHOW);
        assert_eq!(units.len(), 4);
        let web = service(&units[0]);
        assert_eq!(
            (&*web.name, web.state, &*web.boot),
            ("web", "running", "enabled")
        );
        assert_eq!(web.since, Some(1_798_088_237_000));
        assert_eq!((web.pid, web.restarts), (Some(65), 2));
        assert_eq!((web.memory, web.why), (Some(2_379_776), None));
        let broken = service(&units[1]);
        assert_eq!(broken.state, "failed");
        assert_eq!(broken.why.as_deref(), Some("it ended with error 3"));
        assert_eq!(
            (broken.pid, broken.memory, broken.since),
            (None, None, None)
        );
    }

    #[test]
    fn every_state_has_a_word() {
        for (active, sub, word) in [
            ("active", "running", "running"),
            ("active", "exited", "finished"),
            ("reloading", "reload", "running"),
            ("activating", "start", "starting"),
            ("activating", "auto-restart", "restarting"),
            ("deactivating", "stop-sigterm", "stopping"),
            ("inactive", "dead", "stopped"),
            ("failed", "failed", "failed"),
        ] {
            assert_eq!(state(active, sub), word);
        }
        assert_eq!(why("success", "0"), None);
        assert_eq!(
            why("oom-kill", "0").unwrap(),
            "the server ran out of memory"
        );
        assert_eq!(why("new-reason", "0").unwrap(), "new reason");
    }

    #[test]
    fn timers_say_when_and_how_often() {
        let units = blocks(SHOW);
        let clean = timer(&units[2], Some(1_000_000));
        assert_eq!(
            clean.schedule,
            ["every 1d", "15min after the server starts"]
        );
        assert_eq!((clean.next, clean.last), (Some(1_090_000), None));
        assert_eq!(clean.starts, "clean");
        assert_eq!(timer(&units[2], None).next, None);
        let backup = timer(&units[3], Some(1_000_000));
        assert_eq!(backup.schedule, ["*-*-* 03:00:00"]);
        assert_eq!(backup.next, Some(1_798_167_600_000));
        assert_eq!(backup.last, Some(1_798_081_200_000));
    }

    #[test]
    fn services_that_never_started_are_there_too() {
        let known = [service(&blocks(SHOW)[0])];
        let files = "web.service enabled enabled\nidle.service disabled enabled\n\
             part.service static -\nshell@.service disabled -\n";
        let more = never_started(files, &known);
        let names: Vec<_> = more.iter().map(|s| (&*s.name, &*s.boot)).collect();
        assert_eq!(names, [("idle", "disabled")]);
        assert_eq!(more[0].state, "stopped");
    }

    #[test]
    fn a_server_without_systemd_has_no_services() {
        let root = crate::testing::temp_dir();
        let mut source = Services::new(&root, Arc::default());
        assert_eq!(source.read(), Ok(Reading::Absent));
    }
}
