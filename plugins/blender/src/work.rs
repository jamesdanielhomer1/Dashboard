//! Hands a job to the locked-away side and follows it. See runner.rs for the other end.

use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::Path,
    sync::Mutex,
    time::Duration,
};

use serde_json::Value;

use crate::runner::{Line, Order, RESULTS};

/// How long the locked-away side may take to start, and to say that it is still there.
const START_WITHIN: Duration = Duration::from_secs(30);
const QUIET_FOR: Duration = Duration::from_secs(60);
const LONGEST_LINE: u64 = 1024 * 1024;
/// More than any scene that job.py may write.
const LONGEST_FILE: u64 = 64 * 1024 * 1024;

const NOT_STARTED: &str = "The locked-away service for Blender jobs did not start. Look at: \
     journalctl -u 'mainlib-plugin-blender.job*'";

/// Something that can be cancelled from another thread.
#[derive(Default)]
pub struct Cancel(Mutex<State>);

#[derive(Default)]
struct State {
    cancelled: bool,
    stream: Option<UnixStream>,
}

impl Cancel {
    pub fn cancel(&self) {
        let mut state = self.0.lock().unwrap();
        state.cancelled = true;
        if let Some(stream) = &state.stream {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.lock().unwrap().cancelled
    }

    /// Keeps the connection, unless it was cancelled already.
    fn hold(&self, stream: &UnixStream) -> io::Result<bool> {
        let mut state = self.0.lock().unwrap();
        state.stream = Some(stream.try_clone()?);
        Ok(!state.cancelled)
    }
}

/// What a job says on its way.
pub enum News {
    Log(String),
    Report(Value),
}

/// Runs one job to its end. Files that come back are put in `results`.
pub fn run(
    socket: &Path,
    order: &Order,
    results: &Path,
    cancel: &Cancel,
    news: &mut dyn FnMut(News),
) -> Result<(), String> {
    let end = talk(socket, order, results, cancel, news);
    if cancel.is_cancelled() {
        return Err("Cancelled.".into());
    }
    end
}

fn talk(
    socket: &Path,
    order: &Order,
    results: &Path,
    cancel: &Cancel,
    news: &mut dyn FnMut(News),
) -> Result<(), String> {
    let lost = |_: io::Error| "The locked-away service for Blender jobs stopped.".to_string();
    let not_started = |_: io::Error| NOT_STARTED.to_string();
    let stream = UnixStream::connect(socket).map_err(not_started)?;
    if !cancel.hold(&stream).map_err(lost)? {
        return Err("Cancelled.".into());
    }
    stream.set_read_timeout(Some(START_WITHIN)).map_err(lost)?;
    let mut from = BufReader::new(stream.try_clone().map_err(lost)?);
    if read_line(&mut from).map_err(not_started)? != Line::Hello {
        return Err(NOT_STARTED.into());
    }
    let mut text = serde_json::to_vec(order).map_err(|e| e.to_string())?;
    text.push(b'\n');
    (&stream).write_all(&text).map_err(lost)?;
    stream.set_read_timeout(Some(QUIET_FOR)).map_err(lost)?;
    loop {
        match read_line(&mut from).map_err(lost)? {
            Line::Hello | Line::Alive => {}
            Line::Log(text) => news(News::Log(text)),
            Line::Report(report) => news(News::Report(report)),
            Line::File { name, size } => {
                if !RESULTS.contains(&name.as_str()) || size > LONGEST_FILE {
                    return Err("The job gave back something odd.".into());
                }
                let mut file = File::create(results.join(&name)).map_err(|e| e.to_string())?;
                let mut content = (&mut from).take(size);
                let got = io::copy(&mut content, &mut file).map_err(|e| e.to_string())?;
                if got != size {
                    return Err(NOT_STARTED.replace("did not start", "stopped"));
                }
            }
            Line::End(None) => return Ok(()),
            Line::End(Some(why)) => return Err(why),
        }
    }
}

fn read_line(from: &mut BufReader<UnixStream>) -> io::Result<Line> {
    let mut line = String::new();
    if from.take(LONGEST_LINE).read_line(&mut line)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(serde_json::from_str(&line)?)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        os::unix::{fs::PermissionsExt, net::UnixListener},
        path::PathBuf,
        sync::Arc,
        thread,
        time::Instant,
    };

    use serde_json::json;

    use super::*;
    use crate::{runner, testing::temp_dir};

    /// Both sides, with a shell script in the place of Blender. `$9` is the request of the job
    /// and `${10}` the folder for results; standard input is where reports go.
    struct Both {
        dir: PathBuf,
        socket: PathBuf,
        order: Order,
    }

    fn both(script: &str) -> Both {
        let dir = temp_dir();
        let blender = dir.join("blender");
        fs::write(&blender, format!("#!/bin/bash\n{script}\n")).unwrap();
        fs::set_permissions(&blender, fs::Permissions::from_mode(0o755)).unwrap();
        for name in ["projects", "spare", "results"] {
            fs::create_dir(dir.join(name)).unwrap();
        }
        let socket = dir.join("job.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let (projects, spare) = (dir.join("projects"), dir.join("spare"));
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let _ = runner::perform(stream, &projects, &spare);
        });
        let order = Order {
            blender,
            request: json!({ "job": "open" }),
            seconds: 60,
            memory: 1 << 40,
            ..Order::default()
        };
        Both { dir, socket, order }
    }

    impl Both {
        fn run(&self, cancel: &Cancel) -> (Result<(), String>, Vec<String>) {
            let mut said = Vec::new();
            let results = self.dir.join("results");
            let end = run(
                &self.socket,
                &self.order,
                &results,
                cancel,
                &mut |news| match news {
                    News::Log(text) => said.push(text),
                    News::Report(report) => said.push(report.to_string()),
                },
            );
            (end, said)
        }
    }

    #[test]
    fn a_job_gives_its_log_reports_and_files() {
        let both = both(
            r#"echo "args $*"; pwd; env | grep -c AS_A_TEST; echo '{"report":"done"}' >&0
               cat "$9"; echo; printf 'scene' > "${10}/scene.json"; printf x > "${10}/other""#,
        );
        let (end, said) = both.run(&Cancel::default());
        assert_eq!(end, Ok(()));
        // The log and the reports come over two connections, so either can be first
        let report = r#"{"report":"done"}"#;
        let (reports, log): (Vec<_>, Vec<_>) = said.into_iter().partition(|line| line == report);
        let all = log.join("\n");
        assert!(all.contains("args --background --factory-startup --disable-autoexec"));
        assert!(all.contains("/projects\n0\n"), "{all}");
        assert!(all.contains(r#"{"job":"open"}"#), "{all}");
        assert_eq!(reports, [report]);
        let results = both.dir.join("results");
        assert_eq!(
            fs::read_to_string(results.join("scene.json")).unwrap(),
            "scene"
        );
        assert!(!results.join("other").exists());
    }

    #[test]
    fn failing_crashing_and_missing_are_told_apart() {
        let end = |script: &str| both(script).run(&Cancel::default()).0.unwrap_err();
        assert!(end("exit 3").contains("code 3"));
        assert!(end("ulimit -c 0; kill -SEGV $$").contains("crashed"));
        assert!(end("kill -KILL $$").contains("memory"));
        let mut both = both("");
        both.order.blender = "/no/such/blender".into();
        let error = both.run(&Cancel::default()).0.unwrap_err();
        assert!(error.contains("/no/such/blender could not be started"));
        let gone = run(
            Path::new("/no/socket"),
            &both.order,
            &both.dir,
            &Cancel::default(),
            &mut |_| {},
        );
        assert!(gone.unwrap_err().contains("did not start"));
    }

    #[test]
    fn limits_end_a_job() {
        let mut slow = both("sleep 60");
        slow.order.seconds = 1;
        let began = Instant::now();
        let error = slow.run(&Cancel::default()).0.unwrap_err();
        assert!(error.contains("time limit of 1 min"), "{error}");
        assert!(began.elapsed() < Duration::from_secs(10));
        let mut big = both("sleep 60");
        big.order.memory = 1;
        let error = big.run(&Cancel::default()).0.unwrap_err();
        assert!(error.contains("of memory"), "{error}");
    }

    #[test]
    fn cancelling_ends_blender_and_what_it_started() {
        let both = both("sleep 61 & echo $! > pid; echo ready; wait");
        let cancel = Arc::new(Cancel::default());
        let from = cancel.clone();
        let pid = both.dir.join("projects/pid");
        let file = pid.clone();
        thread::spawn(move || {
            while fs::read_to_string(&file)
                .unwrap_or_default()
                .trim()
                .is_empty()
            {
                thread::sleep(Duration::from_millis(10));
            }
            from.cancel();
        });
        assert_eq!(both.run(&cancel).0.unwrap_err(), "Cancelled.");
        let pid = fs::read_to_string(pid).unwrap();
        let process = PathBuf::from(format!("/proc/{}/stat", pid.trim()));
        let until = Instant::now() + Duration::from_secs(5);
        // Gone, or dead and waiting for its parent
        while fs::read_to_string(&process).is_ok_and(|s| !s.contains(") Z")) {
            assert!(Instant::now() < until, "it goes on");
            thread::sleep(Duration::from_millis(20));
        }
        // Cancelled before it began
        assert_eq!(both.run(&cancel).0.unwrap_err(), "Cancelled.");
    }

    #[test]
    fn an_endless_log_does_not_stop_the_job() {
        let both = both("head -c 9000000 /dev/zero | tr '\\0' 'a' | fold -w 100; echo '{}' >&0");
        let (end, said) = both.run(&Cancel::default());
        assert_eq!(end, Ok(()));
        let size: usize = said.iter().map(String::len).sum();
        assert!((2_000_000..2_200_000).contains(&size), "{size}");
        assert!(said.iter().any(|line| line.contains("left out")));
    }
}
