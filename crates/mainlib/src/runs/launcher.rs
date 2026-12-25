//! "Your services": the ones listed in `services.yaml`, and containers that have a web page.
//! Says whether each one runs and whether its page answers.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs, io,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    Seen,
    probe::{Page, probe},
};
use crate::{
    config, defaults, now,
    sources::{Reading, Source},
};

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    #[serde(default)]
    services: Vec<Entry>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    name: String,
    #[serde(default)]
    about: Option<String>,
    /// One or two letters for the square in front of the name.
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    container: Option<String>,
    #[serde(default)]
    service: Option<String>,
    /// A virtual machine. A port alone then means one of the machine.
    #[serde(default)]
    vm: Option<String>,
    #[serde(default)]
    web: Option<Web>,
    /// Leaves a container out that would be found by itself.
    #[serde(default)]
    hidden: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
enum Web {
    Port(u16),
    Address(String),
}

/// Where a page is. Without a host it is this server, by whatever name the person uses.
#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize)]
pub struct Address {
    pub host: Option<String>,
    pub port: u16,
    pub path: String,
    pub secure: Option<bool>,
}

impl Address {
    /// Reads `8096`, `8096/web` and `https://photos.example.com/albums`.
    fn parse(text: &str) -> Option<Self> {
        let (secure, rest) = match text.split_once("://") {
            Some(("http", rest)) => (Some(false), rest),
            Some(("https", rest)) => (Some(true), rest),
            Some(_) => return None,
            None => (None, text.trim_start_matches(':')),
        };
        let (place, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let path = if path.is_empty() { "/" } else { path };
        // It goes into a request, so nothing may end the line.
        if text
            .chars()
            .any(|c| c.is_control() || c == ' ' || !c.is_ascii())
            || text.len() > 500
        {
            return None;
        }
        let (host, port) = match secure {
            None => (None, place.parse().ok()?),
            Some(secure) => {
                let usual = if secure { 443 } else { 80 };
                let (host, port) = match place.rsplit_once(':') {
                    Some((host, port)) if !port.ends_with(']') => (host, port.parse().ok()?),
                    _ => (place, usual),
                };
                let good = |c: char| c.is_ascii_alphanumeric() || "-._:[]".contains(c);
                if host.is_empty() || !host.chars().all(good) {
                    return None;
                }
                (Some(host.to_string()), port)
            }
        };
        (port > 0).then(|| Self {
            host,
            port,
            path: path.into(),
            secure,
        })
    }
}

impl Web {
    fn address(&self) -> Option<Address> {
        match self {
            Self::Port(port) => Address::parse(&port.to_string()),
            Self::Address(text) => Address::parse(text),
        }
    }
}

pub(crate) fn parse(text: &str) -> Result<Vec<Entry>, String> {
    if text
        .lines()
        .all(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
    {
        return Ok(Vec::new());
    }
    let file: File = config::from_yaml(text)?;
    if file.version != 1 {
        return Err(format!("version: {} is not known; use 1", file.version));
    }
    let mut names = HashSet::new();
    for entry in &file.services {
        let name = &entry.name;
        if name.trim().is_empty() || name.chars().count() > 60 {
            return Err("name: use 1 to 60 letters".into());
        }
        if !names.insert(name) {
            return Err(format!("{name}: there are two with this name"));
        }
        let runs_in = [&entry.container, &entry.service, &entry.vm];
        let runs_in = runs_in.iter().filter(|one| one.is_some()).count();
        if runs_in > 1 {
            return Err(format!("{name}: give container, service or vm, not both"));
        }
        if runs_in == 0 && entry.web.is_none() {
            return Err(format!(
                "{name}: say which container, service, vm or web address it is"
            ));
        }
        if entry
            .web
            .as_ref()
            .is_some_and(|web| web.address().is_none())
        {
            return Err(format!(
                "{name}: web must be a port such as 8096, or an address such as https://example.com"
            ));
        }
    }
    Ok(file.services)
}

/// What is known about one address.
struct Asked {
    at: Instant,
    /// Start of the container or service it belongs to. After a restart everything is new.
    since: Option<u64>,
    result: Result<Page, String>,
    /// When it last changed between answering and not.
    changed: u64,
    /// Whether it ever answered. Then it is a page, even if it now says something odd.
    answered: bool,
    /// Whether someone wrote this address down as a page.
    given: bool,
}

impl Asked {
    fn is_no_page(&self) -> bool {
        // Some programs only listen, and never say a word.
        let silent = |error: &String| error == NO_PAGE || error == TOO_LONG;
        !self.given && !self.answered && self.result.as_ref().is_err_and(silent)
    }

    /// Time until it is asked again.
    fn wait(&self) -> Duration {
        let young = self.since.is_none_or(|at| now() < at + 120_000);
        match &self.result {
            Ok(_) => defaults::PAGES_EVERY,
            // A database, for example, writes each question into its log. But something that
            // just started may only not be ready.
            Err(_) if self.is_no_page() && !young => defaults::NO_PAGES_EVERY,
            Err(_) => defaults::PAGES_EVERY / 3,
        }
    }
}

const NO_PAGE: &str = "it does not speak HTTP";
const TOO_LONG: &str = "it takes too long";

/// One service, before its pages are looked at.
#[derive(Default)]
struct Item {
    name: String,
    about: Option<String>,
    icon: Option<String>,
    /// `container`, `service` or `vm` and its name, which is how logs and details find it.
    kind: Option<&'static str>,
    of: Option<String>,
    state: String,
    why: Option<String>,
    since: Option<u64>,
    /// Pages someone wrote down.
    given: Option<Address>,
    /// Ports that may have a page.
    ports: Vec<(Address, bool)>,
}

pub struct Launcher {
    file: PathBuf,
    stamp: Option<(SystemTime, u64)>,
    entries: Vec<Entry>,
    problem: Option<String>,
    seen: Arc<Seen>,
    asked: HashMap<Key, Asked>,
    /// Pages that were asked and did not answer yet.
    waiting: HashSet<Key>,
    /// How long the last answers of each page took, in milliseconds.
    recent: HashMap<Key, VecDeque<u64>>,
    answers: (mpsc::Sender<Answer>, mpsc::Receiver<Answer>),
}

/// The name of an item and one of its addresses.
type Key = (String, Address);

/// What came back from a page, and since when the thing behind it was running.
type Answer = (Key, Option<u64>, Result<Page, String>);

impl Launcher {
    pub fn new(file: &Path, seen: Arc<Seen>) -> Self {
        Self {
            file: file.to_path_buf(),
            stamp: None,
            entries: Vec::new(),
            problem: None,
            seen,
            asked: HashMap::new(),
            waiting: HashSet::new(),
            recent: HashMap::new(),
            answers: mpsc::channel(),
        }
    }

    /// Reads the file if it changed. With a mistake in it, the last good list stays.
    fn refresh(&mut self) {
        let meta = fs::metadata(&self.file).ok();
        let stamp = meta.and_then(|meta| Some((meta.modified().ok()?, meta.len())));
        if stamp == self.stamp && stamp.is_some() {
            return;
        }
        let text = match fs::read_to_string(&self.file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            other => other.map_err(|error| error.to_string()),
        };
        // A file that could not be read is tried again, because new rights do not change its date.
        self.stamp = stamp.filter(|_| text.is_ok());
        match text.and_then(|text| parse(&text)) {
            Ok(entries) => {
                self.entries = entries;
                self.problem = None;
            }
            Err(problem) => self.problem = Some(problem),
        }
    }

    fn items(&self) -> Vec<Item> {
        let containers = self.seen.containers.lock().unwrap().clone();
        let services = self.seen.services.lock().unwrap().clone();
        let containers = containers.as_ref().and_then(Value::as_array);
        let vms = self.seen.vms.lock().unwrap().clone();
        let trouble = self.seen.trouble.lock().unwrap().clone();
        let find = |name: &str| containers?.iter().find(|one| one["name"] == name);
        let mut items = Vec::new();
        for entry in self.entries.iter().filter(|entry| !entry.hidden) {
            let mut item = Item::default();
            let mut machine = None;
            if let Some(name) = &entry.container {
                item = find(name).map(from_container).unwrap_or(Item {
                    state: "missing".into(),
                    why: Some(format!("there is no container called {name}")),
                    ..Item::default()
                });
                (item.kind, item.of) = (Some("container"), Some(name.clone()));
            } else if let Some(name) = &entry.service {
                let name = name.trim_end_matches(".service");
                let known = services.is_some();
                let found = services.iter().flatten().find(|s| s.name == name);
                (item.state, item.why, item.since) = match found {
                    Some(s) => (s.state.into(), s.why.clone(), s.since),
                    // The first look at the services is on its way.
                    None if !known => (String::new(), None, None),
                    None => {
                        let why = format!("there is no service called {name}");
                        ("missing".into(), Some(why), None)
                    }
                };
                item.about = found
                    .map(|s| s.about.clone())
                    .filter(|about| !about.is_empty());
                (item.kind, item.of) = (Some("service"), Some(name.into()));
            } else if let Some(name) = &entry.vm {
                let list = vms.as_ref().and_then(Value::as_array);
                let found = list.and_then(|list| list.iter().find(|one| one["name"] == **name));
                item = match found {
                    Some(one) => from_vm(one),
                    None if vms.is_none() => Item::default(),
                    None => Item {
                        state: "missing".into(),
                        why: Some(format!("there is no virtual machine called {name}")),
                        ..Item::default()
                    },
                };
                (item.kind, item.of) = (Some("vm"), Some(name.clone()));
                machine = found.and_then(|one| one["address"].as_str()).map(as_host);
            }
            item.name = entry.name.clone();
            item.about = entry.about.clone().or(item.about);
            item.icon = entry.icon.clone();
            item.given = entry.web.as_ref().and_then(Web::address).or(item.given);
            // A port alone is one of the machine. Without its address nobody can open that.
            if entry.vm.is_some() && item.given.as_ref().is_some_and(|web| web.host.is_none()) {
                item.given = item.given.filter(|_| machine.is_some());
                item.given
                    .iter_mut()
                    .for_each(|web| web.host = machine.clone());
            }
            items.push(item);
        }
        let listed: Vec<_> = self
            .entries
            .iter()
            .filter_map(|e| e.container.as_deref())
            .collect();
        for one in containers.into_iter().flatten() {
            let item = from_container(one);
            if !listed.contains(&&*item.name) && (item.given.is_some() || !item.ports.is_empty()) {
                items.push(item);
            }
        }
        // The list is an old one then, so nobody knows how they are.
        let vms_trouble = self.seen.vms_trouble.lock().unwrap().clone();
        for (kind, trouble) in [("container", trouble), ("vm", vms_trouble)] {
            let Some(trouble) = trouble else { continue };
            for item in items.iter_mut().filter(|i| i.kind == Some(kind)) {
                (item.state, item.why, item.since) =
                    ("unknown".into(), Some(trouble.clone()), None);
            }
        }
        items
    }

    /// Asks the pages that are due, and takes the answers that came.
    fn ask(&mut self, items: &[Item]) {
        let mut wanted = Vec::new();
        for item in items {
            // What stopped cannot answer. Its state says enough.
            if !matches!(
                item.state.as_str(),
                "" | "running" | "starting" | "unhealthy" | "finished" | "unknown"
            ) {
                continue;
            }
            let ports = item.ports.iter().map(|(address, _)| address);
            let all = item
                .given
                .iter()
                .chain(ports.filter(|_| item.given.is_none()));
            for address in all {
                let key = (item.name.clone(), address.clone());
                let due = self.asked.get(&key).is_none_or(|asked| {
                    asked.since != item.since || asked.at.elapsed() > asked.wait()
                });
                let room = wanted.len() + self.waiting.len() < defaults::PAGES_AT_ONCE;
                if due && room && !self.waiting.contains(&key) {
                    wanted.push((key, item.since));
                }
            }
        }
        let first = wanted.iter().any(|(key, _)| !self.asked.contains_key(key));
        for (key, since) in wanted {
            let known = self.asked.get(&key).and_then(|a| a.result.as_ref().ok());
            let secure = key.1.secure.or(known.map(|page| page.secure));
            let send = self.answers.0.clone();
            self.waiting.insert(key.clone());
            // A name that cannot be found or a page that hangs only holds up itself.
            thread::spawn(move || {
                let look = AssertUnwindSafe(|| look(&key.1, secure));
                let crashed = Err("asking for its page crashed".into());
                let result = catch_unwind(look).unwrap_or(crashed);
                let _ = send.send((key, since, result));
            });
        }
        // Most pages answer at once, so new ones mostly show with their state from the start.
        let until = Instant::now() + defaults::PAGE_PATIENCE;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let patience = if first && !self.waiting.is_empty() {
                left
            } else {
                Duration::ZERO
            };
            let Ok((key, since, result)) = self.answers.1.recv_timeout(patience) else {
                break;
            };
            self.waiting.remove(&key);
            if let Ok(page) = &result {
                let recent = self.recent.entry(key.clone()).or_default();
                recent.push_back(page.time.as_millis() as u64);
                if recent.len() > defaults::PAGE_TIMES {
                    recent.pop_front();
                }
            }
            let old = self.asked.get(&key);
            let same = old.filter(|old| old.result.is_ok() == result.is_ok());
            let changed = same.map_or_else(now, |old| old.changed);
            let asked = Asked {
                at: Instant::now(),
                since,
                answered: result.is_ok() || old.is_some_and(|old| old.answered),
                given: items
                    .iter()
                    .any(|item| item.name == key.0 && item.given.as_ref() == Some(&key.1)),
                result,
                changed,
            };
            self.asked.insert(key, asked);
        }
        let used: HashSet<_> = items.iter().map(|item| &item.name).collect();
        self.asked.retain(|(name, _), _| used.contains(name));
        self.recent.retain(|(name, _), _| used.contains(name));
    }

    /// The item as the page gets it, or nothing if it turned out to have no page.
    fn finish(&self, item: Item) -> Option<Value> {
        let asked = |address: &Address| self.asked.get(&(item.name.clone(), address.clone()));
        let stopped = matches!(
            item.state.as_str(),
            "stopped" | "failed" | "missing" | "paused" | "restarting"
        );
        let mut places: Vec<(&Address, bool)> = item.given.iter().map(|a| (a, false)).collect();
        if item.given.is_none() {
            let page = |address: &Address| match asked(address).map(|asked| &asked.result) {
                Some(Ok(page)) => page.for_people || page.status >= 500,
                // While it is stopped nobody can tell.
                None => stopped,
                Some(Err(_)) => !asked(address).unwrap().is_no_page(),
            };
            places.extend(
                item.ports
                    .iter()
                    .filter(|(a, _)| page(a))
                    .map(|(a, local)| (a, *local)),
            );
        }
        if places.is_empty() && item.kind == Some("container") && !self.is_listed(&item.name) {
            return None;
        }
        let (mut state, mut why, mut since) = (item.state.clone(), item.why.clone(), item.since);
        let pages: Vec<Value> = places
            .iter()
            .map(|(address, local)| {
                let result = asked(address).filter(|_| !stopped);
                let page = result.and_then(|asked| asked.result.as_ref().ok());
                json!({
                    "host": address.host,
                    "port": address.port,
                    "path": address.path,
                    "secure": address.secure.or(page.map(|p| p.secure)).unwrap_or(false),
                    // Only programs on the server itself can reach it.
                    "local": local,
                    "ms": page.map(|page| page.time.as_millis() as u64),
                    "recent": self.recent.get(&(item.name.clone(), (*address).clone())),
                    "status": page.map(|page| page.status),
                })
            })
            .collect();
        if !stopped && let Some(first) = places.first().and_then(|(address, _)| asked(address)) {
            let trouble = match &first.result {
                Ok(page) if page.status >= 500 => {
                    Some(format!("its page answers with error {}", page.status))
                }
                Ok(_) => None,
                Err(error) => Some(format!("its page does not answer: {error}")),
            };
            if item.kind.is_none() {
                state = if trouble.is_some() {
                    "failed"
                } else {
                    "running"
                }
                .into();
                since = Some(first.changed);
            } else if trouble.is_some() && state == "running" {
                state = "unhealthy".into();
            }
            why = why.or(trouble);
        }
        Some(json!({
            "name": item.name,
            "about": item.about,
            "icon": item.icon,
            "kind": item.kind,
            "of": item.of,
            "state": if state.is_empty() { "starting" } else { &state },
            "why": why,
            "since": since,
            "pages": pages,
        }))
    }

    fn is_listed(&self, name: &str) -> bool {
        self.entries.iter().any(|entry| entry.name == name)
    }
}

fn look(address: &Address, secure: Option<bool>) -> Result<Page, String> {
    let host = address.host.as_deref().unwrap_or("127.0.0.1");
    let limit = defaults::PAGE_TIME;
    probe(host, address.port, &address.path, secure, limit).map_err(|error| match error.kind() {
        io::ErrorKind::InvalidData
        | io::ErrorKind::BrokenPipe
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::UnexpectedEof => NO_PAGE.into(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => TOO_LONG.into(),
        io::ErrorKind::ConnectionRefused => "nothing listens there".into(),
        _ => error.to_string(),
    })
}

/// An address as it stands in the address of a page.
fn as_host(address: &str) -> String {
    if address.contains(':') {
        format!("[{address}]")
    } else {
        address.into()
    }
}

/// A virtual machine from `watch/vms.rs`, with the words that everything else here has.
fn from_vm(one: &Value) -> Item {
    let state = match one["state"].as_str().unwrap_or_default() {
        "shut off" => "stopped",
        "crashed" => "failed",
        "shutting down" => "stopping",
        "asleep" => "paused",
        other => other,
    };
    Item {
        state: state.into(),
        since: one["since"].as_u64(),
        ..Item::default()
    }
}

/// A container from `watch/docker.rs`.
fn from_container(one: &Value) -> Item {
    let text = |name: &str| one[name].as_str().map(str::to_string);
    let ports = one["ports"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|port| {
            let address = port["address"].as_str().unwrap_or_default();
            let local = matches!(address, "127.0.0.1" | "::1" | "localhost");
            let host = Some(address).filter(|a| !local && !a.is_empty());
            let host = host.map(as_host);
            let place = Address {
                host,
                port: port["outside"].as_u64()?.try_into().ok()?,
                path: "/".into(),
                secure: None,
            };
            Some((place, local))
        });
    Item {
        name: text("name").unwrap_or_default(),
        about: text("about"),
        icon: None,
        kind: Some("container"),
        of: text("name"),
        state: text("state").unwrap_or_default(),
        why: text("why"),
        since: one["since"].as_u64(),
        given: text("web").and_then(|web| Address::parse(&web)),
        ports: ports.collect(),
    }
}

impl Source for Launcher {
    fn name(&self) -> &'static str {
        "launcher"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &[]
    }

    fn every(&self) -> Duration {
        defaults::LAUNCHER_EVERY
    }

    fn read(&mut self) -> Result<Reading, String> {
        self.refresh();
        let docker = match &*self.seen.containers.lock().unwrap() {
            None if self.seen.trouble.lock().unwrap().is_none() => return Ok(Reading::Starting),
            found => found.as_ref().is_none_or(|found| !found.is_null()),
        };
        if !docker && self.entries.is_empty() && self.problem.is_none() {
            return Ok(Reading::Absent);
        }
        let items = self.items();
        self.ask(&items);
        let list: Vec<_> = items
            .into_iter()
            .filter_map(|item| self.finish(item))
            .collect();
        Ok(Reading::Ready {
            values: Vec::new(),
            details: json!({ "list": list, "problem": self.problem }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{runs::probe::tests::answering, testing::temp_dir};

    const HTML: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\nhi";

    fn container(name: &str, state: &str, port: u16) -> Value {
        json!({ "name": name, "about": null, "web": null, "state": state, "why": null, "since": 5,
            "ports": [{ "outside": port, "inside": 80, "address": "" }] })
    }

    /// A launcher with these containers and this file, and a way to read its list.
    struct Setup(Launcher, Arc<Seen>, PathBuf);

    impl Setup {
        fn new(containers: Value, file: &str) -> Self {
            let path = temp_dir().join("services.yaml");
            fs::write(&path, file).unwrap();
            let seen = Arc::new(Seen::default());
            *seen.containers.lock().unwrap() = Some(containers);
            Self(Launcher::new(&path, seen.clone()), seen, path)
        }

        fn read(&mut self) -> Value {
            match self.0.read().unwrap() {
                Reading::Ready { details, .. } => details,
                other => panic!("not ready: {other:?}"),
            }
        }
    }

    #[test]
    fn addresses_are_read() {
        let of = |text| Address::parse(text).map(|a| (a.host, a.port, a.path, a.secure));
        assert_eq!(of("8096"), Some((None, 8096, "/".into(), None)));
        assert_eq!(of(":8096/web"), Some((None, 8096, "/web".into(), None)));
        let https = (Some("a.example".into()), 443, "/x".into(), Some(true));
        assert_eq!(of("https://a.example/x"), Some(https));
        let six = (Some("[::1]".into()), 81, "/".into(), Some(false));
        assert_eq!(of("http://[::1]:81"), Some(six));
        assert_eq!(of("http://[::1]").unwrap().1, 80);
        for bad in [
            "",
            "0",
            "70000",
            "web",
            "ftp://a",
            "https://",
            "http://a b",
            "8096/a\r\nX: y",
            "http://a@b",
        ] {
            assert_eq!(of(bad), None, "{bad}");
        }
    }

    #[test]
    fn mistakes_in_the_file_are_named() {
        assert_eq!(parse("# nothing yet\n"), Ok(vec![]));
        for (services, words) in [
            ("- name: A", "A: say which"),
            (
                "- {name: A, web: 1}\n  - {name: A, web: 2}",
                "two with this name",
            ),
            ("- {name: A, container: a, service: b}", "not both"),
            ("- {name: A, vm: a, service: b}", "not both"),
            ("- {name: A, web: everywhere}", "web must be"),
            ("- {name: '', web: 1}", "1 to 60"),
            ("- {name: A, webb: 1}", "ine 3"),
        ] {
            let error = parse(&format!("version: 1\nservices:\n  {services}\n")).unwrap_err();
            assert!(error.contains(words), "{error:?} lacks {words:?}");
        }
        assert!(parse("version: 2\n").unwrap_err().contains("version"));
        let example = parse(include_str!("../../../../install/services.example.yaml"));
        assert_eq!(example, Ok(vec![]));
    }

    #[test]
    fn containers_with_a_page_are_found_by_themselves() {
        let page = answering(HTML);
        let other = answering("-ERR what\r\n");
        let containers = json!([
            container("films", "running", page),
            container("store", "running", other)
        ]);
        let mut setup = Setup::new(containers, "");
        let list = setup.read()["list"].clone();
        assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
        assert_eq!(
            (&list[0]["name"], &list[0]["state"]),
            (&"films".into(), &"running".into())
        );
        let found = &list[0]["pages"][0];
        assert_eq!(
            (&found["port"], &found["status"], &found["secure"]),
            (&page.into(), &200.into(), &false.into())
        );
        assert!(found["ms"].is_u64());
        assert_eq!(found["recent"], json!([found["ms"]]));
        // Once stopped it stays in the list, without a time
        let stopped = json!([container("films", "stopped", page)]);
        *setup.1.containers.lock().unwrap() = Some(stopped);
        let one = &setup.read()["list"][0];
        assert_eq!(
            (&one["state"], &one["pages"][0]["ms"]),
            (&"stopped".into(), &Value::Null)
        );
    }

    #[test]
    fn a_page_that_does_not_answer_shows() {
        let port = answering("HTTP/1.1 503 No\r\n\r\n");
        let closed = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let containers = json!([
            container("a", "running", port),
            container("b", "running", closed)
        ]);
        let list = Setup::new(containers, "").read()["list"].clone();
        assert_eq!(list[0]["state"], "unhealthy");
        assert_eq!(list[0]["why"], "its page answers with error 503");
        assert_eq!(list[1]["state"], "unhealthy");
        assert_eq!(
            list[1]["why"],
            "its page does not answer: nothing listens there"
        );
    }

    #[test]
    fn the_file_comes_first_and_always_wins() {
        let page = answering(HTML);
        let file = format!(
            "version: 1\nservices:\n  - {{name: Site, about: Mine, icon: Si, web: 'http://127.0.0.1:{page}/x'}}\n  \
             - {{name: Films, container: films, web: {page}}}\n  - {{name: Old, container: old}}\n  \
             - {{name: Hide, container: hide, hidden: true}}\n  - {{name: Proxy, service: caddy.service}}\n"
        );
        let mut containers = json!([
            container("films", "running", 1),
            container("hide", "running", page)
        ]);
        containers[0]["about"] = "From its label".into();
        let mut setup = Setup::new(containers, &file);
        *setup.1.services.lock().unwrap() = Some(vec![crate::runs::services::Service {
            name: "caddy".into(),
            about: "Web server".into(),
            state: "failed",
            why: Some("it crashed".into()),
            since: Some(9),
            boot: "enabled".into(),
            pid: None,
            memory: None,
            restarts: 0,
        }]);
        let read = setup.read();
        let list = read["list"].as_array().unwrap();
        let names: Vec<_> = list
            .iter()
            .map(|one| one["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Site", "Films", "Old", "Proxy"]);
        assert_eq!(
            (&list[0]["state"], &list[0]["icon"]),
            (&"running".into(), &"Si".into())
        );
        assert_eq!(list[0]["pages"][0]["host"], "127.0.0.1");
        assert_eq!(
            (&list[1]["pages"][0]["port"], &list[1]["about"]),
            (&page.into(), &"From its label".into())
        );
        assert_eq!(list[2]["state"], "missing");
        assert_eq!(
            (&list[3]["state"], &list[3]["why"], &list[3]["about"]),
            (&"failed".into(), &"it crashed".into(), &"Web server".into())
        );
        assert_eq!(
            (&list[3]["kind"], &list[3]["of"]),
            (&"service".into(), &"caddy".into())
        );

        // A mistake keeps the last good list
        fs::write(&setup.2, format!("{file}oops: 1\n")).unwrap();
        let read = setup.read();
        assert_eq!(read["list"].as_array().unwrap().len(), 4);
        assert!(
            read["problem"].as_str().unwrap().contains("ine 8"),
            "{read}"
        );
        fs::remove_file(&setup.2).unwrap();
        let read = setup.read();
        assert_eq!(
            (&read["problem"], read["list"].as_array().unwrap().len()),
            (&Value::Null, 2)
        );
    }

    #[test]
    fn a_program_that_only_listens_does_not_hold_up_the_list() {
        // It takes connections and never says a word.
        let quiet = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = quiet.local_addr().unwrap().port();
        let file = format!("version: 1\nservices:\n  - {{name: Slow, web: {port}}}\n");
        let mut setup = Setup::new(json!([container("queue", "running", port)]), &file);
        let start = Instant::now();
        setup.read();
        setup.read();
        assert!(start.elapsed() < defaults::PAGE_TIME);
        let mut list = Value::Null;
        while start.elapsed() < defaults::PAGE_TIME * 4 && !setup.0.waiting.is_empty() {
            thread::sleep(Duration::from_millis(50));
            list = setup.read()["list"].clone();
        }
        // It is only a page where someone wrote that it is one.
        assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
        assert_eq!(list[0]["name"], "Slow");
        assert!(list[0]["why"].as_str().unwrap().contains("takes too long"));
    }

    #[test]
    fn when_nobody_can_see_the_containers_the_rest_still_shows() {
        let file = "version: 1\nservices:\n  - {name: A, container: a}\n  - {name: B, web: 1}\n";
        let mut setup = Setup::new(json!([container("a", "running", 1)]), file);
        *setup.1.trouble.lock().unwrap() = Some("Docker is stopped".into());
        let old = setup.1.containers.lock().unwrap().clone();
        for containers in [old, None] {
            *setup.1.containers.lock().unwrap() = containers;
            let list = setup.read()["list"].clone();
            assert_eq!(list[0]["state"], "unknown", "{list}");
            assert_eq!(list[0]["why"], "Docker is stopped");
            assert_eq!(list[1]["name"], "B");
        }
    }

    #[test]
    fn a_file_that_can_be_read_again_is_noticed() {
        let mut setup = Setup::new(json!([]), "");
        fs::remove_file(&setup.2).unwrap();
        fs::create_dir(&setup.2).unwrap();
        assert!(!setup.read()["problem"].is_null());
        assert_eq!(setup.0.stamp, None, "it is tried again each time");
    }

    #[test]
    fn a_server_without_docker_and_without_a_file_has_none() {
        let mut setup = Setup::new(Value::Null, "");
        assert_eq!(setup.0.read(), Ok(Reading::Absent));
        *setup.1.containers.lock().unwrap() = None;
        assert_eq!(setup.0.read(), Ok(Reading::Starting));
        let mut setup = Setup::new(json!([]), "");
        assert_eq!(setup.read()["list"], json!([]));
    }

    #[test]
    fn what_is_no_page_is_asked_less_often() {
        let minute = 60_000;
        let wait = |result: Result<Page, String>, since: Option<u64>, answered| {
            Asked {
                at: Instant::now(),
                since,
                result,
                changed: 0,
                answered,
                given: false,
            }
            .wait()
        };
        let page = || Page {
            secure: false,
            status: 200,
            time: Duration::ZERO,
            for_people: true,
        };
        let no_page = || Err(NO_PAGE.to_string());
        let old = Some(now() - 3 * minute);
        assert_eq!(wait(Ok(page()), old, true), defaults::PAGES_EVERY);
        assert_eq!(wait(no_page(), old, false), defaults::NO_PAGES_EVERY);
        // It may only be starting, or it was a page before, or nobody knows how old it is.
        let soon = Duration::from_secs(10);
        assert_eq!(wait(no_page(), Some(now() - minute), false), soon);
        assert_eq!(wait(no_page(), old, true), soon);
        assert_eq!(wait(no_page(), None, false), soon);
        assert_eq!(wait(Err("refused".into()), old, false), soon);
    }

    #[test]
    fn an_unknown_service_is_only_missing_when_the_list_is_there() {
        let file = "version: 1\nservices:\n  - {name: A, service: web.service}\n";
        let mut setup = Setup::new(Value::Null, file);
        assert_eq!(setup.read()["list"][0]["state"], "starting");
        *setup.1.services.lock().unwrap() = Some(vec![]);
        let item = setup.read()["list"][0].clone();
        assert_eq!(item["state"], "missing");
        assert_eq!(item["why"], "there is no service called web");
    }

    #[test]
    fn a_service_can_be_in_a_virtual_machine() {
        let page = answering(HTML);
        let file = format!(
            "version: 1\nservices:\n  - {{name: Home, vm: ha, web: {page}/x}}\n  \
             - {{name: Site, vm: ha, web: 'http://127.0.0.1:{page}'}}\n"
        );
        let mut setup = Setup::new(Value::Null, &file);
        assert_eq!(setup.read()["list"][0]["state"], "starting");
        let mut with = |state: &str, address: Value| {
            let vm = json!([{ "name": "ha", "state": state, "since": 5, "address": address }]);
            *setup.1.vms.lock().unwrap() = Some(vm);
            setup.read()["list"].clone()
        };
        let list = with("running", "127.0.0.1".into());
        assert_eq!(
            (
                &list[0]["kind"],
                &list[0]["of"],
                &list[0]["state"],
                &list[0]["since"]
            ),
            (&"vm".into(), &"ha".into(), &"running".into(), &5.into())
        );
        let place = &list[0]["pages"][0];
        assert_eq!(
            (&place["host"], &place["port"], &place["path"]),
            (&"127.0.0.1".into(), &page.into(), &"/x".into())
        );
        // Without the address of the machine, only a whole address still opens.
        let list = with("running", Value::Null);
        assert_eq!(list[0]["pages"], json!([]));
        assert_eq!(list[1]["pages"][0]["host"], "127.0.0.1");
        for (state, words) in [
            ("shut off", "stopped"),
            ("crashed", "failed"),
            ("asleep", "paused"),
            ("shutting down", "stopping"),
        ] {
            assert_eq!(with(state, Value::Null)[0]["state"], words);
        }
        *setup.1.vms_trouble.lock().unwrap() = Some("libvirt is stopped".into());
        let lost = setup.read()["list"][0].clone();
        assert_eq!(
            (&lost["state"], &lost["why"]),
            (&"unknown".into(), &"libvirt is stopped".into())
        );
        *setup.1.vms_trouble.lock().unwrap() = None;
        *setup.1.vms.lock().unwrap() = Some(json!([]));
        let gone = setup.read()["list"][0].clone();
        assert_eq!(
            (&gone["state"], &gone["why"]),
            (
                &"missing".into(),
                &"there is no virtual machine called ha".into()
            )
        );
        assert_eq!(as_host("fd00::2"), "[fd00::2]");
    }

    #[test]
    fn names_and_addresses_have_a_longest_length() {
        let file = |name: &str| format!("version: 1\nservices:\n  - {{name: {name}, web: 1}}\n");
        assert!(parse(&file(&"a".repeat(60))).is_ok());
        assert!(parse(&file(&"a".repeat(61))).is_err());
        let address = |n: usize| format!("80/{}", "a".repeat(n - 3));
        assert!(Address::parse(&address(500)).is_some());
        assert!(Address::parse(&address(501)).is_none());
        assert!(Address::parse("80/ä").is_none());
    }
}
