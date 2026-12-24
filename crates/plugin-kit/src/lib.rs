//! What the program of a plugin needs to answer the dashboard. See docs/PLUGINS.md.
//!
//! Each request is one connection: one line of JSON in, one line out. A request for events
//! keeps its connection open and gets one line for each event.

mod events;

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::AsFd,
        unix::net::{UnixListener, UnixStream},
    },
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use events::{Event, Events};

/// Longest request, in bytes.
pub const LONGEST_REQUEST: u64 = 1024 * 1024;
const MOST_CONNECTIONS: usize = 64;
const TIMEOUT: Duration = Duration::from_secs(10);
/// An empty line this often shows whether the other side is still there.
const STILL_HERE: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Person,
    Agent,
}

/// Who pressed the button or sent the command.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct By {
    pub kind: Kind,
    pub name: String,
}

/// Who is asking. The dashboard fills this in, never the page.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Caller {
    /// The Linux user who is signed in.
    pub user: String,
    pub by: By,
}

impl Caller {
    pub fn person(user: &str) -> Self {
        let by = By {
            kind: Kind::Person,
            name: user.to_string(),
        };
        Self {
            user: user.to_string(),
            by,
        }
    }

    pub fn is_person(&self) -> bool {
        self.by.kind == Kind::Person
    }
}

/// One line from the dashboard.
#[derive(Debug, Deserialize, Serialize)]
pub struct Message {
    #[serde(flatten)]
    pub caller: Caller,
    pub request: Value,
}

/// Why something was not done, and what to try next.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Refusal {
    pub error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Refusal {
    pub fn new(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            ..Self::default()
        }
    }

    pub fn field(mut self, field: &str) -> Self {
        self.field = Some(field.to_string());
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

pub type Answer = Result<Value, Refusal>;

/// The part that each plugin writes itself.
pub trait Program: Send + Sync + 'static {
    /// Answers one request with a JSON object. Several can run at the same time.
    fn answer(&self, caller: &Caller, request: Value) -> Answer;

    /// Where this program announces what happened, if it does.
    fn events(&self) -> Option<&Events> {
        None
    }
}

/// Runs a program that systemd started, with the listening socket as its input.
pub fn run(program: Arc<impl Program>) -> Result<(), String> {
    let socket = io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(|e| e.to_string())?;
    serve(&UnixListener::from(socket), program).map_err(|e| e.to_string())
}

/// Answers requests until the listener fails.
pub fn serve(listener: &UnixListener, program: Arc<impl Program>) -> io::Result<()> {
    let open = Arc::new(AtomicUsize::new(0));
    loop {
        let (stream, _) = listener.accept()?;
        if open.load(Ordering::SeqCst) >= MOST_CONNECTIONS {
            continue;
        }
        open.fetch_add(1, Ordering::SeqCst);
        let (program, open) = (program.clone(), open.clone());
        thread::spawn(move || {
            // An error means that the dashboard went away.
            let _ = talk(&stream, &*program);
            open.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

fn talk(stream: &UnixStream, program: &impl Program) -> io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut line = String::new();
    BufReader::new(stream.take(LONGEST_REQUEST)).read_line(&mut line)?;
    let message = serde_json::from_str::<Message>(&line);
    if let (Ok(message), Some(events)) = (&message, program.events())
        && let Some(since) = message.request.pointer("/events/since")
    {
        return stream_events(stream, events, since.as_u64().unwrap_or(0));
    }
    let answer = message
        .map_err(|_| Refusal::new("The request could not be read."))
        .and_then(|message| {
            // A crash becomes an error, so the next request still works.
            catch_unwind(AssertUnwindSafe(|| {
                program.answer(&message.caller, message.request)
            }))
            .unwrap_or_else(|_| {
                Err(Refusal::new("This request crashed.").hint("Look at the plugin's journal."))
            })
        });
    write_line(stream, &to_json(answer))
}

/// The answer as the dashboard and the page get it, with `ok`.
pub fn to_json(answer: Answer) -> Value {
    let (ok, mut value) = match answer {
        Ok(value @ Value::Object(_)) => (true, value),
        Ok(value) => (true, json!({ "answer": value })),
        Err(refusal) => (false, json!(refusal)),
    };
    value["ok"] = ok.into();
    value
}

fn write_line(mut stream: &UnixStream, value: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    stream.write_all(&line)
}

fn stream_events(mut stream: &UnixStream, events: &Events, since: u64) -> io::Result<()> {
    let mut last = since;
    loop {
        let new = events.wait(last, STILL_HERE);
        if new.is_empty() {
            stream.write_all(b"\n")?;
        }
        for event in new {
            last = event.seq;
            write_line(stream, &event)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo(Events);

    impl Program for Echo {
        fn answer(&self, caller: &Caller, request: Value) -> Answer {
            match request["do"].as_str() {
                Some("crash") => panic!("on purpose"),
                Some("refuse") => Err(Refusal::new("No.").field("do").hint("Ask again.")),
                Some("list") => Ok(json!([1, 2])),
                _ => Ok(json!({ "user": caller.user, "person": caller.is_person() })),
            }
        }

        fn events(&self) -> Option<&Events> {
            Some(&self.0)
        }
    }

    fn start(name: &str) -> (std::path::PathBuf, Arc<Echo>) {
        let name = format!("plugin-kit-{name}-{}.sock", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let program = Arc::new(Echo(Events::default()));
        let mine = program.clone();
        thread::spawn(move || serve(&listener, mine));
        (path, program)
    }

    fn send(path: &std::path::Path, line: &str) -> BufReader<UnixStream> {
        let mut stream = UnixStream::connect(path).unwrap();
        writeln!(stream, "{line}").unwrap();
        BufReader::new(stream)
    }

    fn ask(path: &std::path::Path, line: &str) -> Value {
        let mut answer = String::new();
        send(path, line).read_to_string(&mut answer).unwrap();
        serde_json::from_str(&answer).unwrap()
    }

    fn from_alex(request: Value) -> String {
        json!({ "user": "alex", "by": { "kind": "person", "name": "alex" }, "request": request })
            .to_string()
    }

    #[test]
    fn requests_are_answered_and_a_crash_stays_in_its_own_request() {
        let (path, _) = start("answers");
        let answer = ask(&path, &from_alex(json!({ "do": "say" })));
        assert_eq!(
            answer,
            json!({ "ok": true, "user": "alex", "person": true })
        );
        let agent = r#"{"user":"alex","by":{"kind":"agent","name":"x"},"request":{}}"#;
        assert_eq!(ask(&path, agent)["person"], false);
        let crash = ask(&path, &from_alex(json!({ "do": "crash" })));
        assert_eq!(crash["ok"], false);
        assert_eq!(crash["error"], "This request crashed.");
        let refused = ask(&path, &from_alex(json!({ "do": "refuse" })));
        assert_eq!(
            refused,
            json!({ "ok": false, "error": "No.", "field": "do", "hint": "Ask again." })
        );
        let list = ask(&path, &from_alex(json!({ "do": "list" })));
        assert_eq!(list, json!({ "ok": true, "answer": [1, 2] }));
        for bad in ["", "{}", r#"{"user":"alex","request":{}}"#] {
            assert_eq!(ask(&path, bad)["ok"], false, "{bad}");
        }
    }

    #[test]
    fn events_arrive_while_the_connection_is_open() {
        let (path, program) = start("events");
        let mut lines = send(&path, &from_alex(json!({ "events": { "since": 0 } }))).lines();
        let mut next = || serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap();
        // Whoever starts from nothing is told to load everything
        assert_eq!(next()["type"], "again");
        program.0.push("agent", json!({ "id": "a" }));
        let event = next();
        assert_eq!(event["type"], "agent");
        assert_eq!(event["data"]["id"], "a");
    }
}
