//! The program itself, started the way the dashboard and the Workflow plugin start it.

use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

fn run(args: &[&str], input: &str) -> Output {
    let home = std::env::temp_dir().join(format!("mainlib-agents-program-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mainlib-agents"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/no/programs")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // It may have ended without reading anything
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

#[test]
fn a_step_answers_with_one_line_of_json() {
    let out = run(&["step"], r#"{"id":"r1","prompt":"Hello"}"#);
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    let answer: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(answer["status"], "failed");
    assert!(answer["error"].is_string(), "{text}");
}

#[test]
fn it_explains_itself_and_needs_its_socket() {
    let help = run(&["help"], "");
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("mainlib-agents step"));
    let alone = run(&[], "");
    assert!(!alone.status.success());
    assert!(!alone.stderr.is_empty());
}
