//! `mainlib-blender job`: the locked-away side. systemd starts it for one job, as the person but
//! without their home folder, the network or anything else a script could misuse (see `job_unit`
//! in the dashboard's plugins/install.rs). It starts Blender once, passes on what happens, and
//! ends. When it ends, systemd ends everything that the job left running.

use std::{
    env,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::{
            net::{UnixListener, UnixStream},
            process::{CommandExt, ExitStatusExt},
        },
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What runs inside Blender.
const JOB: &str = include_str!("job.py");
/// The files that a job can leave for the page.
pub const RESULTS: [&str; 2] = ["scene.json", "scene.bin"];
pub const LONGEST_ORDER: u64 = 2 * 1024 * 1024;
const LONGEST_LINE: usize = 2000;
const LONGEST_LOG: usize = 2 * 1024 * 1024;
const LONGEST_REPORT: u64 = 64 * 1024;
const LOOK_EVERY: Duration = Duration::from_millis(50);
const WEIGH_EVERY: Duration = Duration::from_secs(1);
/// So often it says that it is still there.
const ALIVE_EVERY: Duration = Duration::from_secs(5);
/// How long the last words of an ended Blender may take to arrive.
const LAST_WORDS: Duration = Duration::from_secs(2);

/// What to do. The program outside sends one of these.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Order {
    pub blender: PathBuf,
    /// The .blend file to open, or Blender's own empty start file.
    pub open: Option<PathBuf>,
    /// For job.py.
    pub request: Value,
    pub seconds: u64,
    pub memory: u64,
}

/// What comes back, one line of JSON for each.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    Hello,
    Alive,
    Log(String),
    /// From job.py. A script could have written it, so it is never trusted.
    Report(Value),
    /// The content of a file follows this line.
    File {
        name: String,
        size: u64,
    },
    /// Nothing if it went well, or why it did not.
    End(Option<String>),
}

struct Out(Mutex<UnixStream>);

impl Out {
    fn send(&self, line: &Line) -> io::Result<()> {
        let mut text = serde_json::to_vec(line)?;
        text.push(b'\n');
        self.0.lock().unwrap().write_all(&text)
    }

    fn send_file(&self, name: &str, path: &Path) -> io::Result<()> {
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut line = serde_json::to_vec(&Line::File {
            name: name.into(),
            size,
        })?;
        line.push(b'\n');
        let mut out = self.0.lock().unwrap();
        out.write_all(&line)?;
        // Never more or less than was said, whatever happens to the file
        let sent = io::copy(&mut (&mut file).take(size), &mut *out)?;
        io::copy(&mut io::repeat(0).take(size - sent), &mut *out).map(drop)
    }
}

/// Takes one job from the socket that systemd passes as standard input.
pub fn serve() -> Result<(), String> {
    let words = |e: io::Error| e.to_string();
    let socket = io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(|e| e.to_string())?;
    let (stream, _) = UnixListener::from(socket).accept().map_err(words)?;
    let folder = env::var_os("STATE_DIRECTORY").ok_or("start this with systemd")?;
    perform(stream, Path::new(&folder), &env::temp_dir()).map_err(words)
}

/// Does one job. `folder` is the projects folder, `spare` an empty place that goes away.
pub fn perform(stream: UnixStream, folder: &Path, spare: &Path) -> io::Result<()> {
    let out = Arc::new(Out(Mutex::new(stream.try_clone()?)));
    out.send(&Line::Hello)?;
    let mut from = BufReader::new(stream);
    let mut order = String::new();
    (&mut from).take(LONGEST_ORDER).read_line(&mut order)?;
    let end = match serde_json::from_str::<Order>(&order) {
        Ok(order) => run(&order, from, &out, folder, spare),
        Err(error) => Some(format!("The job could not be read: {error}")),
    };
    out.send(&Line::End(end))
}

fn start(order: &Order, folder: &Path, spare: &Path) -> io::Result<(Child, File, UnixStream)> {
    let results = spare.join("results");
    fs::create_dir_all(&results)?;
    let (request, job) = (spare.join("request.json"), spare.join("job.py"));
    fs::write(&request, serde_json::to_vec(&order.request)?)?;
    fs::write(&job, JOB)?;
    // Graphics drivers keep what they worked out here, which can take minutes the first time
    let home = folder.join(".home");
    let _ = fs::create_dir(&home);
    let (reports, theirs) = UnixStream::pair()?;
    let (log, writer) = io::pipe()?;
    let mut command = Command::new(&order.blender);
    // Scripts inside .blend files stay off, and the person's own Blender settings do not count
    command.args(["--background", "--factory-startup", "--disable-autoexec"]);
    command.args(&order.open);
    command.args(["--python-exit-code", "1", "--python"]);
    command.arg(&job).arg("--").arg(&request).arg(&results);
    command
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", &home)
        .env("TMPDIR", spare)
        .env("LANG", "C.UTF-8")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .current_dir(folder)
        .stdin(OwnedFd::from(theirs))
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .process_group(0);
    let child = command.spawn()?;
    Ok((child, File::from(OwnedFd::from(log)), reports))
}

fn run(
    order: &Order,
    mut from: BufReader<UnixStream>,
    out: &Arc<Out>,
    folder: &Path,
    spare: &Path,
) -> Option<String> {
    let (mut child, log, reports) = match start(order, folder, spare) {
        Ok(started) => started,
        Err(error) => {
            let name = order.blender.display();
            return Some(format!("{name} could not be started: {error}"));
        }
    };
    // Whoever sent the job closes the connection to cancel it
    let gone = Arc::new(AtomicBool::new(false));
    let tell = gone.clone();
    thread::spawn(move || {
        let _ = io::copy(&mut from, &mut io::sink());
        tell.store(true, Ordering::SeqCst);
    });
    let (finished, both) = mpsc::channel();
    for part in [true, false] {
        let (finished, out) = (finished.clone(), out.clone());
        let (log, reports) = (log.try_clone(), reports.try_clone());
        thread::spawn(move || {
            let _ = match part {
                true => log.and_then(|log| pass_log(log, &out)),
                false => reports.and_then(|reports| pass_reports(reports, &out)),
            };
            let _ = finished.send(());
        });
    }
    drop((log, reports));

    let end = watch(&mut child, order, &gone, out);
    let _ = killpg(Pid::from_raw(child.id() as i32), Signal::SIGKILL);
    if end.is_none() {
        let until = Instant::now() + LAST_WORDS;
        for _ in 0..2 {
            let _ = both.recv_timeout(until.saturating_duration_since(Instant::now()));
        }
        for name in RESULTS {
            let file = spare.join("results").join(name);
            if file.exists() && out.send_file(name, &file).is_err() {
                return Some("The result could not be passed on.".into());
            }
        }
    }
    end
}

/// Waits for Blender to end, or for a reason to end it.
fn watch(child: &mut Child, order: &Order, gone: &AtomicBool, out: &Out) -> Option<String> {
    let until = Instant::now() + Duration::from_secs(order.seconds);
    let (mut weighed, mut told) = (Instant::now(), Instant::now());
    loop {
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(status)) => return ended(status),
            Err(error) => return Some(error.to_string()),
        }
        if gone.load(Ordering::SeqCst) {
            return Some("Cancelled.".into());
        }
        if Instant::now() >= until {
            let minutes = order.seconds.div_ceil(60);
            return Some(format!("Stopped at the time limit of {minutes} min."));
        }
        if weighed.elapsed() >= WEIGH_EVERY {
            weighed = Instant::now();
            if memory_of(child.id()) > order.memory {
                let limit = order.memory as f64 / f64::from(1 << 30);
                return Some(format!(
                    "Stopped because it needed more than {limit:.0} GB of memory."
                ));
            }
        }
        if told.elapsed() >= ALIVE_EVERY {
            told = Instant::now();
            let _ = out.send(&Line::Alive);
        }
        thread::sleep(LOOK_EVERY);
    }
}

fn ended(status: ExitStatus) -> Option<String> {
    match (status.success(), status.signal()) {
        (true, _) => None,
        (_, Some(9)) => Some("Blender was ended, most likely because memory ran out.".into()),
        (_, Some(signal)) => Some(format!("Blender crashed (signal {signal}).")),
        _ => Some(format!(
            "Blender ended with code {}.",
            status.code().unwrap_or(-1)
        )),
    }
}

/// Memory in use by a program and what it started, in bytes.
fn memory_of(group: u32) -> u64 {
    let processes = fs::read_dir("/proc").into_iter().flatten().flatten();
    let pages: u64 = processes
        .filter_map(|p| fs::read_to_string(p.path().join("stat")).ok())
        .filter_map(|stat| pages_in(&stat, group))
        .sum();
    pages * 4096
}

/// The pages of a process from its line in /proc, if it belongs to the group.
fn pages_in(stat: &str, group: u32) -> Option<u64> {
    // The name can hold spaces and brackets, so what counts starts after the last one
    let fields: Vec<_> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    (fields.get(2)?.parse() == Ok(group)).then_some(())?;
    fields.get(21)?.parse().ok()
}

fn pass_log(log: File, out: &Out) -> io::Result<()> {
    let mut log = BufReader::new(log);
    let mut passed = 0;
    let mut line = Vec::new();
    loop {
        line.clear();
        let limit = LONGEST_LINE as u64;
        if (&mut log).take(limit).read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if passed > LONGEST_LOG {
            // What is not read would stop Blender in its tracks
            io::copy(&mut log, &mut io::sink())?;
            return Ok(());
        }
        passed += line.len();
        let text = String::from_utf8_lossy(&line);
        out.send(&Line::Log(text.trim_end().into()))?;
        if passed > LONGEST_LOG {
            out.send(&Line::Log("(the rest of the log is left out)".into()))?;
        }
    }
}

fn pass_reports(reports: UnixStream, out: &Out) -> io::Result<()> {
    let mut reports = BufReader::new(reports);
    let mut line = Vec::new();
    loop {
        line.clear();
        if (&mut reports)
            .take(LONGEST_REPORT)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return Ok(());
        }
        if let Ok(report) = serde_json::from_slice(&line) {
            out.send(&Line::Report(report))?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_memory_of_a_group_is_added_up() {
        let line = "42 (a (b) c) S 1 77 77 0 -1 0 0 0 0 0 1 2 0 0 20 0 1 0 100 9000 250 1 1";
        assert_eq!(pages_in(line, 77), Some(250));
        assert_eq!(pages_in(line, 7), None);
        assert_eq!(pages_in("42 (x", 77), None);
        let own = nix::unistd::getpgrp().as_raw() as u32;
        assert!(memory_of(own) > 1_000_000, "this test itself uses more");
        assert_eq!(memory_of(u32::MAX), 0);
    }

    #[test]
    fn how_it_ended_is_told_in_words() {
        let words = |raw: i32| ended(ExitStatus::from_raw(raw));
        assert_eq!(words(0), None);
        assert!(words(9).unwrap().contains("memory"));
        assert!(words(11).unwrap().contains("crashed (signal 11)"));
        assert!(words(3 << 8).unwrap().contains("code 3"));
    }

    #[test]
    fn lines_look_the_same_on_both_sides() {
        for (line, text) in [
            (Line::Hello, r#""hello""#),
            (Line::Log("a".into()), r#"{"log":"a"}"#),
            (Line::End(None), r#"{"end":null}"#),
            (
                Line::Report(json!({"report": "done"})),
                r#"{"report":{"report":"done"}}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&line).unwrap(), text);
            assert_eq!(serde_json::from_str::<Line>(text).unwrap(), line);
        }
    }
}
