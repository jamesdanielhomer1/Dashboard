//! The program as systemd starts it and as agents call it, and what the dashboard makes of
//! plugin.yaml. No Blender is needed: what jobs do is tested in src/whole_tests.rs.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::{
        fd::OwnedFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::Duration,
};

use mainlib::plugins::manifest::Manifest;
use serde_json::{Value, json};

struct Program {
    home: PathBuf,
    child: Child,
}

impl Program {
    fn start(name: &str) -> Self {
        let name = format!("mainlib-blender-{name}-{}", std::process::id());
        let home = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join("work")).unwrap();
        let listener = UnixListener::bind(home.join("socket")).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_mainlib-blender"))
            .env("HOME", &home)
            .env("STATE_DIRECTORY", home.join("work"))
            .env("MAINLIB_BLENDER_JOBS", home.join("job"))
            .stdin(Stdio::from(OwnedFd::from(listener)))
            .spawn()
            .unwrap();
        Self { home, child }
    }

    fn ask(&self, request: &Value) -> Value {
        let mut stream = UnixStream::connect(self.home.join("socket")).unwrap();
        let by = json!({ "kind": "person", "name": "alex" });
        let line = json!({ "user": "alex", "by": by, "request": request });
        writeln!(stream, "{line}").unwrap();
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).unwrap();
        serde_json::from_str(&answer).unwrap()
    }

    fn by_hand(&self, arguments: &[&str]) -> Output {
        by_hand(&self.home, arguments)
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn by_hand(home: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mainlib-blender"))
        .args(arguments)
        .env("HOME", home)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn the_page_and_agents_reach_the_same_program() {
    let program = Program::start("reach");
    let state = program.ask(&json!({ "get": "all" }));
    assert_eq!(state["ok"], true, "{state}");
    assert_eq!(state["projects"], json!([]), "nothing is made up");
    assert!(program.home.join("blender").is_symlink());

    let agents = program
        .home
        .join(".local/state/mainlib/blender/agents.sock");
    for _ in 0..100 {
        if agents.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let help = program.by_hand(&["do", "help"]);
    assert!(help.status.success(), "{help:?}");
    let help: Value = serde_json::from_slice(&help.stdout).unwrap();
    assert!(!help["commands"].as_array().unwrap().is_empty(), "{help}");
    let wrong = program.by_hand(&["do", "fly", "--as", "robot"]);
    assert!(!wrong.status.success(), "{wrong:?}");
}

#[test]
fn without_the_program_a_command_says_so() {
    let name = format!("mainlib-blender-alone-{}", std::process::id());
    let home = std::env::temp_dir().join(name);
    fs::create_dir_all(&home).unwrap();
    let said = by_hand(&home, &["do", "help"]);
    assert!(!said.status.success());
    let words = [said.stdout, said.stderr].concat();
    assert!(!words.is_empty(), "it failed without a word");
    let help = by_hand(&home, &["what"]);
    fs::remove_dir_all(&home).unwrap();
    assert!(String::from_utf8_lossy(&help.stdout).contains("start with: help"));
}

#[test]
fn the_dashboard_accepts_plugin_yaml() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = fs::read_to_string(folder.join("plugin.yaml")).unwrap();
    let manifest = Manifest::parse(&text).unwrap();
    assert_eq!(manifest.program.as_deref(), Some("mainlib-blender"));
    assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(manifest.jobs, 2, "one for renders and one for short work");
    assert!(folder.join("web").join(&manifest.page).is_file());
}
