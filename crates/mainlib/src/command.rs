//! Runs programs of the server, such as `systemctl`, without a shell and with a time limit.

use std::{
    io::{ErrorKind, Read, Write},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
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
    let collect = |from: Option<Box<dyn Read + Send>>| {
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let read = from.map(|from| from.take(MOST_OUTPUT).read_to_end(&mut bytes));
            // Nobody listens any more if it took too long.
            let _ = send.send(read.map(|_| String::from_utf8_lossy(&bytes).into_owned()));
        });
        receive
    };
    let text = collect(child.stdout.take().map(|out| Box::new(out) as _));
    let errors = collect(child.stderr.take().map(|out| Box::new(out) as _));
    let text = text.recv_timeout(limit);
    if text.is_err() {
        let _ = child.kill();
        // A program that waits for a broken drive cannot be ended, so this thread does not wait.
        thread::spawn(move || child.wait());
        return Err(format!("{program} took too long"));
    }
    let errors = errors.recv_timeout(Duration::from_secs(1));
    let status = child.wait().map_err(|e| format!("{program}: {e}"))?;
    Ok(Some(Output {
        code: status.code(),
        text: text.ok().flatten().unwrap_or_default(),
        errors: errors.ok().flatten().unwrap_or_default(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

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
    fn a_program_that_hangs_is_given_up() {
        let started = Instant::now();
        let error = run("sleep", &["20"], Duration::from_millis(200)).unwrap_err();
        assert_eq!(error, "sleep took too long");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
