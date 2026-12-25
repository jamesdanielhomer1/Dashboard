//! What runs on this server, process by process, as `/proc` tells everyone.

use std::{
    collections::HashMap,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use nix::unistd::{SysconfVar, Uid, User, sysconf};
use serde::Serialize;
use serde_json::json;

use crate::{
    defaults,
    sources::{Reading, Source},
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Process {
    /// The command and the number, `ffmpeg:4821`, so that a number that was given to another
    /// process in the meantime is not taken for this one.
    pub name: String,
    pub pid: u32,
    pub command: String,
    pub user: String,
    pub uid: u32,
    /// Share of the whole processor since the last look, in percent.
    pub cpu: Option<f64>,
    pub memory: u64,
    /// When it started, in ticks since the server did. A number is given out again, and this
    /// says whether it still means the same process.
    #[serde(serialize_with = "as_text")]
    pub started: u64,
}

/// The page cannot hold a number this large.
fn as_text<S: serde::Serializer>(number: &u64, to: S) -> Result<S::Ok, S::Error> {
    to.collect_str(number)
}

/// The parts of `/proc/PID/stat` that count here.
#[derive(Debug, PartialEq)]
pub struct Stat {
    comm: String,
    state: char,
    parent: u32,
    /// Ticks of work so far.
    work: u64,
    pub started: u64,
    pages: u64,
}

impl Stat {
    /// It ended, and only waits for the one that started it to notice.
    pub fn is_over(&self) -> bool {
        matches!(self.state, 'Z' | 'X')
    }
}

pub fn stat(folder: &Path) -> Option<Stat> {
    parse(&String::from_utf8_lossy(
        &fs::read(folder.join("stat")).ok()?,
    ))
}

/// `12 (a name) S 1 …`. The name may hold spaces and brackets itself.
fn parse(text: &str) -> Option<Stat> {
    let (_, rest) = text.split_once('(')?;
    let (comm, rest) = rest.rsplit_once(')')?;
    let words: Vec<_> = rest.split_whitespace().collect();
    let number = |i: usize| words.get(i)?.parse::<u64>().ok();
    Some(Stat {
        comm: comm.into(),
        state: words.first()?.chars().next()?,
        parent: number(1)? as u32,
        work: number(11)? + number(12)?,
        started: number(19)?,
        pages: number(21)?,
    })
}

/// Programs that only run another one, which says more.
const RUNNERS: [&str; 9] = [
    "python", "node", "java", "ruby", "perl", "php", "bash", "sh", "mono",
];

/// The command in few words: `python3 backup.py`. Never the other words it was started with,
/// because they can hold a password. `line` has a zero after each word.
fn command(comm: &str, line: &str) -> String {
    let base = |path: &str| path.rsplit('/').next().unwrap_or_default().to_string();
    let mut words = line.split('\0').filter(|word| !word.is_empty());
    let first = words.next().map(base).unwrap_or_default();
    // Linux cuts the name after 15 letters.
    let name = if comm.len() >= 15 && first.starts_with(comm) {
        first.clone()
    } else {
        comm.to_string()
    };
    let bare = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let runs = RUNNERS.contains(&bare);
    // A word alone could be anything. A file is what it runs.
    let file = words.next().filter(|word| {
        runs && !word.starts_with('-') && (word.contains('/') || word.contains('.'))
    });
    let words = match file.map(base) {
        Some(file) if !file.is_empty() => format!("{name} {file}"),
        _ => name,
    };
    let clean = words.chars().filter(|c| !c.is_control());
    clean.take(defaults::LONGEST_COMMAND).collect()
}

/// The work of each process, by its number and start.
type Used = HashMap<(u32, u64), u64>;

pub struct Processes {
    root: PathBuf,
    /// At the last look.
    last: Option<(Instant, Used)>,
    users: HashMap<u32, String>,
    /// Ticks in a second, for all processors together.
    ticks: f64,
    page: u64,
}

impl Processes {
    pub fn new(root: &Path) -> Self {
        let ask = |what, usual| sysconf(what).ok().flatten().unwrap_or(usual);
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            root: root.join("proc"),
            last: None,
            users: HashMap::new(),
            ticks: ask(SysconfVar::CLK_TCK, 100) as f64 * cores as f64,
            page: ask(SysconfVar::PAGE_SIZE, 4096) as u64,
        }
    }

    fn user(&mut self, uid: u32) -> String {
        let look = || {
            let found = User::from_uid(Uid::from_raw(uid)).ok().flatten();
            found.map_or(uid.to_string(), |user| user.name)
        };
        self.users.entry(uid).or_insert_with(look).clone()
    }

    fn look(&mut self, now: Instant) -> Vec<Process> {
        let entries = fs::read_dir(&self.root).into_iter().flatten().flatten();
        let pids = entries.filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok());
        let mut found = Vec::new();
        let mut work = HashMap::new();
        for pid in pids {
            let folder = self.root.join(pid.to_string());
            // It may end while it is looked at.
            let (Some(stat), Ok(about)) = (stat(&folder), fs::metadata(&folder)) else {
                continue;
            };
            // Parts of Linux itself, and what only waits to be forgotten.
            if pid == 2 || stat.parent == 2 || stat.is_over() {
                continue;
            }
            let key = (pid, stat.started);
            work.insert(key, stat.work);
            let cpu = self.last.as_ref().and_then(|(then, last)| {
                let seconds = now.duration_since(*then).as_secs_f64();
                let done = stat.work.saturating_sub(*last.get(&key)?);
                let share = done as f64 / self.ticks / seconds * 100.0;
                (seconds > 0.0).then_some((share.min(100.0) * 10.0).round() / 10.0)
            });
            let line = fs::read(folder.join("cmdline")).unwrap_or_default();
            let command = command(&stat.comm, &String::from_utf8_lossy(&line));
            found.push(Process {
                name: format!("{command}:{pid}"),
                pid,
                command,
                user: self.user(about.uid()),
                uid: about.uid(),
                cpu,
                memory: stat.pages * self.page,
                started: stat.started,
            });
        }
        self.last = Some((now, work));
        // A name can be given to another user, which is rare enough.
        if self.users.len() > 1000 {
            self.users.clear();
        }
        // Those that count most, if there are very many.
        found.sort_by(|a, b| {
            let share = |p: &Process| p.cpu.unwrap_or(0.0);
            (share(b).total_cmp(&share(a))).then(b.memory.cmp(&a.memory))
        });
        found.truncate(defaults::MOST_PROCESSES);
        found
    }
}

impl Source for Processes {
    fn name(&self) -> &'static str {
        "processes"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &[]
    }

    fn every(&self) -> Duration {
        defaults::PROCESSES_EVERY
    }

    fn read(&mut self) -> Result<Reading, String> {
        let list = self.look(Instant::now());
        if !self.root.join("1/stat").exists() {
            return Err("this server does not let the dashboard see what others run".into());
        }
        Ok(Reading::Ready {
            values: Vec::new(),
            details: json!(list),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    fn put(root: &Path, pid: u32, parent: u32, [comm, line]: [&str; 2], [work, pages]: [u64; 2]) {
        let folder = root.join(format!("proc/{pid}"));
        fs::create_dir_all(&folder).unwrap();
        let zeros = "0 ".repeat(9);
        let state = if comm == "gone" { "Z" } else { "S" };
        let text = format!(
            "{pid} ({comm}) {state} {parent} {zeros}{work} 1 0 0 20 0 1 0 77 900 {pages} 1\n"
        );
        fs::write(folder.join("stat"), text).unwrap();
        fs::write(folder.join("cmdline"), line).unwrap();
    }

    #[test]
    fn work_is_counted_between_two_looks() {
        let root = temp_dir();
        put(&root, 1, 0, ["systemd", "/sbin/init"], [10, 3]);
        put(&root, 2, 0, ["kthreadd", ""], [0, 0]);
        put(&root, 9, 2, ["kworker/0:1", ""], [0, 0]);
        put(&root, 30, 1, ["gone", ""], [0, 0]);
        put(&root, 40, 1, ["we (b) x", "web"], [100, 5]);
        fs::create_dir_all(root.join("proc/50")).unwrap();
        fs::create_dir_all(root.join("proc/sys")).unwrap();
        let mut source = Processes::new(&root);
        source.ticks = 200.0;
        source.page = 1000;
        let start = Instant::now();
        let first = source.look(start);
        let short: Vec<_> = first.iter().map(|p| (&*p.name, p.cpu, p.memory)).collect();
        assert_eq!(
            short,
            [("we (b) x:40", None, 5000), ("systemd:1", None, 3000)]
        );
        assert_eq!((first[0].pid, first[0].started), (40, 77));
        put(&root, 1, 0, ["systemd", "/sbin/init"], [110, 3]);
        put(&root, 60, 1, ["new", ""], [500, 9]);
        let second = source.look(start + Duration::from_secs(2));
        let short: Vec<_> = second.iter().map(|p| (&*p.command, p.cpu)).collect();
        let expected = [
            ("systemd", Some(25.0)),
            ("new", None),
            ("we (b) x", Some(0.0)),
        ];
        assert_eq!(short, expected);
        assert!(!second[0].user.is_empty());
        assert_eq!(json!(second[0])["started"], "77");
    }

    #[test]
    fn hidden_processes_are_said_and_not_shown_as_none() {
        let root = temp_dir();
        put(&root, 40, 1, ["web", "web"], [100, 5]);
        let mut source = Processes::new(&root);
        assert!(source.read().unwrap_err().contains("see what others run"));
        put(&root, 1, 0, ["systemd", ""], [10, 3]);
        assert!(matches!(source.read(), Ok(Reading::Ready { .. })));
        assert_eq!(source.every(), defaults::PROCESSES_EVERY);
    }

    #[test]
    fn a_command_is_short_and_keeps_secrets() {
        for (comm, line, expected) in [
            ("nginx", "nginx: worker process", "nginx"),
            (
                "python3",
                "/usr/bin/python3\0/opt/autoclip/main.py\0--key=x",
                "python3 main.py",
            ),
            ("python3.12", "python3.12\0-m\0secret", "python3.12"),
            ("bash", "bash\0secret", "bash"),
            ("mysql", "mysql\0/etc/x\0-psecret", "mysql"),
            (
                "qbittorrent-nox",
                "/usr/bin/qbittorrent-nox-long\0",
                "qbittorrent-nox-long",
            ),
            ("node", "node\0/", "node"),
            ("a\nb", "", "ab"),
        ] {
            assert_eq!(command(comm, line), expected);
        }
        assert_eq!(parse("12 broken"), None);
        assert_eq!(parse("12 (a) S 1 2"), None);
    }
}
