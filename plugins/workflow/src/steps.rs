//! What each step does on the server. Steps run as the person whose workflow it is, with that
//! person's own rights: nothing here can use sudo. A step that cannot work here says why, and
//! `missing` tells it before a run starts.

use std::{
    collections::HashMap,
    env,
    ffi::{OsStr, OsString},
    io::{Read, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::Duration,
};

use mainlib::dashboards::files::version;
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    cards::{CardType, Kind, TIME_LIMIT, TOKEN_BUDGET},
    workflow::Card,
};

/// The program that runs one AI step. The Agents plugin brings it.
const AGENTS: &str = "/usr/local/bin/mainlib-agents";
/// The program that runs one render. The Blender plugin brings it.
const BLENDER: &str = "/usr/local/bin/mainlib-blender";
/// How much output of a program is kept. The end matters most, so the start goes first.
const LONGEST_OUTPUT: usize = 128 * 1024;
/// How long a program that was asked to end may take.
const TIME_TO_END: Duration = Duration::from_secs(5);
const LOG_LINES: u64 = 200;

pub struct Call {
    /// Names this try of this step, also after the program was started again.
    pub key: String,
    pub card: Card,
    pub input: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Done(String),
    Failed(String),
    /// It was cut off, and nobody knows what it did.
    Unknown,
}

/// What an alert looks at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Health {
    Fine,
    Stopped,
    Unhealthy,
}

/// The engine only knows this much about the server, so the tests can stand in for it.
pub trait Steps: Send + Sync {
    /// What this server lacks for a type of card, or nothing.
    fn missing(&self, card: &CardType) -> Option<String>;
    /// Runs one step to its end.
    fn run(&self, call: &Call) -> Outcome;
    /// Asks a step to end.
    fn stop(&self, key: &str);
    /// How a container or service is, or nothing if it cannot be told.
    fn health(&self, name: &str) -> Option<Health>;
}

pub struct Server {
    home: PathBuf,
    agents: PathBuf,
    blender: PathBuf,
    /// Where programs are looked for. The tests put stand-ins there.
    path: OsString,
    /// The programs that are running, by the step that started them.
    running: Mutex<HashMap<String, i32>>,
}

/// Where a name is found.
enum Target {
    Container,
    Service,
    /// A service of the person, not of the whole server.
    OwnService,
}

/// What systemd says when the person may not do something, in words that help.
fn not_allowed(name: &str, why: String) -> String {
    let refused = ["authentication required", "Access denied", "not permitted"];
    match refused.iter().any(|words| why.contains(words)) {
        true => format!("this person may not restart {name}, because it belongs to the server"),
        false => why,
    }
}

/// The log of a service, or why it cannot be seen. journalctl only gives a hint about that.
fn seen(name: &str, log: String) -> Result<String, String> {
    if log.contains("-- No entries --") && log.contains("not seeing messages") {
        return Err(format!(
            "this person may not read the log of {name}. The groups adm and systemd-journal may"
        ));
    }
    Ok(log)
}

/// Names of containers, services and datasets. Nothing here can be taken for an option.
fn is_name(name: &str) -> bool {
    let good = |c: char| c.is_ascii_alphanumeric() || "_.@:/-".contains(c);
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.len() < 200
        && name.chars().all(good)
}

fn text<'a>(card: &'a Card, name: &str) -> &'a str {
    card.settings
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
}

/// Takes from the front until it is short enough.
fn keep_end(bytes: &[u8]) -> String {
    let from = bytes.len().saturating_sub(LONGEST_OUTPUT);
    let text = String::from_utf8_lossy(&bytes[from..]);
    match from {
        0 => text.into_owned(),
        _ => format!("(the start is cut off)\n{text}"),
    }
}

impl Server {
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.into(),
            agents: AGENTS.into(),
            blender: BLENDER.into(),
            path: env::var_os("PATH").unwrap_or_default(),
            running: Mutex::default(),
        }
    }

    fn on_path(&self, name: &str) -> bool {
        env::split_paths(&self.path).any(|folder| folder.join(name).is_file())
    }

    fn start(&self, name: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new(name);
        command.env("PATH", &self.path);
        command
    }

    /// Runs a program to its end and gives everything it wrote.
    fn program(&self, key: &str, command: &mut Command, input: &str) -> Result<String, String> {
        let name = command.get_program().to_string_lossy().into_owned();
        let cannot = |error: std::io::Error| match error.kind() {
            std::io::ErrorKind::NotFound => format!("{name} is not installed"),
            _ => format!("{name} could not be started: {error}"),
        };
        let (mut output, writer) = std::io::pipe().map_err(cannot)?;
        let errors = writer.try_clone().map_err(cannot)?;
        // Its own group, so that everything it starts can be ended with it
        command.stdin(Stdio::piped()).stdout(writer).stderr(errors);
        command.current_dir(&self.home).process_group(0);
        let child = command.spawn();
        // The command keeps the writing ends open, and reading would never finish
        command.stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = child.map_err(cannot)?;
        let group = child.id() as i32;
        self.running.lock().unwrap().insert(key.into(), group);
        if let Some(mut stdin) = child.stdin.take() {
            let input = input.to_string();
            // Many programs never read it, so failing to write is fine
            std::thread::spawn(move || drop(stdin.write_all(input.as_bytes())));
        }
        let mut kept = Vec::new();
        let mut part = [0; 8192];
        while let Ok(count) = output.read(&mut part) {
            if count == 0 {
                break;
            }
            kept.extend_from_slice(&part[..count]);
            if kept.len() > 4 * LONGEST_OUTPUT {
                kept.drain(..kept.len() - 2 * LONGEST_OUTPUT);
            }
        }
        let status = child.wait().map_err(cannot)?;
        self.running.lock().unwrap().remove(key);
        let text = keep_end(&kept);
        if status.success() {
            return Ok(text);
        }
        let why = match status.code() {
            Some(code) => format!("{name} ended with code {code}"),
            None => format!("{name} was stopped"),
        };
        Err(format!("{why}\n{text}").trim_end().to_string())
    }

    /// Asks something short, outside of any step.
    fn ask(&self, name: &str, args: &[&str]) -> Option<String> {
        let mut command = self.start(name);
        let output = command.args(args).stdin(Stdio::null()).output().ok()?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        output.status.success().then_some(text)
    }

    fn target(&self, name: &str) -> Result<Target, String> {
        if !is_name(name) {
            return Err(format!(
                "\"{name}\" is not a name of a container or service"
            ));
        }
        let container = ["container", "inspect", "-f", "{{.Name}}", name];
        if self.on_path("docker") && self.ask("docker", &container).is_some() {
            return Ok(Target::Container);
        }
        let loaded = |own: &[&str]| {
            let args = [own, &["show", "-p", "LoadState", "--value", name]].concat();
            self.ask("systemctl", &args).as_deref() == Some("loaded")
        };
        if loaded(&[]) {
            return Ok(Target::Service);
        }
        if loaded(&["--user"]) {
            return Ok(Target::OwnService);
        }
        Err(format!(
            "there is no container or service called {name} that you may see"
        ))
    }

    fn logs(&self, call: &Call) -> Result<String, String> {
        let name = call.card.runs_on.as_str();
        let lines = call.card.settings.get("lines").and_then(Value::as_u64);
        let lines = lines.unwrap_or(LOG_LINES).to_string();
        let mut command = match self.target(name)? {
            Target::Container => {
                let mut command = self.start("docker");
                command.args(["logs", "--timestamps", "--tail", &lines, name]);
                command
            }
            other => {
                let unit = if matches!(other, Target::Service) {
                    "--unit"
                } else {
                    "--user-unit"
                };
                let mut command = self.start("journalctl");
                command.args(["--no-pager", "-o", "short-iso", "-n", &lines, unit, name]);
                // The words are looked at below
                command.env("LC_ALL", "C.UTF-8");
                command
            }
        };
        seen(name, self.program(&call.key, &mut command, "")?)
    }

    fn check(&self, call: &Call) -> Result<String, String> {
        let address = text(&call.card, "address");
        if !address.starts_with("http://") && !address.starts_with("https://") {
            return Err("the address must start with http:// or https://".into());
        }
        let mut command = self.start("curl");
        command.args([
            "-sS",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code}",
            "--max-time",
            "20",
        ]);
        command.args(["--proto", "=http,https", "--", address]);
        let code = self.program(&call.key, &mut command, "")?;
        let says = format!("{address} answered with {code}");
        if code.starts_with(['2', '3']) {
            Ok(says)
        } else {
            Err(says)
        }
    }

    fn test(&self, call: &Call) -> Result<String, String> {
        let image = text(&call.card, "image");
        if !is_name(image) {
            return Err(format!("\"{image}\" is not a name of an image"));
        }
        let mut command = self.start("docker");
        // --init passes on the signal that stops it
        command.args([
            "run",
            "--rm",
            "--init",
            image,
            "sh",
            "-c",
            text(&call.card, "command"),
        ]);
        self.program(&call.key, &mut command, "")
    }

    fn snapshot(&self, call: &Call) -> Result<String, String> {
        let dataset = call.card.runs_on.as_str();
        if !is_name(dataset) {
            return Err(format!("\"{dataset}\" is not a name of a ZFS dataset"));
        }
        let name = format!("{dataset}@workflow-{}", call.key);
        self.program(&call.key, self.start("zfs").args(["snapshot", &name]), "")?;
        Ok(format!("Restore point {name}"))
    }

    fn restart(&self, call: &Call) -> Result<String, String> {
        let name = call.card.runs_on.as_str();
        let mut command = match self.target(name)? {
            Target::Container => {
                let mut command = self.start("docker");
                command.args(["restart", name]);
                command
            }
            Target::Service => {
                let mut command = self.start("systemctl");
                command.args(["restart", "--no-ask-password", name]);
                command.env("LC_ALL", "C.UTF-8");
                command
            }
            Target::OwnService => {
                let mut command = self.start("systemctl");
                command.args(["--user", "restart", name]);
                command
            }
        };
        self.program(&call.key, &mut command, "")
            .map_err(|why| not_allowed(name, why))?;
        Ok(format!("{name} was restarted"))
    }

    /// Only Compose knows how a container was made, so only its containers can be made again.
    fn update(&self, call: &Call) -> Result<String, String> {
        let name = call.card.runs_on.as_str();
        if !matches!(self.target(name)?, Target::Container) {
            return Err(format!("{name} is not a container"));
        }
        let label = |label: &str| {
            let format = format!("{{{{index .Config.Labels \"com.docker.compose.{label}\"}}}}");
            let found = self.ask("docker", &["container", "inspect", "-f", &format, name]);
            found.filter(|text| !text.is_empty() && text != "<no value>")
        };
        let parts = (
            label("project"),
            label("service"),
            label("project.config_files"),
        );
        let (Some(project), Some(service), Some(files)) = parts else {
            return Err(format!(
                "{name} was not made with Docker Compose, so it cannot be recreated"
            ));
        };
        let compose = |last: &[&str]| {
            let mut command = self.start("docker");
            command.args(["compose", "-p", &project]);
            if let Some(folder) = label("project.working_dir") {
                command.args(["--project-directory", &folder]);
            }
            for file in files.split(',') {
                command.args(["-f", file]);
            }
            command.args(last).arg(&service);
            command
        };
        let pulled = self.program(&call.key, &mut compose(&["pull"]), "")?;
        let made = self.program(&call.key, &mut compose(&["up", "-d", "--no-deps"]), "")?;
        Ok(format!("{pulled}{made}{name} was updated"))
    }

    fn command(&self, call: &Call) -> Result<String, String> {
        let mut command = self.start("sh");
        command.args(["-c", text(&call.card, "command")]);
        self.program(&call.key, &mut command, &call.input)
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.home.join(name.strip_prefix("~/").unwrap_or(name))
    }

    /// Text files of a folder, one below the other, for the AI steps after it.
    fn index(&self, call: &Call) -> Result<String, String> {
        const ENDINGS: [&str; 8] = ["md", "txt", "yaml", "yml", "conf", "ini", "toml", "json"];
        let folder = self.folder(text(&call.card, "folder"));
        let mut open = vec![(folder.clone(), 0)];
        let mut files = Vec::new();
        while let Some((folder, depth)) = open.pop() {
            let entries = std::fs::read_dir(&folder);
            let entries = entries.map_err(|error| format!("{}: {error}", folder.display()))?;
            for entry in entries.flatten() {
                let path = entry.path();
                let hidden = entry.file_name().to_string_lossy().starts_with('.');
                // Links are not followed, so this always ends
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() && !hidden && depth < 8 => {
                        open.push((path, depth + 1))
                    }
                    Ok(kind) if kind.is_file() && !hidden => {
                        let ending = path.extension().and_then(|ending| ending.to_str());
                        if ending.is_some_and(|ending| ENDINGS.contains(&ending)) {
                            files.push(path);
                        }
                    }
                    _ => {}
                }
            }
        }
        files.sort();
        let mut made = String::new();
        let mut count = 0;
        for file in &files {
            let Ok(text) = std::fs::read_to_string(file) else {
                continue;
            };
            if made.len() + text.len() > LONGEST_OUTPUT {
                continue;
            }
            let name = file.strip_prefix(&folder).unwrap_or(file);
            made += &format!("# {}\n{}\n\n", name.display(), text.trim_end());
            count += 1;
        }
        match (count, files.len()) {
            (0, _) => Err(format!("there are no text files in {}", folder.display())),
            (some, all) if some < all => Ok(format!("{made}({some} of {all} files fit)")),
            _ => Ok(made),
        }
    }

    fn ai(&self, call: &Call) -> Outcome {
        let card = &call.card;
        let mut request = json!({
            "kind": card.kind,
            "prompt": format!("{}\n{}", card.title(), card.description).trim(),
            "input": call.input,
            "model": card.model,
            // Only a card that changes files may, and only in its own folder
            "read_only": !card.changes_server(),
            "token_budget": card.limit(TOKEN_BUDGET),
            "time_limit": card.limit(TIME_LIMIT).map(|minutes| minutes * 60),
        });
        if !text(card, "folder").is_empty() {
            request["folder"] = json!(self.folder(text(card, "folder")));
        }
        // The Agents plugin keeps answers by id for good. Runs are numbered from 1 again if their
        // database is lost, so the id also says what was asked.
        request["id"] = json!(format!("{}-{}", call.key, version(&request.to_string())));
        self.other_plugin(&call.key, &self.agents, "Agents", &request)
    }

    /// Renders with the Blender plugin, which has its own queue. If the step is stopped, the
    /// plugin cancels the render by itself.
    fn render(&self, call: &Call) -> Outcome {
        let card = &call.card;
        let mut options = card.settings.clone();
        options.retain(|name, _| ["engine", "samples", "size"].contains(&name.as_str()));
        let mut request = json!({ "project": text(card, "project"), "options": options });
        if !text(card, "frames").is_empty() {
            request["frames"] = json!(text(card, "frames"));
        }
        request["id"] = json!(format!("{}-{}", call.key, version(&request.to_string())));
        self.other_plugin(&call.key, &self.blender, "Blender", &request)
    }

    /// Lets the program of another plugin do a step: one line of JSON in, one line out.
    fn other_plugin(&self, key: &str, program: &Path, name: &str, request: &Value) -> Outcome {
        #[derive(Deserialize)]
        struct Answer {
            status: String,
            #[serde(default)]
            text: Option<String>,
            #[serde(default)]
            error: Option<String>,
        }
        let mut command = self.start(program);
        let output = self.program(key, command.arg("step"), &(request.to_string() + "\n"));
        // Other lines may be warnings; the answer is the last one
        let line = output
            .as_ref()
            .unwrap_or_else(|error| error)
            .lines()
            .last()
            .unwrap_or_default();
        match serde_json::from_str::<Answer>(line) {
            Ok(answer) if answer.status == "done" => Outcome::Done(answer.text.unwrap_or_default()),
            Ok(answer) if answer.status == "unknown" => Outcome::Unknown,
            Ok(answer) => Outcome::Failed(answer.error.unwrap_or(answer.status)),
            Err(_) => Outcome::Failed(
                output
                    .err()
                    .unwrap_or(format!("the {name} plugin gave no answer")),
            ),
        }
    }
}

impl Steps for Server {
    fn missing(&self, card: &CardType) -> Option<String> {
        let needs = |program: &str, name: &str| {
            (!self.on_path(program)).then(|| format!("{name} is not installed on this server"))
        };
        match card.name {
            "embed" => {
                Some("this needs a local model that can do it, which cannot be added yet".into())
            }
            _ if card.kind == Kind::Ai && !self.agents.is_file() => {
                Some("this needs the Agents plugin".into())
            }
            "render" if !self.blender.is_file() => Some("this needs the Blender plugin".into()),
            "hook" => Some("the dashboard cannot pass on calls from other services yet".into()),
            "chat" => Some("workflows cannot be reached from a chat yet".into()),
            "test" | "update" => needs("docker", "Docker"),
            "snapshot" => needs("zfs", "ZFS"),
            "check" => needs("curl", "curl"),
            _ => None,
        }
    }

    fn run(&self, call: &Call) -> Outcome {
        if let Some(why) = self.missing(call.card.card_type()) {
            return Outcome::Failed(why);
        }
        let result = match call.card.kind.as_str() {
            _ if call.card.is(Kind::Ai) => return self.ai(call),
            "render" => return self.render(call),
            "logs" => self.logs(call),
            "index" => self.index(call),
            "check" => self.check(call),
            "test" => self.test(call),
            "snapshot" => self.snapshot(call),
            "update" => self.update(call),
            "restart" => self.restart(call),
            "command" => self.command(call),
            other => Err(format!("there is no step called {other}")),
        };
        match result {
            Ok(text) => Outcome::Done(text),
            Err(problem) => Outcome::Failed(problem),
        }
    }

    fn stop(&self, key: &str) {
        let find = || self.running.lock().unwrap().get(key).copied();
        let Some(group) = find() else {
            return;
        };
        let _ = killpg(Pid::from_raw(group), Signal::SIGTERM);
        for _ in 0..50 {
            std::thread::sleep(TIME_TO_END / 50);
            if find() != Some(group) {
                return;
            }
        }
        let _ = killpg(Pid::from_raw(group), Signal::SIGKILL);
    }

    fn health(&self, name: &str) -> Option<Health> {
        let state = match self.target(name).ok()? {
            Target::Container => {
                let format =
                    "{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{end}}";
                self.ask("docker", &["container", "inspect", "-f", format, name])?
            }
            other => {
                let own: &[&str] = if matches!(other, Target::Service) {
                    &[]
                } else {
                    &["--user"]
                };
                let args = [own, &["show", "-p", "ActiveState", "--value", name]].concat();
                self.ask("systemctl", &args)?
            }
        };
        Some(health_of(&state))
    }
}

/// The state of a container and its health check, or of a service, in one word or two.
fn health_of(state: &str) -> Health {
    match state.split_once(' ').unwrap_or((state, "")) {
        // A stopped container still has the last word of its health check
        ("running", "unhealthy") => Health::Unhealthy,
        ("running" | "active" | "reloading" | "activating", _) => Health::Fine,
        _ => Health::Stopped,
    }
}

#[cfg(test)]
mod tests {
    use crate::cards::READ_ONLY;
    use std::{fs, sync::Arc, time::Instant};

    use super::*;
    use crate::{cards::card_type, testing::temp_dir};

    fn call(kind: &str, settings: Value) -> Call {
        let card = json!({ "id": "a", "type": kind, "name": "A", "settings": settings });
        Call {
            key: "1-a-1".into(),
            card: serde_json::from_value(card).unwrap(),
            input: "the input".into(),
        }
    }

    fn command(text: &str) -> Call {
        call("command", json!({ "command": text }))
    }

    #[test]
    fn a_command_gets_the_input_and_gives_its_output() {
        let home = temp_dir();
        let server = Server::new(&home);
        let run = |text: &str| server.run(&command(text));
        assert_eq!(
            run("cat; echo; echo problem >&2"),
            Outcome::Done("the input\nproblem\n".into())
        );
        assert_eq!(run("pwd"), Outcome::Done(format!("{}\n", home.display())));
        assert_eq!(
            run("echo no; exit 3"),
            Outcome::Failed("sh ended with code 3\nno".into())
        );
        assert_eq!(run("kill -9 $$"), Outcome::Failed("sh was stopped".into()));
        let Outcome::Done(text) = run("yes | head -c 2000000; echo end") else {
            panic!()
        };
        assert!(text.starts_with("(the start is cut off)") && text.ends_with("end\n"));
        assert!(text.len() < LONGEST_OUTPUT + 100);
        assert!(server.running.lock().unwrap().is_empty());
    }

    #[test]
    fn a_step_can_be_stopped_with_all_it_started() {
        let server = Arc::new(Server::new(&temp_dir()));
        let begin = Instant::now();
        let other = server.clone();
        let step = std::thread::spawn(move || other.run(&command("sleep 60 & sleep 60; echo x")));
        while server.running.lock().unwrap().is_empty() {
            assert!(begin.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        }
        server.stop("another");
        server.stop("1-a-1");
        assert_eq!(
            step.join().unwrap(),
            Outcome::Failed("sh was stopped".into())
        );
        assert!(begin.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn an_index_holds_the_text_files() {
        let home = temp_dir();
        fs::create_dir_all(home.join("notes/deep")).unwrap();
        for (name, text) in [
            ("b.md", "two\n"),
            ("deep/a.txt", "one"),
            (".c.md", "x"),
            ("d.png", "x"),
        ] {
            fs::write(home.join("notes").join(name), text).unwrap();
        }
        let server = Server::new(&home);
        let expected = "# b.md\ntwo\n\n# deep/a.txt\none\n\n";
        for folder in ["notes", "~/notes", home.join("notes").to_str().unwrap()] {
            let outcome = server.run(&call("index", json!({ "folder": folder })));
            assert_eq!(outcome, Outcome::Done(expected.into()));
        }
        fs::write(home.join("notes/z.md"), "z".repeat(LONGEST_OUTPUT)).unwrap();
        let outcome = server.run(&call("index", json!({ "folder": "notes" })));
        assert_eq!(
            outcome,
            Outcome::Done(format!("{expected}(2 of 3 files fit)"))
        );
        for folder in ["nothing", "notes/deep/a.txt"] {
            let outcome = server.run(&call("index", json!({ "folder": folder })));
            assert!(matches!(outcome, Outcome::Failed(_)));
        }
    }

    #[test]
    fn renders_ask_the_blender_plugin() {
        let home = temp_dir();
        let mut server = Server::new(&home);
        server.blender = home.join("blender");
        let mut render = call("render", json!({ "project": "robot", "frames": " 1-48 " }));
        assert_eq!(
            server.run(&render),
            Outcome::Failed("this needs the Blender plugin".into())
        );
        // A shell in place of the program runs the file "step", which keeps what it was asked
        server.blender = "/bin/sh".into();
        let done = "cat > asked; echo '{\"status\":\"done\",\"text\":\"48 pictures\"}'";
        fs::write(home.join("step"), done).unwrap();
        let asked = |call: &Call| -> Value {
            assert_eq!(server.run(call), Outcome::Done("48 pictures".into()));
            serde_json::from_str(&fs::read_to_string(home.join("asked")).unwrap()).unwrap()
        };
        let first = asked(&render);
        assert_eq!(
            (&first["project"], &first["frames"], &first["options"]),
            (&json!("robot"), &json!("1-48"), &json!({}))
        );
        assert!(first["id"].as_str().unwrap().starts_with("1-a-1-"));
        assert_eq!(first, asked(&render));

        render.card.settings.insert("samples".into(), json!(8));
        render.card.settings.remove("frames");
        let second = asked(&render);
        assert_ne!(first["id"], second["id"]);
        assert_eq!(second["options"], json!({ "samples": 8 }));
        assert_eq!(second["frames"], Value::Null);

        fs::write(home.join("step"), "true").unwrap();
        assert_eq!(
            server.run(&render),
            Outcome::Failed("the Blender plugin gave no answer".into())
        );
    }

    #[test]
    fn ai_steps_ask_the_agents_plugin() {
        let home = temp_dir();
        let mut server = Server::new(&home);
        server.agents = home.join("agents");
        let ai = call("summary", json!({}));
        assert_eq!(
            server.run(&ai),
            Outcome::Failed("this needs the Agents plugin".into())
        );
        // A shell in place of the program runs the file "step" in the home folder
        server.agents = "/bin/sh".into();
        let answer = |script: &str| {
            fs::write(home.join("step"), script).unwrap();
            server.run(&ai)
        };
        assert_eq!(
            answer("echo warn; echo '{\"status\":\"done\",\"text\":\"short\"}'"),
            Outcome::Done("short".into())
        );
        assert_eq!(answer("echo '{\"status\":\"unknown\"}'"), Outcome::Unknown);
        let failed = answer("echo '{\"status\":\"failed\",\"error\":\"no key\"}'; exit 1");
        assert_eq!(failed, Outcome::Failed("no key".into()));
        assert!(matches!(answer("exit 4"), Outcome::Failed(why) if why.contains("code 4")));
        assert_eq!(
            answer("true"),
            Outcome::Failed("the Agents plugin gave no answer".into())
        );
        // What it was asked
        let echo = "read -r line && printf '{\"status\":\"done\",\"text\":%s}' \"$(printf %s \"$line\" | sed 's/\\\\/\\\\\\\\/g; s/\"/\\\\\"/g; s/^/\"/; s/$/\"/')\"";
        fs::write(home.join("step"), echo).unwrap();
        let asked = |call: &Call| -> Value {
            let Outcome::Done(asked) = server.run(call) else {
                panic!()
            };
            serde_json::from_str(&asked).unwrap()
        };
        let first = asked(&ai);
        let id = first["id"].as_str().unwrap();
        assert!(id.starts_with("1-a-1-"), "{id}");
        assert!(id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        assert_eq!(first, asked(&ai));
        assert_eq!(
            (&first["kind"], &first["prompt"], &first["input"]),
            (&json!("summary"), &json!("A"), &json!("the input"))
        );
        assert_eq!(first["read_only"], true);
        assert_eq!(
            (&first["model"], &first["folder"]),
            (&json!(""), &Value::Null)
        );
        assert_eq!(first["time_limit"], Value::Null);
        assert_eq!(first["token_budget"], Value::Null);

        let mut code = call(
            "code",
            json!({ "folder": "~/site", "minutes": 2, "tokens": 900 }),
        );
        code.card.controls = vec![TIME_LIMIT.into(), TOKEN_BUDGET.into()];
        let writes = asked(&code);
        assert_ne!(writes["id"], first["id"]);
        assert_eq!(writes["read_only"], false);
        assert_eq!(writes["folder"], json!(home.join("site")));
        assert_eq!(writes["time_limit"], 120);
        assert_eq!(writes["token_budget"], 900);
        code.card.controls = vec![READ_ONLY.into()];
        assert_eq!(asked(&code)["read_only"], true);
    }

    #[test]
    fn a_stopped_container_is_not_only_unhealthy() {
        for (state, health) in [
            ("running unhealthy", Health::Unhealthy),
            ("running healthy", Health::Fine),
            ("running starting", Health::Fine),
            ("running", Health::Fine),
            ("active", Health::Fine),
            ("reloading", Health::Fine),
            ("activating", Health::Fine),
            ("exited unhealthy", Health::Stopped),
            ("exited", Health::Stopped),
            ("failed", Health::Stopped),
            ("inactive", Health::Stopped),
        ] {
            assert_eq!(health_of(state), health, "{state}");
        }
    }

    #[test]
    fn what_a_person_may_not_do_is_explained() {
        let hint = "Hint: You are currently not seeing messages from other users and the system.\n";
        let nothing = "-- No entries --\n";
        assert!(
            seen("web", format!("{hint}{nothing}"))
                .unwrap_err()
                .contains("may not read the log of web")
        );
        assert_eq!(seen("web", nothing.into()).unwrap(), nothing);
        assert!(seen("web", format!("{hint}a line\n")).is_ok());
        let refused = "Failed to restart web.service: Interactive authentication required.";
        assert!(not_allowed("web", refused.into()).contains("may not restart web"));
        assert_eq!(not_allowed("web", "it broke".into()), "it broke");
    }

    /// A server with stand-ins for these programs. They write down how they were called.
    fn with_programs(programs: &[(&str, &str)]) -> (Server, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let home = temp_dir();
        let bin = home.join("bin");
        fs::create_dir(&bin).unwrap();
        let log = home.join("log");
        for (name, script) in programs {
            let text = format!(
                "#!/bin/sh\necho \"{name} $*\" >> '{}'\n{script}\n",
                log.display()
            );
            fs::write(bin.join(name), text).unwrap();
            fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut server = Server::new(&home);
        server.path = format!("{}:/usr/bin:/bin", bin.display()).into();
        (server, log)
    }

    /// What was called to change something, without the questions before it.
    fn called(log: &Path) -> Vec<String> {
        let text = fs::read_to_string(log).unwrap_or_default();
        let asks = |line: &str| line.contains(" inspect ") || line.contains(" show ");
        let lines = text.lines().filter(|line| !asks(line)).map(String::from);
        let lines = lines.collect();
        let _ = fs::remove_file(log);
        lines
    }

    const DOCKER: &str = r#"case "$*" in
  *other*) exit 1 ;;
  *working_dir*) echo /srv/web ;;
  *config_files*) echo /srv/web/a.yaml,/srv/web/b.yaml ;;
  *compose.project*plain*) echo "<no value>" ;;
  *compose.project*) echo site ;;
  *compose.service*) echo front ;;
  *State*) echo "running healthy" ;;
  *) echo "did it" ;;
esac"#;

    #[test]
    fn containers_get_exactly_these_commands() {
        let (server, log) = with_programs(&[("docker", DOCKER), ("systemctl", "exit 1")]);
        let run = |kind: &str, on: &str, settings: Value| {
            let mut call = call(kind, settings);
            call.card.runs_on = on.into();
            let outcome = server.run(&call);
            (outcome, called(&log))
        };
        let (outcome, calls) = run("restart", "web", json!({}));
        assert_eq!(outcome, Outcome::Done("web was restarted".into()));
        assert_eq!(calls, ["docker restart web"]);

        let (outcome, calls) = run("logs", "web", json!({ "lines": 7 }));
        assert_eq!(outcome, Outcome::Done("did it\n".into()));
        assert_eq!(calls, ["docker logs --timestamps --tail 7 web"]);

        let (outcome, calls) = run("update", "web", json!({}));
        assert_eq!(
            outcome,
            Outcome::Done("did it\ndid it\nweb was updated".into())
        );
        let files = "-f /srv/web/a.yaml -f /srv/web/b.yaml";
        let compose = format!("docker compose -p site --project-directory /srv/web {files}");
        assert_eq!(
            calls,
            [
                format!("{compose} pull front"),
                format!("{compose} up -d --no-deps front")
            ]
        );
        let (outcome, calls) = run("update", "plain", json!({}));
        assert!(matches!(outcome, Outcome::Failed(why) if why.contains("not made with")));
        assert!(calls.is_empty());

        let (outcome, calls) = run("restart", "other", json!({}));
        assert!(matches!(outcome, Outcome::Failed(why) if why.contains("no container or service")));
        assert!(calls.is_empty());

        let settings = json!({ "image": "node:22", "command": "npm test" });
        let (outcome, calls) = run("test", "", settings);
        assert_eq!(outcome, Outcome::Done("did it\n".into()));
        assert_eq!(calls, ["docker run --rm --init node:22 sh -c npm test"]);
        let (outcome, calls) = run("test", "", json!({ "image": "-v/:/x", "command": "ls" }));
        assert!(matches!(outcome, Outcome::Failed(why) if why.contains("not a name")));
        assert!(calls.is_empty());
        assert_eq!(server.health("web"), Some(Health::Fine));
    }

    #[test]
    fn services_and_snapshots_get_exactly_these_commands() {
        // "mine" is a service of the person, the others belong to the server
        let systemctl = r#"case "$*" in
  "--user show"*LoadState*mine) echo loaded ;;
  *LoadState*mine) echo not-found ;;
  *LoadState*) echo loaded ;;
  "--user show"*ActiveState*) echo active ;;
  *ActiveState*) echo failed ;;
esac"#;
        let (server, log) = with_programs(&[
            ("docker", "exit 1"),
            ("systemctl", systemctl),
            ("journalctl", "echo a line"),
            ("zfs", ""),
        ]);
        let run = |kind: &str, on: &str| {
            let mut call = call(kind, json!({}));
            call.card.runs_on = on.into();
            assert!(matches!(server.run(&call), Outcome::Done(_)), "{kind} {on}");
            called(&log).join("; ")
        };
        assert_eq!(
            run("restart", "web"),
            "systemctl restart --no-ask-password web"
        );
        assert_eq!(run("restart", "mine"), "systemctl --user restart mine");
        let journal = "journalctl --no-pager -o short-iso -n 200";
        assert_eq!(run("logs", "web"), format!("{journal} --unit web"));
        assert_eq!(run("logs", "mine"), format!("{journal} --user-unit mine"));
        assert_eq!(
            run("snapshot", "tank/a"),
            "zfs snapshot tank/a@workflow-1-a-1"
        );
        assert_eq!(server.health("web"), Some(Health::Stopped));
        assert_eq!(server.health("mine"), Some(Health::Fine));
        let mut call = call("snapshot", json!({}));
        call.card.runs_on = "-r tank".into();
        assert!(matches!(server.run(&call), Outcome::Failed(_)));
        assert!(called(&log).is_empty());
    }

    #[test]
    fn a_program_that_is_missing_is_named() {
        let (mut server, _) = with_programs(&[]);
        server.path = "/no/such/folder".into();
        let failed = server.check(&call("check", json!({ "address": "http://localhost/" })));
        assert_eq!(failed.unwrap_err(), "curl is not installed");
    }

    #[test]
    fn names_cannot_be_options() {
        for name in ["web", "web@1.service", "tank/data", "ghcr.io/a/b:1.2"] {
            assert!(is_name(name), "{name}");
        }
        for name in ["", "-f", "a b", "a;b", "$(a)", "../a"] {
            assert!(!is_name(name), "{name}");
        }
        let server = Server::new(&temp_dir());
        for kind in ["logs", "restart"] {
            let mut call = call(kind, json!({}));
            call.card.runs_on = "--all".into();
            assert!(
                matches!(server.run(&call), Outcome::Failed(why) if why.contains("not a name"))
            );
        }
        assert_eq!(server.health("--all"), None);
    }

    #[test]
    fn health_checks_need_a_web_address() {
        let server = Server::new(&temp_dir());
        for address in ["file:///etc/passwd", "-o/tmp/x", "web"] {
            let check = server.check(&call("check", json!({ "address": address })));
            assert!(check.unwrap_err().contains("must start with"));
        }
    }

    #[test]
    fn what_does_not_work_yet_says_so() {
        let mut server = Server::new(&temp_dir());
        server.agents = "/no/such/program".into();
        let missing = |server: &Server, name: &str| server.missing(card_type(name).unwrap());
        for name in ["render", "hook", "chat", "embed", "plan"] {
            assert!(missing(&server, name).is_some(), "{name}");
        }
        for name in [
            "ask", "approve", "command", "index", "sched", "text", "logs",
        ] {
            assert_eq!(missing(&server, name), None);
        }
        server.agents = "/bin/sh".into();
        assert_eq!(missing(&server, "plan"), None);
        assert!(server.on_path("sh") && !server.on_path("no-such-program"));
    }
}
