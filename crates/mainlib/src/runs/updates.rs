//! Updates that wait: which packages, what they are and what changes, in the words of the
//! packages themselves. It only looks. Nothing here installs, and nothing fetches new lists of
//! packages: the server does that at its own times.
//!
//! To add a package manager, copy a file in `updates/`, implement `Manager`, and add it to `ALL`.

mod apt;
mod dnf;
mod pacman;
mod restart;

use std::{
    cmp::Ordering,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    command::{self, Output},
    defaults,
    sources::{Reading, Source},
};

/// One package that can be updated.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Package {
    pub name: String,
    /// What is installed now. Nothing for a package that comes along with the others.
    pub old: Option<String>,
    pub new: String,
    /// What it is, in one line, as the package says it.
    pub title: String,
    pub about: String,
    pub homepage: Option<String>,
    /// How much is downloaded, in bytes.
    pub size: Option<u64>,
    pub security: bool,
    /// Whether the server has to restart before the new version is used.
    pub restart: bool,
}

/// What a package manager answers.
#[derive(Debug, Default, PartialEq)]
pub struct Waiting {
    pub packages: Vec<Package>,
    /// How many it keeps back for now.
    pub held: u64,
}

pub trait Manager: Sync {
    fn name(&self) -> &'static str;
    /// What a person types to install everything.
    fn install(&self) -> &'static str;
    /// What a person types to fetch the newest lists.
    fn refresh(&self) -> &'static str;
    /// Whether it says which updates close a security hole.
    fn marks_security(&self) -> bool;
    /// Files and folders that change when a list is fetched. Below `/`.
    fn lists(&self) -> &'static [&'static str];
    /// The same for what is installed. The first one shows whether this server uses it.
    fn installed(&self) -> &'static [&'static str];
    fn waiting(&self) -> Result<Waiting, String>;
    /// What changes with a package, in the words of its makers. Nothing if they wrote nothing.
    fn notes(&self, name: &str, old: Option<&str>, new: &str) -> Result<Option<String>, String>;
}

const ALL: [&dyn Manager; 3] = [&apt::Apt, &dnf::Dnf, &pacman::Pacman];

/// What changes with `package`, which is one from the list of this source.
pub fn notes(manager: &str, package: &Value) -> Result<Option<String>, String> {
    let manager = ALL.iter().find(|one| one.name() == manager);
    let manager = manager.ok_or("this package manager is not known")?;
    let text = |name: &str| package[name].as_str();
    let (Some(name), Some(new)) = (text("name"), text("new")) else {
        return Err("the package has no name".into());
    };
    Ok(manager.notes(name, text("old"), new)?.and_then(tidy))
}

/// Notes of a length that can be shown, or nothing if they say nothing.
fn tidy(notes: String) -> Option<String> {
    let notes = cut(notes.trim(), defaults::MOST_NOTES);
    (!notes.is_empty()).then_some(notes)
}

/// Runs a program of the package manager.
fn ask(program: &str, args: &[&str], limit: Duration) -> Result<Output, String> {
    let mut command = command::command(program, args);
    // dnf keeps a copy of the lists for each user, and wants a place for it.
    command.env("HOME", defaults::UPDATES_FOLDER);
    let output = command::finish(program, command, limit, None)?;
    output.ok_or_else(|| format!("{program} is not on this server"))
}

/// Makes one line of each paragraph. Lines that are set in further stay on their own.
fn flow(lines: &[&str]) -> String {
    let mut text = String::new();
    let mut new_line = true;
    for line in lines {
        let bare = line.trim();
        if bare.is_empty() || bare == "." {
            if !text.is_empty() && !text.ends_with("\n\n") {
                text.push_str(if text.ends_with('\n') { "\n" } else { "\n\n" });
            }
            new_line = true;
            continue;
        }
        let own = line.starts_with("  ") || bare.starts_with(['*', '-', '•']);
        if !new_line {
            text.push(if own { '\n' } else { ' ' });
        }
        text.push_str(bare);
        new_line = false;
    }
    text.trim_end().to_string()
}

/// The beginning of a long text, up to the end of a word.
fn cut(text: &str, most: usize) -> String {
    let Some((end, _)) = text.char_indices().nth(most) else {
        return text.to_string();
    };
    let start = &text[..end];
    let end = start.rfind(char::is_whitespace).unwrap_or(end);
    format!("{} …", start[..end].trim_end())
}

fn some(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && text != "None" && text != "(none)").then(|| text.to_string())
}

/// Compares versions such as 6.8.0-9 and 6.8.0-10: numbers as numbers, the rest as text.
fn compare(a: &str, b: &str) -> Ordering {
    let parts = |text: &str| -> Vec<(u64, String)> {
        let mut parts = Vec::new();
        let mut rest = text;
        while !rest.is_empty() {
            let words = rest.find(|c: char| c.is_ascii_digit());
            let (word, tail) = rest.split_at(words.unwrap_or(rest.len()));
            let digits = tail.find(|c: char| !c.is_ascii_digit());
            let (number, tail) = tail.split_at(digits.unwrap_or(tail.len()));
            parts.push((number.parse().unwrap_or(0), word.to_string()));
            rest = tail;
        }
        parts
    };
    let (a, b) = (parts(a), parts(b));
    let pairs = a.iter().zip(&b);
    let first = pairs.map(|(a, b)| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    first
        .into_iter()
        .find(|order| order.is_ne())
        .unwrap_or(a.len().cmp(&b.len()))
}

fn changed(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

pub struct Updates {
    root: PathBuf,
    managers: &'static [&'static dyn Manager],
    /// The answer, what it was made from, and when.
    last: Option<(Value, Vec<Option<SystemTime>>, Instant)>,
}

impl Updates {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.into(),
            managers: &ALL,
            last: None,
        }
    }

    /// When each of the files was changed, which is cheap to look at.
    fn times(&self, paths: &[&str]) -> Vec<Option<SystemTime>> {
        let mut times = Vec::new();
        for path in paths {
            let path = self.root.join(path);
            times.push(changed(&path));
            // dnf has a folder for each place that packages come from.
            let mut inside: Vec<_> = fs::read_dir(&path)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .map(|entry| entry.path())
                .collect();
            inside.sort();
            times.extend(inside.iter().map(|path| changed(path)));
        }
        times
    }
}

impl Source for Updates {
    fn name(&self) -> &'static str {
        "updates"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &[]
    }

    fn every(&self) -> Duration {
        defaults::UPDATES_EVERY
    }

    /// Old lists are still good while it asks again.
    fn patience(&self) -> Duration {
        3 * defaults::UPDATES_TIME
    }

    fn hurry(&mut self) {
        self.last = None;
    }

    fn read(&mut self) -> Result<Reading, String> {
        let used = |one: &&&dyn Manager| self.root.join(one.installed()[0]).exists();
        let Some(manager) = self.managers.iter().find(used) else {
            return Ok(Reading::Absent);
        };
        let lists = self.times(manager.lists());
        let fetched = lists.iter().flatten().max().copied();
        let mut times = lists;
        times.extend(self.times(manager.installed()));
        let known = self.last.take().filter(|(_, before, at)| {
            *before == times && at.elapsed() < defaults::UPDATES_ASKED_EVERY
        });
        let (mut details, at) = match known {
            Some((details, _, at)) => (details, at),
            None => {
                let mut waiting = manager.waiting()?;
                for package in &mut waiting.packages {
                    package.about = cut(&package.about, defaults::MOST_ABOUT);
                    package.restart = restart::needs(&package.name);
                    // Whoever made the package wrote this, and the page makes a link of it.
                    package.homepage = package.homepage.take().filter(|page| is_web(page));
                }
                let packages = &mut waiting.packages;
                packages.sort_by(|a, b| {
                    let order = b.security.cmp(&a.security);
                    order.then_with(|| a.name.cmp(&b.name))
                });
                let details = json!({
                    "manager": manager.name(),
                    "install": manager.install(),
                    "refresh": manager.refresh(),
                    "marks_security": manager.marks_security(),
                    "packages": waiting.packages,
                    "held": waiting.held,
                });
                (details, Instant::now())
            }
        };
        let fetched = fetched.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
        details["fetched"] = json!(fetched.map(|time| time.as_millis() as u64));
        details["restart"] = json!(restart::pending(&self.root));
        self.last = Some((details.clone(), times, at));
        Ok(Reading::Ready {
            values: Vec::new(),
            details,
        })
    }
}

fn is_web(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("http://")
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

    use super::*;
    use crate::testing::temp_dir;

    struct Made(AtomicU64);

    impl Manager for Made {
        fn name(&self) -> &'static str {
            "made"
        }
        fn install(&self) -> &'static str {
            "install"
        }
        fn refresh(&self) -> &'static str {
            "refresh"
        }
        fn marks_security(&self) -> bool {
            true
        }
        fn lists(&self) -> &'static [&'static str] {
            &["lists"]
        }
        fn installed(&self) -> &'static [&'static str] {
            &["installed"]
        }
        fn waiting(&self) -> Result<Waiting, String> {
            if self.0.fetch_add(1, SeqCst) == 3 {
                return Err("the list is broken".into());
            }
            let package = |name: &str, security| Package {
                name: name.into(),
                new: "2".into(),
                about: "word ".repeat(1000),
                security,
                homepage: Some(match name {
                    "nano" => "https://nano.example".into(),
                    "zlib" => "http://zlib.example".into(),
                    _ => "javascript:alert(1)".into(),
                }),
                ..Package::default()
            };
            Ok(Waiting {
                packages: vec![
                    package("zlib", false),
                    package("libc6", false),
                    package("nano", true),
                ],
                held: 1,
            })
        }
        fn notes(&self, _: &str, _: Option<&str>, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
    }

    #[test]
    fn asks_again_only_when_something_changed() {
        static MADE: Made = Made(AtomicU64::new(0));
        static USED: [&dyn Manager; 1] = [&MADE];
        let asked = || MADE.0.load(SeqCst);
        let root = temp_dir();
        let mut updates = Updates::new(&root);
        updates.managers = &USED;
        assert_eq!(updates.read(), Ok(Reading::Absent));
        // One look can take several answers of the package manager.
        assert!(updates.patience() > 2 * defaults::UPDATES_TIME);
        fs::write(root.join("installed"), "").unwrap();
        fs::create_dir_all(root.join("lists/one")).unwrap();
        let read = |updates: &mut Updates| match updates.read() {
            Ok(Reading::Ready { details, .. }) => details,
            other => panic!("{other:?}"),
        };
        let details = read(&mut updates);
        let names: Vec<_> = details["packages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| (one["name"].as_str().unwrap(), one["restart"] == true))
            .collect();
        // Security comes first.
        assert_eq!(names, [("nano", false), ("libc6", true), ("zlib", false)]);
        let pages = [0, 1, 2].map(|i| details["packages"][i]["homepage"].as_str());
        let good = (Some("https://nano.example"), Some("http://zlib.example"));
        assert_eq!(pages, [good.0, None, good.1]);
        let about = details["packages"][0]["about"].as_str().unwrap();
        assert!(about.ends_with("word …") && about.len() < 700);
        assert_eq!(
            (&details["held"], &details["manager"]),
            (&json!(1), &json!("made"))
        );
        assert!(details["fetched"].as_u64().unwrap() > 1_700_000_000_000);
        assert_eq!(details["restart"]["needed"], false);

        assert_eq!((read(&mut updates), asked()), (details, 1));
        // The note about a restart does not wait for the package manager.
        fs::create_dir_all(root.join("run")).unwrap();
        fs::write(root.join("run/reboot-required"), "").unwrap();
        assert_eq!(read(&mut updates)["restart"]["needed"], true);
        assert_eq!(asked(), 1);
        fs::write(root.join("lists/one/new"), "").unwrap();
        let later = SystemTime::now() + Duration::from_secs(5);
        let folder = fs::File::open(root.join("lists/one")).unwrap();
        folder.set_modified(later).unwrap();
        read(&mut updates);
        assert_eq!(asked(), 2);
        updates.hurry();
        read(&mut updates);
        assert_eq!(asked(), 3);
        // After a failure it asks again.
        updates.hurry();
        assert_eq!(updates.read(), Err("the list is broken".into()));
        read(&mut updates);
        assert_eq!(asked(), 5);
    }

    #[test]
    fn a_server_is_known_by_its_files_and_gets_its_own_commands() {
        let known = |file: &str| {
            let found = ALL.iter().find(|one| one.installed()[0] == file).unwrap();
            let marks = found.marks_security();
            (found.name(), found.install(), found.refresh(), marks)
        };
        let apt = ("apt", "sudo apt upgrade", "sudo apt update", true);
        assert_eq!(known("var/lib/dpkg/status"), apt);
        let dnf = ("dnf", "sudo dnf upgrade", "sudo dnf makecache", true);
        assert_eq!(known("usr/bin/dnf"), dnf);
        let both = "sudo pacman -Syu";
        assert_eq!(known("var/lib/pacman/local"), ("pacman", both, both, false));
        // Where each keeps the lists it fetched
        let lists = ALL.map(|one| one.lists()[0]);
        let good = [
            "var/lib/apt/lists",
            "var/cache/libdnf5",
            "var/lib/pacman/sync",
        ];
        assert_eq!(lists, good);
    }

    #[test]
    fn empty_notes_are_no_notes() {
        assert_eq!(tidy(" \n".into()), None);
        assert_eq!(tidy("\nFixes a crash.\n".into()).unwrap(), "Fixes a crash.");
        assert!(tidy("word ".repeat(9_000)).unwrap().len() < 7_000);
    }

    #[test]
    fn versions_are_compared_by_their_numbers() {
        for (a, b, order) in [
            ("6.8.0-9", "6.8.0-10", Ordering::Less),
            ("7.0", "6.9", Ordering::Greater),
            ("6.8", "6.8.1", Ordering::Less),
            ("6.8.1-arch2-1", "6.8.1-arch1-1", Ordering::Greater),
            ("6.8", "6.8", Ordering::Equal),
        ] {
            assert_eq!(compare(a, b), order, "{a} {b}");
        }
    }

    #[test]
    fn long_texts_end_with_a_whole_word() {
        assert_eq!(cut("one two three", 9), "one two …");
        assert_eq!(cut("one two", 9), "one two");
        assert_eq!(cut("äöü äöü", 5), "äöü …");
        assert_eq!(
            flow(&["", "a", " b", "- c", "  d", ".", "", "e"]),
            "a b\n- c\nd\n\ne"
        );
    }

    #[test]
    fn notes_need_a_known_manager_and_a_package() {
        assert!(notes("other", &json!({ "name": "a", "new": "1" })).is_err());
        assert!(notes("pacman", &json!({ "new": "1" })).is_err());
        assert_eq!(
            notes("pacman", &json!({ "name": "a", "new": "1" })),
            Ok(None)
        );
    }
}
