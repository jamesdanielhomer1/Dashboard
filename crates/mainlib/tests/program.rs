//! The program itself, run the way systemd and the installer run it.

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::{
        fd::OwnedFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::Duration,
};

/// A folder for one test, removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("mainlib-program-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn settings(&self, listen: &str) {
        let text = format!("version: 1\nlisten: ['{listen}']\nallowed_users: [alex]\n");
        fs::write(self.0.join("config.yaml"), text).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn program(dir: &Path, role: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mainlib"));
    command.args(role);
    for (option, value) in [
        ("--config", "config.yaml"),
        ("--data", ""),
        ("--tls", ""),
        ("--socket", "helper.sock"),
    ] {
        command.arg(option).arg(dir.join(value));
    }
    command
}

fn run(dir: &Path, role: &[&str]) -> Output {
    program(dir, role).stdin(Stdio::null()).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_string()
}

#[test]
fn the_installer_can_check_settings_and_make_a_certificate() {
    let dir = Folder::new("commands");
    assert!(!run(&dir.0, &["check-config"]).status.success());
    dir.settings("192.0.2.1:8443");
    assert!(run(&dir.0, &["check-config"]).status.success());
    assert_eq!(text(&run(&dir.0, &["addresses"]).stdout), "192.0.2.1:8443");
    assert!(
        run(&dir.0, &["make-cert", "box", "192.0.2.1"])
            .status
            .success()
    );
    assert_eq!(text(&run(&dir.0, &["fingerprint"]).stdout).len(), 95);
    assert!(text(&run(&dir.0, &["version"]).stdout).starts_with("mainlib "));
    for wrong in [&["dance"][..], &["version", "--dance"]] {
        let out = run(&dir.0, wrong);
        assert!(!out.status.success());
        assert!(text(&out.stderr).contains("dance"));
    }
}

#[test]
fn the_helper_answers_only_root_and_its_own_service() {
    let dir = Folder::new("helper");
    dir.settings("127.0.0.1:8443");
    let (mut ours, theirs) = UnixStream::pair().unwrap();
    ours.write_all(b"{\"request\":\"keep_settings\"}\n")
        .unwrap();
    let out = program(&dir.0, &["helper"])
        .stdin(OwnedFd::from(theirs))
        .output()
        .unwrap();
    let is_root = Command::new("id").arg("-u").output().unwrap().stdout == b"0\n";
    if is_root {
        assert_eq!(text(&out.stdout), "{\"answer\":\"kept\"}");
        assert!(dir.0.join("config.last-good.yaml").exists());
    } else {
        assert!(!out.status.success());
        assert!(text(&out.stderr).contains("refused a request"));
    }
    assert!(!run(&dir.0, &["helper"]).status.success(), "not a socket");
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_web_service_opens_its_address_as_soon_as_it_is_free() {
    let dir = Folder::new("web");
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap();
    dir.settings(&address.to_string());
    assert!(run(&dir.0, &["make-cert", "localhost"]).status.success());
    let mut command = program(&dir.0, &["web"]);
    let mut web = Running(command.stderr(Stdio::piped()).spawn().unwrap());
    thread::sleep(Duration::from_millis(500));
    drop(taken);
    let answered = (0..100).any(|_| {
        thread::sleep(Duration::from_millis(100));
        TcpStream::connect(address).is_ok()
    });
    assert!(answered, "it never opened {address}");
    web.0.kill().unwrap();
    let mut said = String::new();
    let mut stderr = web.0.stderr.take().unwrap();
    stderr.read_to_string(&mut said).unwrap();
    assert!(said.contains("trying again"), "{said}");
}

#[test]
fn the_session_process_answers_until_it_is_stopped() {
    let dir = Folder::new("session");
    let socket = dir.0.join("me.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let mut command = program(&dir.0, &["session"]);
    let mut session = Running(command.stdin(OwnedFd::from(listener)).spawn().unwrap());
    let ask = |line: &str| {
        let mut stream = UnixStream::connect(&socket).unwrap();
        stream.write_all(line.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    };
    // Only requests that leave the files of whoever runs this test alone.
    let check = r#"{"request":"check","kind":"themes","text":"name: Sea"}"#;
    for _ in 0..2 {
        assert_eq!(ask(&format!("{check}\n")), r#"{"Ok":{"name":"Sea"}}"#);
        assert!(ask("nonsense\n").contains("could not read the request"));
    }
    assert!(session.0.try_wait().unwrap().is_none(), "it ended early");
}

/// Runs the command line tool against a stand-in for the web service.
fn tool(dir: &Path, role: &[&str], key: Option<&str>, input: &str) -> (Output, Vec<String>) {
    let socket = dir.join("commands.sock");
    let _ = fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let hears = heard.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let ok = !line.contains("bad");
            hears.lock().unwrap().push(line.trim().to_string());
            write!(stream, "{{\"ok\":{ok},\"said\":\"hi\"}}").unwrap();
        }
    });
    let mut command = program(dir, role);
    command.arg("--commands").arg(&socket);
    command.env_remove("MAINLIB_KEY");
    if let Some(key) = key {
        command.env("MAINLIB_KEY", key);
    }
    let pipes = command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = pipes.stderr(Stdio::piped()).spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let output = child.wait_with_output().unwrap();
    let heard = heard.lock().unwrap().clone();
    (output, heard)
}

#[test]
fn an_agent_runs_commands_in_a_terminal_and_over_mcp() {
    let dir = Folder::new("tool");
    let (out, heard) = tool(&dir.0, &["run", "list", "containers"], Some("k1"), "");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("\"said\": \"hi\""));
    assert_eq!(
        heard,
        [r#"{"key":"k1","text":"list containers","look":false}"#]
    );
    let (out, heard) = tool(
        &dir.0,
        &["run", "apply", "x", "-"],
        Some("k1"),
        "name: bad\n",
    );
    assert!(!out.status.success(), "the command failed");
    assert!(heard[0].contains(r"apply x\nname: bad"), "{heard:?}");
    for (role, key) in [(&["run"][..], Some("k1")), (&["run", "help"], None)] {
        let (out, heard) = tool(&dir.0, role, key, "");
        assert!(!out.status.success() && heard.is_empty(), "{role:?}");
        assert!(!out.stderr.is_empty());
    }

    let call = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}

nonsense
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"look","arguments":{}}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"dashboard_look","arguments":{"command":"state"}}}
"#;
    let (out, heard) = tool(&dir.0, &["mcp"], Some("k1"), call);
    assert!(out.status.success());
    let said = text(&out.stdout);
    let lines: Vec<_> = said.lines().collect();
    assert_eq!(lines.len(), 4, "{said}");
    assert!(lines[1].contains("-32700"));
    assert!(lines[3].contains("hi"), "{said}");
    assert_eq!(heard, [r#"{"key":"k1","text":"state","look":true}"#]);
}

#[test]
fn the_act_process_says_what_a_person_may_do() {
    let dir = Folder::new("act");
    let socket = dir.0.join("me-act.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let mut command = program(&dir.0, &["act"]);
    let act = Running(command.stdin(OwnedFd::from(listener)).spawn().unwrap());
    for _ in 0..2 {
        let mut stream = UnixStream::connect(&socket).unwrap();
        stream.write_all(b"{\"request\":\"rights\"}\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.contains("\"answer\":\"rights\""), "{answer}");
    }
    drop(act);
}

#[test]
fn dashboard_files_can_be_checked_by_hand() {
    let dir = Folder::new("files");
    let file = dir.0.join("a.yaml");
    fs::write(&file, "name: A\nlayout: {type: audit}\n").unwrap();
    let path = file.to_str().unwrap();
    assert!(run(&dir.0, &["check-dashboard", path]).status.success());
    fs::write(&file, "name: A\nlayout: {type: graph}\n").unwrap();
    let out = run(&dir.0, &["check-dashboard", path]);
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("a.yaml: Line 2: type"));
    assert!(!run(&dir.0, &["check-dashboard"]).status.success());
    for (command, title) in [("schema", "Dashboard"), ("theme-schema", "Theme")] {
        let schema = text(&run(&dir.0, &[command]).stdout);
        assert!(schema.contains(&format!("\"title\": \"{title}\"")));
    }
}
