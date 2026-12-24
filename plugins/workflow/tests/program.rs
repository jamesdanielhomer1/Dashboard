//! The program as systemd starts it, and the web files as the dashboard serves them.

use std::{
    io::{BufRead, BufReader, Write},
    os::{
        fd::OwnedFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
};

use mainlib::plugins::manifest::Manifest;
use serde_json::{Value, json};

struct Program {
    home: PathBuf,
    child: Child,
}

impl Program {
    fn start(name: &str) -> Self {
        let name = format!("mainlib-workflow-{name}-{}", std::process::id());
        let home = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir(&home).unwrap();
        let listener = UnixListener::bind(home.join("socket")).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_mainlib-workflow"))
            .env("HOME", &home)
            .stdin(Stdio::from(OwnedFd::from(listener)))
            .spawn()
            .unwrap();
        Self { home, child }
    }

    fn send(&self, request: &Value) -> BufReader<UnixStream> {
        let mut stream = UnixStream::connect(self.home.join("socket")).unwrap();
        let by = json!({ "kind": "person", "name": "alex" });
        writeln!(
            stream,
            "{}",
            json!({ "user": "alex", "by": by, "request": request })
        )
        .unwrap();
        BufReader::new(stream)
    }

    fn ask(&self, request: &Value) -> Value {
        next(&mut self.send(request))
    }
}

fn next(lines: &mut impl BufRead) -> Value {
    loop {
        let mut line = String::new();
        assert!(lines.read_line(&mut line).unwrap() > 0, "the answer ended");
        // Empty lines only say that the program is still there
        if !line.trim().is_empty() {
            return serde_json::from_str(&line).unwrap();
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

#[test]
fn a_command_runs_and_tells_the_page() {
    let program = Program::start("runs");
    let mut events = program.send(&json!({ "events": { "since": 0 } }));
    assert_eq!(next(&mut events)["type"], "again");
    let text =
        "name: Hello\ncards:\n  - {id: a, type: command, settings: {command: echo $((40 + 2))}}\n";
    let made = program.ask(&json!({ "do": "create", "text": text }));
    assert_eq!(made["ok"], true, "{made}");
    let file = program.home.join(".config/mainlib/workflows/hello.yaml");
    assert_eq!(std::fs::read_to_string(file).unwrap(), text);
    let event = next(&mut events);
    assert_eq!(
        (&event["type"], &event["data"]["id"]),
        (&json!("file"), &json!("hello"))
    );

    let run = program.ask(&json!({ "do": "run", "id": "hello", "version": made["version"] }));
    assert_eq!(run["ok"], true, "{run}");
    while next(&mut events)["data"]["state"] != "done" {}
    let status = program.ask(&json!({ "status": { "run": run["run"]["id"] } }));
    assert_eq!(
        status["run"]["steps"]["a"]["result"]
            .as_str()
            .unwrap()
            .trim(),
        "42"
    );
}

fn by_hand(arguments: &[&str]) -> Output {
    let program = env!("CARGO_BIN_EXE_mainlib-workflow");
    Command::new(program).args(arguments).output().unwrap()
}

#[test]
fn files_can_be_checked_by_hand() {
    let file = std::env::temp_dir().join(format!("workflow-check-{}.yaml", std::process::id()));
    let path = file.to_str().unwrap();
    std::fs::write(&file, "name: A\ncards: [{type: ask}]\n").unwrap();
    let good = by_hand(&["check", path]);
    assert!(good.status.success());
    assert!(String::from_utf8_lossy(&good.stdout).contains("is right. Cards: 1"));
    std::fs::write(&file, "name: A\ncards: 5\n").unwrap();
    let bad = by_hand(&["check", path]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("Line 2"));
    std::fs::remove_file(file).unwrap();
    let schema: Value = serde_json::from_slice(&by_hand(&["schema"]).stdout).unwrap();
    assert!(schema["properties"]["cards"].is_object());
    assert!(!by_hand(&["fly"]).status.success());
}

fn folder() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn the_dashboard_accepts_plugin_yaml() {
    let text = std::fs::read_to_string(folder().join("plugin.yaml")).unwrap();
    let manifest = Manifest::parse(&text).unwrap();
    assert_eq!(manifest.program.as_deref(), Some("mainlib-workflow"));
    assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
    assert!(folder().join("web").join(&manifest.page).is_file());
}

/// The tests of the page's own rules. scripts/check.sh only looks for them in the top web folder.
#[test]
fn the_page_passes_its_tests() {
    let tests = folder().join("tests/model.test.js");
    let done = Command::new("node")
        .arg("--test")
        .arg(tests)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stdout)
    );
}
