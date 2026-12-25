//! Containers, asked from the Docker Engine over its local socket. Only ever reads.

use std::{
    collections::HashMap,
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::Serialize;
use serde_json::{Value, json};

use super::Looker;
use crate::{command, defaults, logs, runs::times};

/// Where the program finds Docker.
const SOCKETS: [&str; 2] = ["run/docker.sock", "var/run/docker.sock"];

const STOPPED: &str = "Docker is stopped";

/// Asks the engine for one path. HTTP 1.0, so the answer ends when the connection does.
fn ask(
    socket: &Path,
    path: &str,
    limit: Option<Duration>,
) -> io::Result<(u16, BufReader<UnixStream>)> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(limit)?;
    stream.set_write_timeout(limit)?;
    write!(stream, "GET {path} HTTP/1.0\r\nHost: docker\r\n\r\n")?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    (&mut reader).take(8192).read_line(&mut line)?;
    let status = line.split(' ').nth(1).and_then(|code| code.parse().ok());
    let status = status.ok_or(io::ErrorKind::InvalidData)?;
    let mut headers = (&mut reader).take(64 * 1024);
    loop {
        line.clear();
        if headers.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line.trim().is_empty() {
            return Ok((status, reader));
        }
    }
}

fn get(socket: &Path, path: &str) -> Result<Value, String> {
    let words = |error: &dyn std::fmt::Display| format!("Docker does not answer: {error}");
    let (status, body) = ask(socket, path, Some(defaults::COMMAND_TIME)).map_err(|e| words(&e))?;
    let value: Value =
        serde_json::from_reader(body.take(defaults::MOST_WATCHED)).map_err(|e| words(&e))?;
    if status != 200 {
        let message = value["message"].as_str().unwrap_or("it gave no reason");
        return Err(format!("Docker says: {message}"));
    }
    Ok(value)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Port {
    /// On the server, and inside the container.
    pub outside: u16,
    pub inside: u16,
    /// The server's address it listens on. Empty means all of them.
    pub address: String,
}

/// What `docker inspect` says, which changes only when the container does.
#[derive(Clone, Debug, PartialEq)]
struct Facts {
    /// The name it was made with. The list gives a number once that name means a newer image.
    image: Option<String>,
    since: Option<u64>,
    why: Option<String>,
    state: &'static str,
    pid: u64,
    restarts: u64,
    ports: Vec<Port>,
}

/// The state in one plain word, and why it stopped if something went wrong.
fn state(state: &Value) -> (&'static str, Option<String>) {
    let exit = state["ExitCode"].as_i64().unwrap_or(0);
    match state["Status"].as_str().unwrap_or_default() {
        "running" => match state["Health"]["Status"].as_str() {
            Some("unhealthy") => {
                let last = state["Health"]["Log"].as_array().and_then(|log| log.last());
                let said = last.and_then(|check| check["Output"].as_str());
                let said = said.and_then(|text| text.lines().find(|l| !l.trim().is_empty()));
                let said = said.map(|line| line.trim().chars().take(200).collect::<String>());
                let why = said.map_or("its health check fails".into(), |said| {
                    format!("its health check fails: {said}")
                });
                ("unhealthy", Some(why))
            }
            Some("starting") => ("starting", None),
            _ => ("running", None),
        },
        "paused" => ("paused", None),
        "restarting" => (
            "restarting",
            Some(format!("it keeps ending, with error {exit}")),
        ),
        "created" => match state["Error"].as_str() {
            Some(error) if !error.is_empty() => ("failed", Some(error.into())),
            _ => ("stopped", Some("it was never started".into())),
        },
        "dead" => ("failed", Some("Docker could not remove it".into())),
        _ if state["OOMKilled"] == true => ("failed", Some("it ran out of memory".into())),
        // 137 and 143 are what a normal stop looks like.
        _ if matches!(exit, 0 | 137 | 143) => ("stopped", None),
        _ => {
            let error = state["Error"].as_str().filter(|text| !text.is_empty());
            let why = error.map_or(format!("it ended with error {exit}"), str::to_string);
            ("failed", Some(why))
        }
    }
}

/// Published TCP ports, which the settings of a container also tell while it is stopped.
fn ports(settings: &Value, now: &Value) -> Vec<Port> {
    let mut ports = Vec::new();
    // While it runs, Docker knows the numbers it chose itself.
    let running = now.as_object().filter(|map| !map.is_empty());
    let map = running.or(settings.as_object());
    for (inside, places) in map.into_iter().flatten() {
        let Some(inside) = inside.strip_suffix("/tcp").and_then(|n| n.parse().ok()) else {
            continue;
        };
        for place in places.as_array().into_iter().flatten() {
            let outside = place["HostPort"].as_str().and_then(|n| n.parse().ok());
            let address = place["HostIp"].as_str().unwrap_or_default();
            // The same port is listed for IPv4 and IPv6.
            let address = if matches!(address, "0.0.0.0" | "::") {
                ""
            } else {
                address
            };
            if let Some(outside) = outside.filter(|port| *port > 0) {
                let port = Port {
                    outside,
                    inside,
                    address: address.into(),
                };
                if !ports.contains(&port) {
                    ports.push(port);
                }
            }
        }
    }
    ports.sort_by_key(|port| port.outside);
    ports
}

fn facts(inspected: &Value) -> Facts {
    let now = &inspected["State"];
    let (state, why) = state(now);
    let running = now["Running"] == true;
    let since = &now[if running { "StartedAt" } else { "FinishedAt" }];
    Facts {
        image: inspected["Config"]["Image"].as_str().map(str::to_string),
        since: since.as_str().and_then(times::stamp),
        why,
        state,
        pid: now["Pid"].as_u64().unwrap_or(0),
        restarts: inspected["RestartCount"].as_u64().unwrap_or(0),
        ports: ports(
            &inspected["HostConfig"]["PortBindings"],
            &inspected["NetworkSettings"]["Ports"],
        ),
    }
}

struct Known {
    /// What the list said when the facts were read.
    status: (String, String),
    read_at: Instant,
    facts: Facts,
    /// Where its use of the server is counted, and the count at the last look.
    group: Option<Group>,
    used: Option<(Instant, u64)>,
}

pub struct Containers {
    root: PathBuf,
    /// Whether someone stopped Docker.
    stopped: fn() -> bool,
    cores: f64,
    known: HashMap<String, Known>,
    /// By the id of the image, what `digests` found and when.
    digests: HashMap<String, (Instant, Vec<String>)>,
}

impl Containers {
    pub fn new(root: &Path) -> Self {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            root: root.to_path_buf(),
            stopped,
            cores: cores as f64,
            known: HashMap::new(),
            digests: HashMap::new(),
        }
    }
}

/// A number from a file with one name and value on each line.
fn number_in(file: &Path, name: &str) -> Option<u64> {
    let text = fs::read_to_string(file).ok()?;
    let value = text
        .lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix(' '));
    value?.trim().parse().ok()
}

/// The folders where Linux counts what one container uses.
struct Group {
    processor: PathBuf,
    memory: PathBuf,
    /// Before 2021 most Linux versions counted in another way, with a folder for each kind.
    old: bool,
}

impl Group {
    fn of(root: &Path, pid: u64) -> Option<Self> {
        let text = fs::read_to_string(root.join(format!("proc/{pid}/cgroup"))).ok()?;
        // Lines are `number:kinds:/folder`, without kinds in the new way.
        let folder = |wanted: &str| {
            text.lines().find_map(|line| {
                let (kinds, folder) = line.split_once(':')?.1.split_once(":/")?;
                let fits = kinds.split(',').any(|kind| kind == wanted);
                // Without a folder of its own, the count would be of the whole server.
                (fits && !folder.is_empty())
                    .then(|| root.join("sys/fs/cgroup").join(wanted).join(folder))
            })
        };
        if let Some(new) = folder("").filter(|new| new.join("cpu.stat").exists()) {
            return Some(Self {
                processor: new.clone(),
                memory: new,
                old: false,
            });
        }
        Some(Self {
            processor: folder("cpuacct")?,
            memory: folder("memory")?,
            old: true,
        })
    }

    /// Processor time so far, in millionths of a second.
    fn processor(&self) -> Option<u64> {
        if self.old {
            return Some(number(&self.processor.join("cpuacct.usage"))? / 1000);
        }
        number_in(&self.processor.join("cpu.stat"), "usage_usec")
    }

    /// Memory in use, without files that Linux only keeps because there is room.
    fn memory(&self) -> Option<u64> {
        let (all, kept) = if self.old {
            ("memory.usage_in_bytes", "total_inactive_file")
        } else {
            ("memory.current", "inactive_file")
        };
        let kept = number_in(&self.memory.join("memory.stat"), kept).unwrap_or(0);
        Some(number(&self.memory.join(all))?.saturating_sub(kept))
    }
}

/// Whether systemd has Docker switched off. Then a connection would start it again, because
/// most servers start Docker when something connects to its socket.
fn stopped() -> bool {
    let args = ["show", "docker.service", "--property=LoadState,ActiveState"];
    let output = command::run("systemctl", &args, defaults::COMMAND_TIME);
    output.is_ok_and(|output| output.is_some_and(|output| is_off(&output.text)))
}

fn is_off(text: &str) -> bool {
    let has = |line: &str| text.lines().any(|l| l == line);
    has("LoadState=loaded")
        && ["inactive", "failed", "deactivating"]
            .iter()
            .any(|state| has(&format!("ActiveState={state}")))
}

/// Whether Docker's own note of its process number is true. That saves asking systemd.
fn has_process(root: &Path) -> bool {
    number(&root.join("run/docker.pid"))
        .is_some_and(|pid| root.join(format!("proc/{pid}")).exists())
}

/// A file that only holds a number.
fn number(file: &Path) -> Option<u64> {
    fs::read_to_string(file).ok()?.trim().parse().ok()
}

impl Known {
    /// Its share of the whole server's processors since the last look, in percent.
    fn processor(&mut self, cores: f64) -> Option<f64> {
        let count = self.group.as_ref()?.processor()?;
        let now = Instant::now();
        let (then, before) = self.used.replace((now, count))?;
        let time = now.duration_since(then).as_micros() as f64;
        let used = count.checked_sub(before)? as f64;
        (time > 0.0).then(|| (used / time / cores * 1000.0).round() / 10.0)
    }
}

/// The labels that say something to a person, or to the dashboard.
fn label<'a>(one: &'a Value, name: &str) -> Option<&'a str> {
    let text = one["Labels"][name].as_str()?.trim();
    (!text.is_empty()).then_some(text)
}

impl Containers {
    /// Under which versions the registry knows an image. Fetching it again can add one, although
    /// the image itself never changes.
    fn digests(&mut self, socket: &Path, image: &str) -> Vec<String> {
        if !image.strip_prefix("sha256:").is_some_and(is_name) {
            return Vec::new();
        }
        if let Some((at, known)) = self.digests.get(image)
            && at.elapsed() < defaults::DETAILS_EVERY
        {
            return known.clone();
        }
        let about = get(socket, &format!("/images/{image}/json")).unwrap_or_default();
        let names = about["RepoDigests"].as_array().into_iter().flatten();
        let found = names.filter_map(|name| Some(name.as_str()?.split_once('@')?.1.to_string()));
        let found: Vec<_> = found.collect();
        self.digests
            .insert(image.into(), (Instant::now(), found.clone()));
        found
    }
}

impl Looker for Containers {
    fn look(&mut self) -> Result<Option<Value>, String> {
        let sockets = SOCKETS.map(|socket| self.root.join(socket));
        let Some(socket) = sockets.iter().find(|socket| socket.exists()) else {
            return Ok(None);
        };
        if !has_process(&self.root) && (self.stopped)() {
            return Err(STOPPED.into());
        }
        let all = get(socket, "/containers/json?all=1")?;
        let all = all.as_array().ok_or("Docker gave no list")?;
        let ids: Vec<_> = all.iter().filter_map(|one| one["Id"].as_str()).collect();
        self.known.retain(|id, _| ids.contains(&&**id));
        self.digests
            .retain(|image, _| all.iter().any(|one| one["ImageID"] == **image));
        let mut list = Vec::new();
        for one in all {
            let text = |name: &str| one[name].as_str().unwrap_or_default().to_string();
            let id = text("Id");
            let status = (text("State"), text("Status"));
            // "Up 5 minutes" only grows. After a restart it starts small again.
            let same = self.known.get(&id).is_some_and(|known| {
                known.status == status && known.read_at.elapsed() < defaults::DETAILS_EVERY
            });
            if !same {
                let inspected = match get(socket, &format!("/containers/{id}/json")) {
                    Ok(inspected) => inspected,
                    // It was removed since the list was made.
                    Err(error) if error.contains("No such container") => continue,
                    Err(error) => return Err(error),
                };
                let facts = facts(&inspected);
                let old = self.known.remove(&id).filter(|k| k.facts.pid == facts.pid);
                let (group, used) = match old {
                    Some(old) if old.group.is_some() => (old.group, old.used),
                    _ => (Group::of(&self.root, facts.pid), None),
                };
                let known = Known {
                    status,
                    read_at: Instant::now(),
                    facts,
                    group,
                    used,
                };
                self.known.insert(id.clone(), known);
            }
            let known = self.known.get_mut(&id).unwrap();
            let processor = known.processor(self.cores);
            let name = one["Names"][0].as_str().unwrap_or(&id);
            let about =
                label(one, "mainlib.about").or(label(one, "org.opencontainers.image.description"));
            list.push(json!({
                "name": name.trim_start_matches('/'),
                "image": known.facts.image.clone().unwrap_or(text("Image")),
                "about": about,
                "web": label(one, "mainlib.web"),
                "project": label(one, "com.docker.compose.project"),
                "state": known.facts.state,
                "why": known.facts.why,
                "since": known.facts.since,
                "restarts": known.facts.restarts,
                "ports": known.facts.ports,
                "cpu": processor,
                "memory": known.group.as_ref().and_then(Group::memory),
            }));
            // Images that were made on this server have none.
            let digests = self.digests(socket, &text("ImageID"));
            if !digests.is_empty() {
                list.last_mut().unwrap()["digests"] = json!(digests);
            }
        }
        list.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        Ok(Some(json!(list)))
    }
}

/// Whether Docker could have given this name. It goes into a web address, so nothing else may.
fn is_name(name: &str) -> bool {
    let good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    name.len() <= 128
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(good)
}

/// Sends the log of a container as lines, and goes on until the other side is gone.
pub fn follow_log(
    container: &str,
    lines: u32,
    follow: bool,
    output: impl Write,
) -> Result<(), String> {
    let root = Path::new("/");
    let sockets = SOCKETS.map(|socket| root.join(socket));
    let socket = sockets.iter().find(|socket| socket.exists());
    let socket = socket.ok_or("Docker is not on this server")?;
    if !has_process(root) && stopped() {
        return Err(STOPPED.into());
    }
    send_log(socket, container, lines, follow, output)
}

fn send_log(
    socket: &Path,
    container: &str,
    lines: u32,
    follow: bool,
    mut output: impl Write,
) -> Result<(), String> {
    let mut say = |line: &logs::Line| {
        let mut text = serde_json::to_vec(line)?;
        text.push(b'\n');
        output.write_all(&text)?;
        output.flush()
    };
    if !is_name(container) {
        return Err("this is not a name of a container".into());
    }
    let inspected = match get(socket, &format!("/containers/{container}/json")) {
        Ok(inspected) => inspected,
        Err(error) => {
            let line = if error.contains("No such container") {
                logs::Line::end(&error)
            } else {
                logs::Line::note(&error)
            };
            let _ = say(&line);
            return Ok(());
        }
    };
    let plain = inspected["Config"]["Tty"] == true;
    let lines = lines.min(defaults::MOST_LOG_LINES);
    let path = format!(
        "/containers/{container}/logs?stdout=1&stderr=1&timestamps=1&follow={}&tail={lines}",
        u8::from(follow)
    );
    let (status, body) =
        ask(socket, &path, None).map_err(|error| format!("Docker does not answer: {error}"))?;
    if status != 200 {
        let mut text = String::new();
        let _ = body.take(4096).read_to_string(&mut text);
        let value: Value = serde_json::from_str(&text).unwrap_or_default();
        let _ = say(&logs::Line::end(
            value["message"]
                .as_str()
                .unwrap_or("Docker does not give this log."),
        ));
        return Ok(());
    }
    let reader: Box<dyn Read> = if plain {
        Box::new(body)
    } else {
        Box::new(Parts::new(body))
    };
    let mut reader = BufReader::new(reader);
    loop {
        let mut bytes = Vec::new();
        let read = (&mut reader)
            .take(defaults::LONGEST_LOG_LINE as u64)
            .read_until(b'\n', &mut bytes);
        if read.map_err(|e| e.to_string())? == 0 {
            if follow {
                let _ = say(&logs::Line::end("The container stopped."));
            }
            return Ok(());
        }
        let text = String::from_utf8_lossy(&bytes);
        let (at, text) = match text.split_once(' ') {
            Some((stamp, rest)) if times::stamp(stamp).is_some() => (times::stamp(stamp), rest),
            _ => (None, &*text),
        };
        let line = logs::Line {
            at,
            text: logs::clean(text),
            ..logs::Line::default()
        };
        if say(&line).is_err() {
            return Ok(());
        }
    }
}

/// Takes away the eight bytes that Docker puts before each piece of a log.
struct Parts<R> {
    inner: R,
    left: usize,
}

impl<R: Read> Parts<R> {
    fn new(inner: R) -> Self {
        Self { inner, left: 0 }
    }
}

impl<R: Read> Read for Parts<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 {
            let mut head = [0; 8];
            match self.inner.read_exact(&mut head) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(0),
                Err(error) => return Err(error),
            }
            self.left = u32::from_be_bytes([head[4], head[5], head[6], head[7]]) as usize;
        }
        let most = buffer.len().min(self.left);
        let read = self.inner.read(&mut buffer[..most])?;
        self.left -= read;
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use std::{os::unix::net::UnixListener, thread};

    use super::*;
    use crate::testing::temp_dir;

    /// A folder that looks like a server where Docker gives these answers.
    fn docker(answer: impl Fn(&str) -> (u16, Vec<u8>) + Send + 'static) -> PathBuf {
        let root = temp_dir();
        fs::create_dir(root.join("run")).unwrap();
        let listener = UnixListener::bind(root.join("run/docker.sock")).unwrap();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                reader.read_line(&mut line).unwrap();
                while line.trim_end().lines().last() != Some("") && !line.ends_with("\n\r\n") {
                    reader.read_line(&mut line).unwrap();
                }
                let (status, body) = answer(line.split(' ').nth(1).unwrap());
                write!(stream, "HTTP/1.0 {status} x\r\nA: b\r\n\r\n").unwrap();
                let _ = stream.write_all(&body);
            }
        });
        root
    }

    fn ok(value: &Value) -> (u16, Vec<u8>) {
        (200, value.to_string().into_bytes())
    }

    fn missing() -> (u16, Vec<u8>) {
        let words = json!({ "message": "No such container: x" });
        (404, words.to_string().into_bytes())
    }

    fn files(root: &Path, files: &[(&str, &str)]) {
        for (name, text) in files {
            let file = root.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
    }

    fn running(pid: u64) -> Value {
        json!({
            "State": { "Status": "running", "Running": true, "Pid": pid, "StartedAt": "2026-12-01T10:00:00.5Z" },
            "RestartCount": 2,
            "NetworkSettings": { "Ports": {
                "80/tcp": [{ "HostIp": "0.0.0.0", "HostPort": "8080" }, { "HostIp": "::", "HostPort": "8080" }],
                "53/udp": [{ "HostIp": "", "HostPort": "53" }],
                "81/tcp": [{ "HostIp": "127.0.0.1", "HostPort": "81" }],
                "82/tcp": null,
            } },
        })
    }

    #[test]
    fn containers_are_listed_with_what_they_use() {
        let root = docker(|path| match path {
            "/containers/json?all=1" => ok(&json!([
                { "Id": "b", "Names": ["/films"], "Image": "films:1", "State": "running", "Status": "Up",
                  "Labels": { "mainlib.about": "Films", "mainlib.web": " ", "com.docker.compose.project": "home" } },
                { "Id": "a", "Names": ["/broken"], "Image": "x", "State": "exited", "Status": "Exited (3)",
                  "Labels": { "org.opencontainers.image.description": "A tool", "mainlib.web": "90/x" } },
                { "Id": "gone", "Names": ["/gone"], "Image": "x", "State": "exited", "Status": "Exited (0)" },
            ])),
            "/containers/b/json" => ok(&running(7)),
            "/containers/a/json" => ok(&json!({
                "Config": { "Image": "tool:2" },
                "State": { "Status": "exited", "ExitCode": 3, "Pid": 0, "FinishedAt": "2026-12-01T10:00:00Z" },
                "HostConfig": { "PortBindings": { "80/tcp": [{ "HostIp": "", "HostPort": "90" }] } },
            })),
            _ => missing(),
        });
        files(
            &root,
            &[
                ("proc/7/cgroup", "0::/system.slice/docker-b.scope\n"),
                (
                    "sys/fs/cgroup/system.slice/docker-b.scope/cpu.stat",
                    "usage_usec 5\n",
                ),
                (
                    "sys/fs/cgroup/system.slice/docker-b.scope/memory.current",
                    "1000\n",
                ),
                (
                    "sys/fs/cgroup/system.slice/docker-b.scope/memory.stat",
                    "file 9\ninactive_file 300\n",
                ),
            ],
        );
        let mut containers = Containers::new(&root);
        let list = containers.look().unwrap().unwrap();
        assert_eq!(list.as_array().unwrap().len(), 2);
        let (broken, films) = (&list[0], &list[1]);
        assert_eq!(
            *films,
            json!({ "name": "films", "image": "films:1", "about": "Films", "web": null, "project": "home",
                "state": "running", "why": null, "since": 1_796_119_200_500_u64, "restarts": 2,
                "ports": [{ "outside": 81, "inside": 81, "address": "127.0.0.1" }, { "outside": 8080, "inside": 80, "address": "" }],
                "cpu": null, "memory": 700 })
        );
        assert_eq!(
            (&broken["about"], &broken["image"]),
            (&json!("A tool"), &json!("tool:2"))
        );
        assert_eq!(broken["web"], "90/x");
        assert_eq!(broken["state"], "failed");
        assert_eq!(broken["why"], "it ended with error 3");
        assert_eq!(broken["ports"][0]["outside"], 90);
        // The processor needs two looks. It can never be more than the whole server.
        files(
            &root,
            &[(
                "sys/fs/cgroup/system.slice/docker-b.scope/cpu.stat",
                "usage_usec 6\n",
            )],
        );
        let again = containers.look().unwrap().unwrap();
        let share = again[1]["cpu"].as_f64().unwrap();
        assert!((0.0..=100.0).contains(&share), "{share}");
    }

    #[test]
    fn the_share_of_the_processor_is_of_the_whole_server() {
        let root = temp_dir();
        files(&root, &[("cpu.stat", "user_usec 1\nusage_usec 3000000\n")]);
        let group = Group {
            processor: root.clone(),
            memory: root,
            old: false,
        };
        let long_ago = Instant::now().checked_sub(Duration::from_secs(2)).unwrap();
        let mut known = Known {
            status: (String::new(), String::new()),
            read_at: long_ago,
            facts: facts(&running(1)),
            group: Some(group),
            used: Some((long_ago, 1_000_000)),
        };
        // Two seconds of work in two seconds, on one of four processors.
        assert_eq!(known.processor(4.0), Some(25.0));
        known.used = Some((long_ago, 9_000_000));
        assert_eq!(known.processor(4.0), None);
    }

    #[test]
    fn older_servers_count_in_another_way() {
        let root = temp_dir();
        files(
            &root,
            &[
                (
                    "proc/7/cgroup",
                    "4:memory:/docker/b\n2:cpu,cpuacct:/docker/b\n0::/docker/b\n",
                ),
                ("proc/8/cgroup", "4:memory:/\n2:cpu,cpuacct:/\n0::/\n"),
                ("sys/fs/cgroup/cpuacct/docker/b/cpuacct.usage", "7000000\n"),
                (
                    "sys/fs/cgroup/memory/docker/b/memory.usage_in_bytes",
                    "500\n",
                ),
                (
                    "sys/fs/cgroup/memory/docker/b/memory.stat",
                    "inactive_file 1\ntotal_inactive_file 100\n",
                ),
            ],
        );
        let group = Group::of(&root, 7).unwrap();
        assert_eq!((group.processor(), group.memory()), (Some(7000), Some(400)));
        // It shares the count with the whole server, so it says nothing about the container.
        assert!(Group::of(&root, 8).is_none());
    }

    #[test]
    fn docker_can_be_missing_or_broken() {
        assert_eq!(Containers::new(&temp_dir()).look(), Ok(None));
        let refusing = docker(|_| (500, br#"{"message":"out of order"}"#.to_vec()));
        let error = Containers::new(&refusing).look().unwrap_err();
        assert_eq!(error, "Docker says: out of order");
        let broken = docker(|_| (200, b"[".to_vec()));
        let error = Containers::new(&broken).look().unwrap_err();
        assert!(error.starts_with("Docker does not answer"), "{error}");
    }

    #[test]
    fn docker_that_someone_stopped_is_left_alone() {
        let root = docker(|_| panic!("this connection would start it again"));
        let mut containers = Containers::new(&root);
        containers.stopped = || true;
        assert_eq!(containers.look(), Err("Docker is stopped".into()));
        // Its process is there, so there is no need to ask.
        files(&root, &[("run/docker.pid", "7"), ("proc/7/stat", "")]);
        assert!(has_process(&root));
        files(&root, &[("run/docker.pid", "8")]);
        assert!(!has_process(&root));
        assert!(is_off("LoadState=loaded\nActiveState=inactive\n"));
        assert!(is_off("LoadState=loaded\nActiveState=failed\n"));
        assert!(!is_off("LoadState=loaded\nActiveState=active\n"));
        assert!(!is_off("LoadState=not-found\nActiveState=inactive\n"));
    }

    #[test]
    fn states_are_plain_words() {
        for (given, word, why) in [
            (json!({ "Status": "running" }), "running", ""),
            (
                json!({ "Status": "running", "Health": { "Status": "starting" } }),
                "starting",
                "",
            ),
            (
                json!({ "Status": "running", "Health": { "Status": "unhealthy", "Log": [{ "Output": "old" }, { "Output": "\n no route \nx" }] } }),
                "unhealthy",
                "its health check fails: no route",
            ),
            (
                json!({ "Status": "running", "Health": { "Status": "unhealthy" } }),
                "unhealthy",
                "its health check fails",
            ),
            (json!({ "Status": "paused" }), "paused", ""),
            (
                json!({ "Status": "restarting", "ExitCode": 2 }),
                "restarting",
                "it keeps ending, with error 2",
            ),
            (
                json!({ "Status": "created" }),
                "stopped",
                "it was never started",
            ),
            (
                json!({ "Status": "created", "Error": "port taken" }),
                "failed",
                "port taken",
            ),
            (
                json!({ "Status": "dead" }),
                "failed",
                "Docker could not remove it",
            ),
            (
                json!({ "Status": "exited", "ExitCode": 137, "OOMKilled": true }),
                "failed",
                "it ran out of memory",
            ),
            (
                json!({ "Status": "exited", "ExitCode": 143 }),
                "stopped",
                "",
            ),
            (
                json!({ "Status": "exited", "ExitCode": 1, "Error": "no such file" }),
                "failed",
                "no such file",
            ),
        ] {
            let (state, reason) = state(&given);
            assert_eq!((state, reason.as_deref().unwrap_or("")), (word, why));
        }
    }

    /// The lines someone gets who follows this container.
    fn followed(root: &Path, container: &str) -> Vec<logs::Line> {
        let mut out = Vec::new();
        send_log(
            &root.join("run/docker.sock"),
            container,
            9_999_999,
            true,
            &mut out,
        )
        .unwrap();
        let lines = String::from_utf8(out).unwrap();
        lines
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn logs_become_lines() {
        let root = docker(|path| match path {
            "/containers/films/json" => ok(&json!({ "Config": { "Tty": false } })),
            "/containers/screen/json" => ok(&json!({ "Config": { "Tty": true } })),
            "/containers/remote/json" => ok(&json!({})),
            path if path.starts_with("/containers/films/logs?") => {
                assert!(path.ends_with(&format!("tail={}", defaults::MOST_LOG_LINES)));
                let mut body = Vec::new();
                for (stream, text) in [
                    (1, "2026-12-01T10:00:00Z \u{1b}[31mred\u{1b}[0m\n"),
                    (2, "2026-12-01T10:00:01Z in two "),
                    (2, "pieces\n"),
                ] {
                    body.extend([stream, 0, 0, 0]);
                    body.extend(u32::try_from(text.len()).unwrap().to_be_bytes());
                    body.extend(text.as_bytes());
                }
                (200, body)
            }
            path if path.starts_with("/containers/screen/logs?") => {
                (200, b"2026-12-01T10:00:00Z hi\r\nno time\n".to_vec())
            }
            path if path.starts_with("/containers/remote/logs?") => {
                let words = r#"{"message":"this logging driver does not support reading"}"#;
                (501, words.as_bytes().to_vec())
            }
            _ => missing(),
        });
        let texts = |name| -> Vec<_> {
            let lines = followed(&root, name);
            lines
                .into_iter()
                .map(|l| (l.at.is_some(), l.text, l.note))
                .collect()
        };
        let line = |at, text: &str| (at, text.to_string(), false);
        let note = |text: &str| (false, text.to_string(), true);
        let end = note("The container stopped.");
        assert_eq!(
            texts("films"),
            [line(true, "red"), line(true, "in two pieces"), end.clone()]
        );
        assert_eq!(
            texts("screen"),
            [line(true, "hi"), line(false, "no time"), end]
        );
        assert_eq!(
            texts("remote"),
            [note("this logging driver does not support reading")]
        );
        assert_eq!(texts("other"), [note("Docker says: No such container: x")]);
        let socket = root.join("run/docker.sock");
        for bad in ["", "../x", "-x", "a b", "a/b"] {
            assert!(
                send_log(&socket, bad, 1, true, Vec::new()).is_err(),
                "{bad}"
            );
        }
    }
}
