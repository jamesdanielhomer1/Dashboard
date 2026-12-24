//! The command line tool for agents, and the same for agents that speak MCP, the common way to
//! give them tools. Both send commands to the web service through a local socket, with a key.

use std::{
    io::{self, BufRead, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
};

use serde_json::{Value, json};

use crate::web::{Local, help_text};

/// Sends one command and gives the answer.
pub fn send(socket: &Path, key: &str, text: &str, look: bool) -> Result<Value, String> {
    let sent = Local {
        key: key.into(),
        text: text.into(),
        look,
    };
    let talk = || -> io::Result<Value> {
        let mut stream = UnixStream::connect(socket)?;
        let mut line = serde_json::to_vec(&sent)?;
        line.push(b'\n');
        stream.write_all(&line)?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        Ok(serde_json::from_str(&answer)?)
    };
    talk().map_err(|error| format!("the dashboard does not answer: {error}"))
}

/// Puts the words of a command line together again. Words with spaces get quotes.
pub fn line_of(words: &[String]) -> String {
    let quoted = |text: &str| {
        let plain = !text.is_empty() && !text.contains([' ', '\t', '\n', '"', '\\', '=']);
        if plain {
            text.to_string()
        } else {
            let text = text.replace('\\', "\\\\").replace('"', "\\\"");
            format!("\"{}\"", text.replace('\n', " "))
        }
    };
    let words = words.iter().map(|word| {
        let name = |c: char| c.is_ascii_lowercase() || c == '_';
        match word.split_once('=') {
            Some((name_of, value)) if !name_of.is_empty() && name_of.chars().all(name) => {
                format!("{name_of}={}", quoted(value))
            }
            _ => quoted(word),
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

const LOOK: &str = "dashboard_look";
const CHANGE: &str = "dashboard_change";

fn tools() -> Value {
    let one = |name: &str, about: &str, changes: bool| {
        json!({
            "name": name,
            "description": format!("{about}\n\n{}", help_text(changes)),
            "inputSchema": { "type": "object", "required": ["command"], "properties": {
                "command": { "type": "string", "description": "One command, with YAML on the lines after it if it needs some" },
            } },
            "annotations": { "readOnlyHint": !changes, "destructiveHint": changes },
        })
    };
    json!([
        one(
            LOOK,
            "Looks at this Linux server and its dashboards. Changes nothing.",
            false
        ),
        one(
            CHANGE,
            "Changes dashboards, and asks a person before it does anything to the server.",
            true
        ),
    ])
}

/// Answers one message of MCP. Nothing for messages that want no answer.
fn answer(message: &Value, run: &dyn Fn(&str, bool) -> Result<Value, String>) -> Option<Value> {
    let id = message.get("id").filter(|id| !id.is_null())?;
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => {
            let known = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = known.iter().find(|v| **v == asked).unwrap_or(&known[0]);
            Ok(json!({
                "protocolVersion": version, "capabilities": { "tools": {} },
                "serverInfo": { "name": "mainlib", "version": env!("CARGO_PKG_VERSION") },
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => {
            let look = match params["name"].as_str() {
                Some(LOOK) => Some(true),
                Some(CHANGE) => Some(false),
                _ => None,
            };
            match (look, params["arguments"]["command"].as_str()) {
                (Some(look), Some(command)) => {
                    let answer = run(command, look)
                        .unwrap_or_else(|error| json!({ "ok": false, "error": error }));
                    Ok(json!({
                        "content": [{ "type": "text", "text": answer.to_string() }],
                        "isError": answer["ok"] != true,
                    }))
                }
                (None, _) => Err((-32602, "There is no such tool")),
                _ => Err((-32602, "command is missing")),
            }
        }
        _ => Err((-32601, "This is not known here")),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, words)) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": words } })
        }
    })
}

/// Speaks MCP on standard input and output until the input ends.
pub fn mcp(socket: &Path, key: &str) -> Result<(), String> {
    let run = |command: &str, look: bool| send(socket, key, command, look);
    let mut out = io::stdout();
    for line in io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str(&line) {
            Ok(message) => answer(&message, &run),
            Err(_) => Some(json!({ "jsonrpc": "2.0", "id": null,
                "error": { "code": -32700, "message": "This is not JSON" } })),
        };
        if let Some(answer) = answer {
            writeln!(out, "{answer}")
                .and_then(|()| out.flush())
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_of_a_shell_become_one_command() {
        let line =
            |words: &[&str]| line_of(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
        assert_eq!(line(&["list", "containers"]), "list containers");
        assert_eq!(
            line(&[
                "do",
                "container.restart",
                "films",
                "why=It \"leaks\" memory"
            ]),
            "do container.restart films why=\"It \\\"leaks\\\" memory\""
        );
        assert_eq!(line(&["notify", "a = b"]), "notify \"a = b\"");
        assert_eq!(line(&["notify", "X=1", ""]), "notify \"X=1\" \"\"");
        assert_eq!(line(&["logs", "all", "lines=5"]), "logs all lines=5");
    }

    #[test]
    fn mcp_offers_two_tools_that_run_commands() {
        let run = |command: &str, look: bool| match command {
            "broken" => Err("no answer".to_string()),
            _ => Ok(json!({ "ok": look, "command": command })),
        };
        let ask = |method: &str, params: Value| {
            let message = json!({ "jsonrpc": "2.0", "id": 5, "method": method, "params": params });
            answer(&message, &run).unwrap()
        };
        let hello = ask("initialize", json!({ "protocolVersion": "2025-06-18" }));
        assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(hello["id"], 5);
        let newer = ask("initialize", json!({ "protocolVersion": "2099-01-01" }));
        assert_eq!(newer["result"]["protocolVersion"], "2025-11-25");
        let tools = ask("tools/list", json!({}))["result"]["tools"].clone();
        assert_eq!(tools[0]["annotations"]["readOnlyHint"], true);
        assert_eq!(tools[1]["annotations"]["readOnlyHint"], false);
        let call = |tool: &str, command: &str| {
            ask(
                "tools/call",
                json!({ "name": tool, "arguments": { "command": command } }),
            )
        };
        let good = call(LOOK, "state");
        assert_eq!(good["result"]["isError"], false);
        assert!(
            good["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("state")
        );
        assert_eq!(call(CHANGE, "state")["result"]["isError"], true);
        assert_eq!(call(LOOK, "broken")["result"]["isError"], true);
        assert_eq!(call("other", "state")["error"]["code"], -32602);
        assert_eq!(ask("explode", json!({}))["error"]["code"], -32601);
        assert_eq!(ask("ping", json!({}))["result"], json!({}));
        let quiet = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert_eq!(answer(&quiet, &run), None);
    }
}
