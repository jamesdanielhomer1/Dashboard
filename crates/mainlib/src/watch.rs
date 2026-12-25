//! The watcher: looks at containers, pools, drives, graphics cards, shares and virtual
//! machines as root, and changes nothing. systemd starts one for each connection of the web service. It takes no commands: a request only
//! names one of the things below, and the answer is what is there now.
//!
//! The web service keeps a connection open for each source, so a pool that hangs does not hold
//! up the containers.

pub mod docker;
pub mod drives;
pub mod gpu;
pub mod pools;
pub mod shares;
pub mod vms;

use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

use nix::{
    sys::socket::{getsockopt, sockopt::PeerCredentials},
    unistd::{Uid, User},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    defaults,
    sources::{Reading, Source},
};

/// Everything the watcher can be asked.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    Containers,
    Pools,
    Drives,
    Gpus,
    Shares,
    Vms,
    /// The names of the files that are open in shares.
    OpenFiles,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Look(Look),
    /// The log of one container, from its last lines on, until the connection closes.
    Log {
        container: String,
        lines: u32,
        /// Stop after the last line in place of waiting for more.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        ends: bool,
    },
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    Found {
        details: Value,
    },
    /// This server does not have it.
    Absent,
    Error {
        error: String,
    },
}

/// Looks at one kind of thing. Keeps what it needs for the next look.
pub trait Looker {
    fn look(&mut self) -> Result<Option<Value>, String>;
}

fn looker(look: Look) -> Box<dyn Looker> {
    let root = std::path::Path::new("/");
    match look {
        Look::Containers => Box::new(docker::Containers::new(root)),
        Look::Pools => Box::new(pools::Pools::new(root)),
        Look::Drives => Box::new(drives::Drives::new(root)),
        Look::Gpus => Box::new(gpu::Gpus::new(root)),
        Look::Shares => Box::new(shares::Shares::new(root)),
        Look::Vms => Box::new(vms::Vms::new(root)),
        Look::OpenFiles => Box::new(shares::OpenFiles(shares::Shares::new(root))),
    }
}

/// Runs the watcher for the connection on standard input.
pub fn run() -> Result<(), String> {
    let stdin = std::io::stdin();
    let caller = getsockopt(&stdin, PeerCredentials)
        .map_err(|e| format!("standard input is not a local socket: {e}"))?;
    let caller = Uid::from_raw(caller.uid());
    let service = User::from_name(defaults::SERVICE_NAME).ok().flatten();
    if !caller.is_root() && Some(caller) != service.map(|u| u.uid) {
        return Err(format!("refused a request from user id {caller}"));
    }
    let Some((container, lines, ends)) = serve(stdin.lock(), std::io::stdout(), looker)? else {
        return Ok(());
    };
    // A container can be silent for days, so this waits for the page to go away.
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        std::process::exit(0);
    });
    docker::follow_log(&container, lines, !ends, std::io::stdout())
}

/// Answers each line until the other side is gone, or until it asks for a log.
fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    looker: impl Fn(Look) -> Box<dyn Looker>,
) -> Result<Option<(String, u32, bool)>, String> {
    let mut current: Option<(Look, Box<dyn Looker>)> = None;
    loop {
        let mut line = String::new();
        let mut limited = (&mut input).take(defaults::MAX_REQUEST as u64);
        if limited.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            return Ok(None);
        }
        let request = serde_json::from_str(&line).map_err(|_| "could not read the request")?;
        let look = match request {
            Request::Look(look) => look,
            Request::Log {
                container,
                lines,
                ends,
            } => return Ok(Some((container, lines, ends))),
        };
        let (_, looker) = match &mut current {
            Some(same) if same.0 == look => same,
            other => other.insert((look, looker(look))),
        };
        let answer = match looker.look() {
            Ok(Some(details)) => Answer::Found { details },
            Ok(None) => Answer::Absent,
            Err(error) => Answer::Error { error },
        };
        let mut line = serde_json::to_vec(&answer).map_err(|e| e.to_string())?;
        line.push(b'\n');
        // The web service went away, which is how this normally ends.
        if output
            .write_all(&line)
            .and_then(|()| output.flush())
            .is_err()
        {
            return Ok(None);
        }
    }
}

type Tell = Box<dyn Fn(Result<&Value, &str>) + Send>;
type Values = fn(&Value) -> Vec<(&'static str, f64)>;

/// The web service's side: a source that asks the watcher.
pub struct Watched {
    name: &'static str,
    look: Look,
    every: Duration,
    socket: PathBuf,
    connection: Option<BufReader<UnixStream>>,
    /// The metrics in it, and how to find them. Most have none.
    metrics: &'static [&'static str],
    values: Values,
    /// Gets each new answer or failure, for sources that build on this one.
    tell: Tell,
}

impl Watched {
    pub fn new(
        name: &'static str,
        look: Look,
        every: Duration,
        socket: PathBuf,
        tell: impl Fn(Result<&Value, &str>) + Send + 'static,
    ) -> Self {
        Self {
            name,
            look,
            every,
            socket,
            connection: None,
            metrics: &[],
            values: |_| Vec::new(),
            tell: Box::new(tell),
        }
    }

    /// The same, with numbers for charts in its answer.
    pub fn with(mut self, metrics: &'static [&'static str], values: Values) -> Self {
        (self.metrics, self.values) = (metrics, values);
        self
    }

    fn ask(&mut self) -> std::io::Result<Answer> {
        let connection = match &mut self.connection {
            Some(connection) => connection,
            none => {
                let stream = UnixStream::connect(&self.socket)?;
                stream.set_read_timeout(Some(defaults::WATCH_TIME))?;
                stream.set_write_timeout(Some(defaults::WATCH_TIME))?;
                none.insert(BufReader::new(stream))
            }
        };
        let mut request = serde_json::to_vec(&Request::Look(self.look))?;
        request.push(b'\n');
        connection.get_mut().write_all(&request)?;
        let mut line = String::new();
        let mut limited = connection.take(defaults::MOST_WATCHED);
        if limited.read_line(&mut line)? == 0 {
            return Err(std::io::ErrorKind::ConnectionReset.into());
        }
        Ok(serde_json::from_str(&line)?)
    }
}

impl Source for Watched {
    fn name(&self) -> &'static str {
        self.name
    }

    fn metrics(&self) -> &'static [&'static str] {
        self.metrics
    }

    fn every(&self) -> Duration {
        self.every
    }

    /// Someone may be starting Docker again and looking at the page.
    fn retry(&self) -> Duration {
        defaults::WATCH_RETRY
    }

    fn read(&mut self) -> Result<Reading, String> {
        let answer = self.ask();
        let answer = answer.unwrap_or_else(|error| {
            // A late answer must not be taken for the next one.
            self.connection = None;
            Answer::Error {
                error: format!("the watcher did not answer: {error}"),
            }
        });
        match answer {
            Answer::Found { details } => {
                (self.tell)(Ok(&details));
                Ok(Reading::Ready {
                    values: (self.values)(&details),
                    details,
                })
            }
            Answer::Absent => {
                (self.tell)(Ok(&Value::Null));
                Ok(Reading::Absent)
            }
            Answer::Error { error } => {
                (self.tell)(Err(&error));
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{os::unix::net::UnixListener, sync::mpsc, thread};

    use serde_json::json;

    use super::*;
    use crate::testing::temp_dir;

    struct Fake(Vec<Result<Option<Value>, String>>);

    impl Looker for Fake {
        fn look(&mut self) -> Result<Option<Value>, String> {
            self.0.remove(0)
        }
    }

    fn fake(_: Look) -> Box<dyn Looker> {
        Box::new(Fake(vec![
            Ok(Some(json!([1]))),
            Err("Docker is broken".into()),
            Ok(None),
        ]))
    }

    #[test]
    fn a_source_gets_answers_and_connects_again() {
        let socket = temp_dir().join("watch.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let input = BufReader::new(stream.try_clone().unwrap().take(3 * 22));
                serve(input, stream, fake).unwrap();
            }
        });
        let (send, told) = mpsc::channel();
        let every = Duration::from_secs(1);
        let tell = move |found: Result<&Value, &str>| {
            let found = found.cloned().map_err(str::to_string);
            send.send(found).unwrap();
        };
        let mut source = Watched::new("containers", Look::Containers, every, socket, tell);
        for _ in 0..2 {
            let ready = Reading::Ready {
                values: Vec::new(),
                details: json!([1]),
            };
            assert_eq!(source.read(), Ok(ready));
            assert_eq!(source.read(), Err("Docker is broken".into()));
            assert_eq!(source.read(), Ok(Reading::Absent));
            // The watcher ended
            assert!(source.read().unwrap_err().contains("did not answer"));
        }
        // Whoever builds on it hears of failures too
        let told: Vec<_> = told.try_iter().collect();
        assert_eq!(told.len(), 8);
        for told in told.chunks(4) {
            assert_eq!(told[0], Ok(json!([1])));
            assert_eq!(told[1], Err("Docker is broken".into()));
            assert_eq!(told[2], Ok(Value::Null));
            assert!(told[3].as_ref().unwrap_err().contains("did not answer"));
        }
    }

    #[test]
    fn nothing_but_looking_can_be_asked() {
        for line in [
            "{\"look\":\"passwords\"}\n",
            "{\"run\":\"id\"}\n",
            "{\"log\":{\"container\":\"a\",\"lines\":5,\"as\":\"root\"}}\n",
        ] {
            let mut out = Vec::new();
            assert!(serve(line.as_bytes(), &mut out, fake).is_err());
            assert!(out.is_empty());
        }
    }
}
