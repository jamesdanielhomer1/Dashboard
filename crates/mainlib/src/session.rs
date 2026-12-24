//! The session process, and the web service's way to reach it. The root helper starts one for
//! each person who signs in. It runs as that person, so it can do exactly what they can do,
//! and it ends when they sign out. Only the web service can connect to it.

use std::{
    io::{self, BufRead, BufReader, ErrorKind, Read, Write},
    os::{fd::AsFd, unix::net::UnixListener},
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
};

use nix::{
    sys::{
        socket::{setsockopt, sockopt::ReceiveTimeout},
        time::{TimeVal, TimeValLike},
    },
    unistd::{User, geteuid},
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{
    dashboards::files::{self, Files, Kind, Problem},
    defaults,
};

/// Everything a session process can be asked to do.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "request", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    List {},
    Choose {
        #[serde(default)]
        tabs: Option<Vec<String>>,
        /// `null` takes the theme away. Leaving it out keeps it.
        #[serde(
            default,
            deserialize_with = "given",
            skip_serializing_if = "Option::is_none"
        )]
        theme: Option<Option<String>>,
    },
    Read {
        kind: Kind,
        id: String,
    },
    Save {
        kind: Kind,
        id: String,
        version: String,
        text: String,
    },
    Create {
        kind: Kind,
        text: String,
    },
    Delete {
        kind: Kind,
        id: String,
    },
    /// Reads YAML without saving it.
    Check {
        kind: Kind,
        text: String,
    },
    /// Puts a layout into the text of a dashboard, without saving it.
    Arrange {
        #[serde(default)]
        text: Option<String>,
        name: String,
        layout: Value,
    },
    /// Puts values into the text of a theme, without saving it.
    Restyle {
        #[serde(default)]
        text: String,
        theme: Value,
    },
    /// One tile as YAML, or YAML as one tile.
    Tile {
        #[serde(default)]
        tile: Option<Value>,
        #[serde(default)]
        text: Option<String>,
    },
}

/// Tells `null` apart from a setting that is not there.
pub fn given<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

pub type Answer = Result<Value, Problem>;

fn handle(request: Request, files: &Files) -> Answer {
    match request {
        Request::List {} => files.list(),
        Request::Choose { tabs, theme } => files.choose(tabs, theme),
        Request::Read { kind, id } => files.read(kind, &id),
        Request::Save {
            kind,
            id,
            version,
            text,
        } => files.save(kind, &id, &version, &text),
        Request::Create { kind, text } => files.create(kind, &text),
        Request::Delete { kind, id } => files.delete(kind, &id),
        Request::Check { kind, text } => Ok(kind.check(&text)?),
        Request::Arrange { text, name, layout } => files::arrange(text.as_deref(), &name, &layout),
        Request::Restyle { text, theme } => files::restyle(&text, &theme),
        Request::Tile { tile, text } => files::tile(tile, text.as_deref()),
    }
}

fn refused(text: &str) -> Problem {
    Problem::Refused { text: text.into() }
}

/// Answers one line. A crash becomes an error, so the next request still works.
fn answer(line: &str, files: &Files) -> Answer {
    let request = serde_json::from_str(line).map_err(|_| refused("could not read the request"))?;
    catch_unwind(AssertUnwindSafe(|| handle(request, files)))
        .unwrap_or_else(|_| Err(refused("this crashed; nothing was changed")))
}

/// Runs until systemd stops it or nothing happens for a while. The listening socket is standard input.
pub fn run() -> Result<(), String> {
    let me = User::from_uid(geteuid())
        .ok()
        .flatten()
        .ok_or("this user has no account")?;
    let files = Files::new(&me.dir);
    let socket = std::io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(|e| e.to_string())?;
    let listener = UnixListener::from(socket);
    let idle = TimeVal::seconds(defaults::SESSION_IDLE_TIME.as_secs() as i64);
    setsockopt(&listener, ReceiveTimeout, &idle).map_err(|e| e.to_string())?;
    serve(&listener, &files).map_err(|e| e.to_string())
}

/// Answers requests until the listener fails, or gives up waiting.
pub fn serve(listener: &UnixListener, files: &Files) -> io::Result<()> {
    loop {
        // Requests are short and come from one person's pages, so they take turns.
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(()),
            Err(error) => return Err(error),
        };
        let _ = stream.set_read_timeout(Some(defaults::SESSION_ANSWER_TIME));
        let _ = stream.set_write_timeout(Some(defaults::SESSION_ANSWER_TIME));
        let mut line = String::new();
        let mut reader = BufReader::new((&stream).take(defaults::MAX_FILE_REQUEST as u64));
        if reader.read_line(&mut line).is_err() {
            continue;
        }
        let answer = serde_json::to_vec(&answer(&line, files)).unwrap_or_default();
        let _ = (&stream).write_all(&answer);
    }
}

/// Where the session process of a person listens.
fn socket(folder: &std::path::Path, uid: u32) -> PathBuf {
    folder.join(format!("{uid}.sock"))
}

/// The web service's side.
pub struct SessionClient {
    pub folder: PathBuf,
}

impl SessionClient {
    pub async fn ask(&self, uid: u32, request: &Request) -> Result<Answer, String> {
        let talk = async {
            let mut stream = tokio::net::UnixStream::connect(socket(&self.folder, uid)).await?;
            let mut line = serde_json::to_vec(request)?;
            line.push(b'\n');
            stream.write_all(&line).await?;
            let mut answer = Vec::new();
            stream
                .take(4 * defaults::MAX_FILE_REQUEST as u64)
                .read_to_end(&mut answer)
                .await?;
            Ok::<_, std::io::Error>(serde_json::from_slice(&answer)?)
        };
        match tokio::time::timeout(defaults::SESSION_ANSWER_TIME, talk).await {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(error)) => Err(format!("your session process did not answer: {error}")),
            Err(_) => Err("your session process took too long".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::fd::OwnedFd};

    use serde_json::json;

    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn requests_are_answered_and_odd_ones_refused() {
        let files = Files::new(&temp_dir());
        let ask = |request: Value| answer(&request.to_string(), &files);
        let list = ask(json!({ "request": "list" })).unwrap();
        assert_eq!(list["dashboards"][0]["id"], "overview");
        let text = "name: A\nlayout:\n";
        let one = ask(json!({ "request": "create", "kind": "dashboards", "text": text })).unwrap();
        let read = ask(json!({ "request": "read", "kind": "dashboards", "id": "a" })).unwrap();
        assert_eq!(one, read);
        let save = json!({ "request": "save", "kind": "dashboards", "id": "a",
            "version": one["version"], "text": "name: B\nlayout:\n" });
        assert_eq!(ask(save.clone()).unwrap()["name"], "B");
        assert_eq!(ask(save), Err(Problem::Changed));
        let check = json!({ "request": "check", "kind": "themes", "text": "name: 5" });
        assert!(matches!(ask(check), Err(Problem::Mistake(m)) if m.line == 1));
        let arrange = json!({ "request": "arrange", "name": "C", "layout": { "type": "audit" } });
        assert_eq!(ask(arrange).unwrap()["name"], "C");
        let tile = json!({ "request": "tile", "text": "type: audit" });
        assert_eq!(ask(tile).unwrap()["tile"]["type"], "audit");
        assert!(ask(json!({ "request": "delete", "kind": "dashboards", "id": "a" })).is_ok());
        for bad in [
            json!({ "request": "run", "command": "id" }),
            json!({ "request": "list", "as": "root" }),
            json!({ "request": "read", "kind": "passwords", "id": "a" }),
        ] {
            assert_eq!(ask(bad), Err(refused("could not read the request")));
        }
    }

    #[test]
    fn it_stops_by_itself_when_nobody_asks_anything() {
        let dir = temp_dir();
        let listener = UnixListener::bind(dir.join("7.sock")).unwrap();
        setsockopt(&listener, ReceiveTimeout, &TimeVal::seconds(1)).unwrap();
        assert!(serve(&listener, &Files::new(&dir)).is_ok());
        // Any other failure is an error, so that it shows up in the journal
        let broken = UnixListener::from(OwnedFd::from(fs::File::open("/dev/null").unwrap()));
        assert!(serve(&broken, &Files::new(&dir)).is_err());
    }

    #[test]
    fn no_theme_and_nothing_said_are_different() {
        let read = |text: &str| serde_json::from_str::<Request>(text).unwrap();
        for (text, expected) in [
            (r#"{"request":"choose"}"#, None),
            (r#"{"request":"choose","theme":null}"#, Some(None)),
            (
                r#"{"request":"choose","theme":"a"}"#,
                Some(Some("a".to_string())),
            ),
        ] {
            // Also after a trip through the web service
            let again = serde_json::to_string(&read(text)).unwrap();
            for text in [text.to_string(), again] {
                let Request::Choose { theme, .. } = read(&text) else {
                    panic!()
                };
                assert_eq!(theme, expected);
            }
        }
    }
}
