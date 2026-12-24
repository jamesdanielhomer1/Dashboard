//! Runs programs of the server, such as `systemctl`, without a shell and with a time limit.

use std::{
    io::{ErrorKind, Read, Write},
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

const MOST_OUTPUT: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    /// The number it ended with. Nothing if a signal ended it.
    pub code: Option<i32>,
    pub text: String,
    pub errors: String,
}

impl Output {
    /// The text, or the first line of what went wrong.
    pub fn good(self, program: &str) -> Result<String, String> {
        if self.code == Some(0) {
            return Ok(self.text);
        }
        let first = self.errors.lines().find(|line| !line.trim().is_empty());
        Err(format!("{program}: {}", first.unwrap_or("it failed")))
    }
}

/// A command that finds system programs, and answers in English and in UTC wherever the server is.
pub fn command(program: &str, args: &[&str]) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .env(
            "PATH",
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        )
        .env("LC_ALL", "C.UTF-8")
        .env("TZ", "UTC")
        .stdin(Stdio::null());
    command
}

/// Runs a program to its end. Gives nothing if this server does not have it.
pub fn run(program: &str, args: &[&str], limit: Duration) -> Result<Option<Output>, String> {
    run_with(program, args, limit, None)
}

/// The same, for a program that reads `input`.
pub fn run_with(
    program: &str,
    args: &[&str],
    limit: Duration,
    input: Option<&str>,
) -> Result<Option<Output>, String> {
    finish(program, command(program, args), limit, input)
}

/// The same, for a command that was made ready before.
pub fn finish(
    program: &str,
    mut command: Command,
    limit: Duration,
    input: Option<&str>,
) -> Result<Option<Output>, String> {
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let started = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match started {
        Ok(child) => child,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{program}: {error}")),
    };
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // It is short, so it fits without waiting. A program that ended already says why itself.
        let _ = stdin.write_all(input.as_bytes());
    }
    let text = Said::collect(child.stdout.take().map(|out| Box::new(out) as _));
    let errors = Said::collect(child.stderr.take().map(|out| Box::new(out) as _));
    let end = Instant::now() + limit;
    while !text.ended(LOOK_EVERY) {
        // What it left running, such as a scrub, can keep this open for hours.
        if let Ok(Some(_)) = child.try_wait() {
            text.ended(REST_TIME);
            break;
        }
        if Instant::now() > end {
            let _ = child.kill();
            // A program that waits for a broken drive cannot be ended, so this thread does not wait.
            thread::spawn(move || child.wait());
            return Err(format!("{program} took too long"));
        }
    }
    errors.ended(REST_TIME);
    let status = child.wait().map_err(|e| format!("{program}: {e}"))?;
    Ok(Some(Output {
        code: status.code(),
        text: text.now(),
        errors: errors.now(),
    }))
}

/// How often to look whether a program that says nothing has ended.
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// How long to read on after it has ended.
const REST_TIME: Duration = Duration::from_secs(1);

/// What a program said so far.
struct Said {
    bytes: Arc<Mutex<Vec<u8>>>,
    end: mpsc::Receiver<()>,
}

impl Said {
    fn collect(from: Option<Box<dyn Read + Send>>) -> Self {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let (send, end) = mpsc::channel();
        let all = bytes.clone();
        thread::spawn(move || {
            let mut from = from.into_iter().map(|from| from.take(MOST_OUTPUT));
            let mut part = [0; 16 * 1024];
            if let Some(mut from) = from.next() {
                loop {
                    match from.read(&mut part) {
                        Ok(0) => break,
                        Ok(length) => all.lock().unwrap().extend_from_slice(&part[..length]),
                        Err(error) if error.kind() == ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
            }
            // Nobody listens any more if it took too long.
            let _ = send.send(());
        });
        Self { bytes, end }
    }

    /// Waits for the end, but not longer than this.
    fn ended(&self, wait: Duration) -> bool {
        self.end.recv_timeout(wait).is_ok()
    }

    fn now(&self) -> String {
        String::from_utf8_lossy(&self.bytes.lock().unwrap()).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    #[test]
    fn gives_text_errors_and_the_number() {
        let sh = |script| run("sh", &["-c", script], LONG).unwrap().unwrap();
        let output = sh("echo out; echo; echo wrong >&2; exit 3");
        assert_eq!((output.code, &*output.text), (Some(3), "out\n\n"));
        assert_eq!(output.good("sh"), Err("sh: wrong".into()));
        assert_eq!(sh("printf $TZ").good("sh"), Ok("UTC".into()));
        assert_eq!(sh("exit 1").good("sh"), Err("sh: it failed".into()));
    }

    #[test]
    fn a_missing_program_is_not_an_error() {
        assert_eq!(run("no-such-program", &[], LONG), Ok(None));
    }

    #[test]
    fn what_a_program_leaves_running_is_not_waited_for() {
        let started = Instant::now();
        let output = run(
            "sh",
            &["-c", "sleep 20 & echo out; echo no >&2; exit 4"],
            LONG,
        );
        let output = output.unwrap().unwrap();
        assert_eq!((output.code, &*output.text), (Some(4), "out\n"));
        assert_eq!(output.errors, "no\n");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_program_that_hangs_is_given_up() {
        let started = Instant::now();
        let error = run("sleep", &["20"], Duration::from_millis(200)).unwrap_err();
        assert_eq!(error, "sleep took too long");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
