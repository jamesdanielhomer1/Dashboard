//! The web service's way to reach the program of a plugin. Each person has their own, which
//! runs as them and listens on a socket that only the web service can open.

use std::{path::Path, time::Duration};

use plugin_kit::{Caller, Message};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};

use crate::defaults;

async fn open(socket: &Path, caller: Caller, request: Value) -> std::io::Result<UnixStream> {
    let mut stream = UnixStream::connect(socket).await?;
    let mut line = serde_json::to_vec(&Message { caller, request })?;
    line.push(b'\n');
    stream.write_all(&line).await?;
    Ok(stream)
}

/// Asks once. The answer is a JSON object with `ok`.
pub async fn ask(
    socket: &Path,
    caller: Caller,
    request: Value,
    longest: Duration,
) -> Result<Value, String> {
    let talk = async {
        let stream = open(socket, caller, request).await?;
        let mut answer = Vec::new();
        let mut limited = stream.take(defaults::PLUGIN_ANSWER_SIZE);
        limited.read_to_end(&mut answer).await?;
        Ok::<_, std::io::Error>(serde_json::from_slice::<Value>(&answer)?)
    };
    match tokio::time::timeout(longest, talk).await {
        Ok(Ok(answer)) if answer["ok"].is_boolean() => Ok(answer),
        Ok(Ok(_)) => Err("its program answered something odd".into()),
        Ok(Err(error)) => Err(format!("its program did not answer: {error}")),
        Err(_) => Err("its program took too long".into()),
    }
}

/// The events of a program, as the lines it sends.
pub struct EventLines(BufReader<UnixStream>);

/// Opens the events after `since`.
pub async fn events(socket: &Path, caller: Caller, since: u64) -> Result<EventLines, String> {
    let request = json!({ "events": { "since": since } });
    let stream = open(socket, caller, request).await;
    let stream = stream.map_err(|error| format!("its program did not answer: {error}"))?;
    Ok(EventLines(BufReader::new(stream)))
}

impl EventLines {
    /// The next event. Empty lines only show that the program is still there.
    pub async fn next(&mut self) -> Option<String> {
        loop {
            let mut line = String::new();
            let mut limited = (&mut self.0).take(defaults::PLUGIN_ANSWER_SIZE);
            limited.read_line(&mut line).await.ok()?;
            if !line.ends_with('\n') {
                return None;
            }
            if line.len() > 1 {
                return Some(line);
            }
        }
    }
}
