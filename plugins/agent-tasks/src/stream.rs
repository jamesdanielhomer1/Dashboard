//! Reads what Claude's program prints: one line of JSON for each thing that happens.

use serde_json::Value;

use crate::record::{Tokens, line};

/// The parts that matter here. Everything else in the stream is left out.
#[derive(Debug, PartialEq)]
pub enum Heard {
    /// More of the answer, or of its thinking, as it is written.
    Text(String),
    Thinking(String),
    /// A block of the answer is complete.
    BlockEnd,
    /// A tool is about to run. `helper`: a helper agent runs it, not the agent itself.
    Tool {
        id: String,
        name: String,
        input: Value,
        helper: bool,
    },
    ToolDone {
        id: String,
        failed: bool,
        text: String,
    },
    /// The run is over. `cost` is the total of the whole conversation, in US dollars.
    End {
        problem: Option<Problem>,
        cost: f64,
        tokens: Tokens,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// The spending limit was reached.
    Limit,
    Other(String),
}

/// What one line says. A line that is not understood says nothing.
pub fn hear(text: &str) -> Vec<Heard> {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let own = value["parent_tool_use_id"].is_null();
    match value["type"].as_str() {
        Some("stream_event") if own => partial(&value["event"]).into_iter().collect(),
        Some("assistant") => blocks(&value)
            .filter(|b| b["type"] == "tool_use")
            .map(|b| Heard::Tool {
                id: string(&b["id"]),
                name: string(&b["name"]),
                input: b["input"].clone(),
                helper: !own,
            })
            .collect(),
        Some("user") => blocks(&value)
            .filter(|b| b["type"] == "tool_result")
            .map(|b| Heard::ToolDone {
                id: string(&b["tool_use_id"]),
                failed: b["is_error"] == true,
                text: plain(&b["content"]),
            })
            .collect(),
        Some("result") => vec![end(&value)],
        _ => Vec::new(),
    }
}

fn string(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn blocks(value: &Value) -> impl Iterator<Item = &Value> {
    value["message"]["content"].as_array().into_iter().flatten()
}

fn partial(event: &Value) -> Option<Heard> {
    match event["type"].as_str()? {
        "content_block_delta" => match event["delta"]["type"].as_str()? {
            "text_delta" => Some(Heard::Text(string(&event["delta"]["text"]))),
            "thinking_delta" => Some(Heard::Thinking(string(&event["delta"]["thinking"]))),
            _ => None,
        },
        "content_block_stop" => Some(Heard::BlockEnd),
        _ => None,
    }
}

/// The text of a tool's result, which is a string or a list of blocks.
fn plain(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_string();
    }
    let parts = content.as_array().into_iter().flatten();
    let texts: Vec<_> = parts.filter_map(|p| p["text"].as_str()).collect();
    texts.join("\n")
}

fn end(value: &Value) -> Heard {
    let usage = &value["usage"];
    let count = |name: &str| usage[name].as_u64().unwrap_or(0);
    let problem = match value["subtype"].as_str() {
        Some("error_max_budget_usd") => Some(Problem::Limit),
        Some("success") if value["is_error"] != true => None,
        _ => {
            let errors = value["errors"].as_array().into_iter().flatten();
            let mut words: Vec<_> = errors.filter_map(Value::as_str).collect();
            words.extend(value["result"].as_str());
            Some(Problem::Other(match words.is_empty() {
                true => "Claude's program stopped with an error".into(),
                false => words.join(". "),
            }))
        }
    };
    Heard::End {
        problem,
        cost: value["total_cost_usd"].as_f64().unwrap_or(0.0),
        tokens: Tokens {
            input: count("input_tokens")
                + count("cache_creation_input_tokens")
                + count("cache_read_input_tokens"),
            output: count("output_tokens"),
        },
    }
}

/// A path as short as it can be: relative to the folder the agent works in.
fn short<'a>(path: &'a str, folder: &str) -> &'a str {
    let inside = path.strip_prefix(folder).and_then(|p| p.strip_prefix('/'));
    inside.unwrap_or(path)
}

/// What a tool does, in words: while it runs, and afterwards.
pub fn in_words(name: &str, input: &Value, folder: &str) -> (String, String) {
    let field = |key: &str| input[key].as_str().unwrap_or_default();
    let path = short(field("file_path"), folder);
    let (now, then, what) = match name {
        "Read" => ("Reading", "Read", path),
        "Edit" | "MultiEdit" => ("Editing", "Edited", path),
        "Write" => ("Writing", "Wrote", path),
        "NotebookEdit" => ("Editing", "Edited", short(field("notebook_path"), folder)),
        "Bash" => ("Running", "Ran", field("command")),
        "Glob" => ("Looking for", "Looked for", field("pattern")),
        "Grep" => ("Searching for", "Searched for", field("pattern")),
        "WebSearch" => (
            "Searching the web for",
            "Searched the web for",
            field("query"),
        ),
        "WebFetch" => ("Reading", "Read", field("url")),
        "Task" | "Agent" => (
            "A helper works on",
            "A helper worked on",
            field("description"),
        ),
        "AskUserQuestion" => ("Asking you", "Asked you", ""),
        _ => ("Using", "Used", name.rsplit("__").next().unwrap_or(name)),
    };
    let say = |verb: &str| line(&format!("{verb} {what}"));
    (say(now), say(then))
}

/// Whether a tool can have changed files.
pub fn changes_files(name: &str) -> bool {
    matches!(
        name,
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" | "Bash" | "Task" | "Agent"
    )
}

/// What a permission is about: a title, and the exact command or change.
pub fn wish(name: &str, input: &Value, folder: &str) -> (String, String, String) {
    let field = |key: &str| input[key].as_str().unwrap_or_default();
    let path = short(field("file_path"), folder);
    let lines = |mark: char, text: &str| {
        let lines = text.lines().map(|l| format!("{mark}{l}\n"));
        lines.collect::<String>()
    };
    let every = |what: &str| format!("Always allow {what} for this agent");
    match name {
        "Bash" => (
            match field("description") {
                "" => "Run a command".into(),
                about => line(about),
            },
            field("command").to_string(),
            "Always allow this exact command for this agent".into(),
        ),
        "Write" => (
            format!("Write {path}"),
            lines('+', field("content")),
            every("writing files"),
        ),
        "Edit" => (
            format!("Change {path}"),
            lines('-', field("old_string")) + &lines('+', field("new_string")),
            every("changing files"),
        ),
        "WebFetch" => (
            "Read a web page".into(),
            field("url").into(),
            every("reading web pages"),
        ),
        "WebSearch" => (
            "Search the web".into(),
            field("query").into(),
            every("web searches"),
        ),
        _ => (
            format!("Use {}", name.replace("__", " ").trim_start_matches("mcp ")),
            serde_json::to_string_pretty(input).unwrap_or_default(),
            every("this tool"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(value: Value) -> Heard {
        let mut heard = hear(&value.to_string());
        assert_eq!(heard.len(), 1, "{value}");
        heard.remove(0)
    }

    #[test]
    fn text_and_thinking_arrive_in_pieces() {
        let piece = |delta: Value| {
            json!({ "type": "stream_event", "parent_tool_use_id": null,
                    "event": { "type": "content_block_delta", "delta": delta } })
        };
        assert_eq!(
            one(piece(json!({ "type": "text_delta", "text": "Hel" }))),
            Heard::Text("Hel".into())
        );
        assert_eq!(
            one(piece(json!({ "type": "thinking_delta", "thinking": "Hm" }))),
            Heard::Thinking("Hm".into())
        );
        let mut helper = piece(json!({ "type": "text_delta", "text": "x" }));
        helper["parent_tool_use_id"] = "t1".into();
        assert!(hear(&helper.to_string()).is_empty());
        let stop = json!({ "type": "stream_event", "event": { "type": "content_block_stop" } });
        assert_eq!(one(stop), Heard::BlockEnd);
        for other in [
            "",
            "not json",
            "{}",
            r#"{"type":"system","subtype":"init"}"#,
        ] {
            assert!(hear(other).is_empty());
        }
    }

    #[test]
    fn tools_and_their_results_are_found() {
        let tool = json!({ "type": "assistant", "parent_tool_use_id": "t0", "message": { "content": [
            { "type": "text", "text": "I look" },
            { "type": "tool_use", "id": "t1", "name": "Read", "input": { "file_path": "/a" } },
        ]}});
        assert_eq!(
            one(tool),
            Heard::Tool {
                id: "t1".into(),
                name: "Read".into(),
                input: json!({ "file_path": "/a" }),
                helper: true
            }
        );
        let done = |content: Value, failed: bool| {
            json!({ "type": "user", "message": { "content": [
                { "type": "tool_result", "tool_use_id": "t1", "content": content, "is_error": failed },
            ]}})
        };
        let is = |text: &str, failed| Heard::ToolDone {
            id: "t1".into(),
            failed,
            text: text.into(),
        };
        assert_eq!(one(done("No".into(), true)), is("No", true));
        let list = json!([{ "type": "text", "text": "a" }, { "type": "text", "text": "b" }]);
        assert_eq!(one(done(list, false)), is("a\nb", false));
    }

    #[test]
    fn the_end_says_what_it_cost_and_what_went_wrong() {
        let end = |subtype: &str, extra: Value| {
            let mut value = json!({ "type": "result", "subtype": subtype, "is_error": false,
                "total_cost_usd": 0.5, "usage": { "input_tokens": 1,
                "cache_creation_input_tokens": 10, "cache_read_input_tokens": 100,
                "output_tokens": 7 } });
            for (key, new) in extra.as_object().unwrap() {
                value[key] = new.clone();
            }
            match one(value) {
                Heard::End {
                    problem,
                    cost,
                    tokens,
                } => {
                    assert_eq!((cost, tokens.input, tokens.output), (0.5, 111, 7));
                    problem
                }
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(end("success", json!({ "result": "Fine" })), None);
        assert_eq!(end("error_max_budget_usd", json!({})), Some(Problem::Limit));
        assert_eq!(
            end(
                "success",
                json!({ "is_error": true, "result": "API Error: 401" })
            ),
            Some(Problem::Other("API Error: 401".into()))
        );
        assert_eq!(
            end(
                "error_during_execution",
                json!({ "errors": ["No such chat"] })
            ),
            Some(Problem::Other("No such chat".into()))
        );
        assert!(matches!(end("odd", json!({})), Some(Problem::Other(words)) if !words.is_empty()));
    }

    #[test]
    fn tools_are_told_in_words() {
        let words = |name: &str, input: Value| in_words(name, &input, "/home/alex/app");
        let read = words("Read", json!({ "file_path": "/home/alex/app/src/a.rs" }));
        assert_eq!(read, ("Reading src/a.rs".into(), "Read src/a.rs".into()));
        let far = words("Edit", json!({ "file_path": "/home/alex/apple.rs" }));
        assert_eq!(far.1, "Edited /home/alex/apple.rs");
        assert_eq!(
            words("Bash", json!({ "command": "ls\n-l" })).0,
            "Running ls -l"
        );
        assert_eq!(words("mcp__github__list", json!({})).1, "Used list");
        assert!(changes_files("Bash") && changes_files("Write") && !changes_files("Read"));
    }

    #[test]
    fn each_tool_has_words_of_its_own() {
        let input = json!({ "notebook_path": "/app/a.ipynb", "pattern": "door", "query": "keys",
            "url": "https://example.org", "description": "tests" });
        for (name, words) in [
            ("NotebookEdit", "Edited a.ipynb"),
            ("Glob", "Looked for door"),
            ("Grep", "Searched for door"),
            ("WebSearch", "Searched the web for keys"),
            ("WebFetch", "Read https://example.org"),
            ("Task", "A helper worked on tests"),
            ("Agent", "A helper worked on tests"),
            ("mcp__db__query", "Used query"),
        ] {
            assert_eq!(in_words(name, &input, "/app").1, words);
        }
        assert_eq!(
            in_words("AskUserQuestion", &input, "/app").1.trim(),
            "Asked you"
        );
    }

    #[test]
    fn a_wish_shows_the_exact_command_or_change() {
        let (title, detail, always) = wish(
            "Bash",
            &json!({ "command": "rm -rf build", "description": "Clean up" }),
            "/p",
        );
        assert_eq!(
            (title.as_str(), detail.as_str()),
            ("Clean up", "rm -rf build")
        );
        assert!(always.contains("exact command"));
        assert_eq!(
            wish("Bash", &json!({ "command": "ls" }), "/p").0,
            "Run a command"
        );
        let edit = json!({ "file_path": "/p/a", "old_string": "one\ntwo", "new_string": "three" });
        let (title, detail, _) = wish("Edit", &edit, "/p");
        assert_eq!(
            (title.as_str(), detail.as_str()),
            ("Change a", "-one\n-two\n+three\n")
        );
        assert_eq!(wish("Write", &json!({ "content": "x" }), "/p").1, "+x\n");
        assert_eq!(
            wish("WebFetch", &json!({ "url": "https://x" }), "/p").1,
            "https://x"
        );
        let (title, detail, _) = wish("mcp__git__push", &json!({ "to": "main" }), "/p");
        assert_eq!(title, "Use git push");
        assert!(detail.contains("\"main\""));
    }
}
