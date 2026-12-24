//! What can be sent to a live tile: every kind with its fields, checking an update, and putting
//! it into what the tile has. Plain functions, tested alone.

use serde_json::{Map, Value, json};

use crate::defaults::{LIVE_LINES, MOST_LIVE_ITEMS};

/// What a field takes.
#[derive(Clone, Copy, PartialEq)]
pub enum Field {
    Text,
    Number,
    Object,
    State,
    /// A list of short texts, replaced as a whole.
    Words,
    /// Numbers that are added to the ones before.
    Points,
    /// Lines that are added to the ones before.
    Log,
    /// Things with an `id` and these fields. The ones with a known `id` are changed.
    Items(&'static [&'static str]),
}

use Field::{Items, Log, Number, Object, Points, State, Text, Words};

pub struct Kind {
    pub name: &'static str,
    pub label: &'static str,
    pub required: &'static [&'static str],
    pub fields: &'static [(&'static str, Field)],
    /// An update to try, as JSON.
    pub example: &'static str,
}

/// To add a kind, add it here and draw it in `web/tiles/live/views.js`.
pub const KINDS: [Kind; 11] = [
    Kind {
        name: "text",
        label: "Text",
        required: &[],
        fields: &[("text", Text)],
        example: r#"{"text": "Deploy finished at 14:32.", "status": "done"}"#,
    },
    Kind {
        name: "number",
        label: "Number",
        required: &[],
        fields: &[("value", Number), ("unit", Text), ("change", Text)],
        example: r#"{"value": 42, "unit": "requests/s", "change": "up 6 since yesterday"}"#,
    },
    Kind {
        name: "progress",
        label: "Progress",
        required: &[],
        fields: &[("value", Number), ("max", Number), ("text", Text)],
        example: r#"{"value": 70, "max": 100, "text": "Copying archives"}"#,
    },
    Kind {
        name: "status",
        label: "Status list",
        required: &[],
        fields: &[("items", Items(&["id", "label", "status"]))],
        example: r#"{"items": [{"id": "api", "label": "API", "status": "running"}]}"#,
    },
    Kind {
        name: "table",
        label: "Table",
        required: &[],
        fields: &[
            ("columns", Words),
            ("rows", Items(&["id", "cells", "status"])),
        ],
        example: r#"{"columns": ["Branch", "Result"], "rows": [{"id": "main", "cells": ["main", "passed"], "status": "done"}]}"#,
    },
    Kind {
        name: "chart",
        label: "Chart",
        required: &[],
        fields: &[("points", Points), ("unit", Text)],
        example: r#"{"points": [12, 18, 15, 22]}"#,
    },
    Kind {
        name: "log",
        label: "Log feed",
        required: &[],
        fields: &[],
        example: r#"{"log": [{"text": "Something happened", "level": "info"}]}"#,
    },
    Kind {
        name: "checklist",
        label: "Checklist",
        required: &[],
        fields: &[("items", Items(&["id", "text", "done"]))],
        example: r#"{"items": [{"id": "dns", "text": "Move DNS", "done": true}]}"#,
    },
    Kind {
        name: "timeline",
        label: "Timeline",
        required: &[],
        fields: &[("events", Items(&["id", "text", "when", "status"]))],
        example: r#"{"events": [{"id": "cutover", "when": "16:00", "text": "Cutover", "status": "queued"}]}"#,
    },
    Kind {
        name: "html",
        label: "Custom HTML",
        required: &[],
        fields: &[("html", Text), ("data", Object)],
        example: r#"{"html": "<progress max=100></progress><script>onmessage = (e) => document.querySelector('progress').value = e.data.value</script>", "data": {"value": 64}}"#,
    },
    Kind {
        name: "agent",
        label: "Agent task",
        required: &["title", "status"],
        fields: &[
            ("summary", Text),
            ("progress", Number),
            ("usage", Object),
            ("agents", Items(&["id", "name", "status", "activity"])),
            (
                "tasks",
                Items(&[
                    "id", "title", "status", "parent", "agent", "progress", "detail",
                ]),
            ),
            (
                "questions",
                Items(&["id", "text", "options", "task", "agent"]),
            ),
        ],
        example: r#"{"title": "Move sign-in", "status": "running", "log": [{"agent": "coder", "text": "Hello"}]}"#,
    },
];

/// What every kind has.
const COMMON: [(&str, Field); 5] = [
    ("title", Text),
    ("status", State),
    ("stall_after", Number),
    ("links", Items(&["id", "label", "url"])),
    ("log", Log),
];

const STATES: [&str; 6] = [
    "queued",
    "running",
    "blocked",
    "done",
    "failed",
    "cancelled",
];
/// It goes no further.
const OVER: [&str; 3] = ["done", "failed", "cancelled"];
const LINE: [&str; 4] = ["text", "level", "agent", "task"];
const LEVELS: [&str; 3] = ["info", "warn", "error"];

/// What is wrong with an update, and where.
#[derive(Debug, PartialEq)]
pub struct Wrong {
    pub field: String,
    pub words: String,
}

fn wrong<T>(field: impl Into<String>, words: impl Into<String>) -> Result<T, Wrong> {
    Err(Wrong {
        field: field.into(),
        words: words.into(),
    })
}

pub fn find(name: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| kind.name == name)
}

/// The names of all kinds, for a hint.
pub fn names() -> String {
    KINDS.map(|kind| kind.name).join(", ")
}

/// Text, a number, yes or no: what a page can show as it is.
fn is_plain(value: &Value) -> bool {
    !value.is_object() && !value.is_array()
}

impl Kind {
    fn all(&self) -> impl Iterator<Item = &(&'static str, Field)> {
        self.fields.iter().chain(&COMMON)
    }

    /// The fields in words, for people who want to send something.
    pub fn described(&self) -> Vec<Value> {
        let words = |field: Field| match field {
            Text => "text".to_string(),
            Number => "number".into(),
            Object => "object".into(),
            State => STATES.join(", "),
            Words => "list of text".into(),
            Points => "list of numbers; always added".into(),
            Log => format!("list of {}; always added", LINE.join(", ")),
            Items(names) => format!("list of {}", names.join(", ")),
        };
        self.all()
            .map(|(name, field)| {
                json!({ "name": name, "takes": words(*field), "required": self.required.contains(name) })
            })
            .collect()
    }

    fn check(&self, name: &str, value: &Value) -> Result<Field, Wrong> {
        let Some((_, field)) = self.all().find(|(one, _)| *one == name) else {
            let names: Vec<_> = self.all().map(|(name, _)| *name).collect();
            let words = format!(
                "\"{name}\" is not a field of {} tiles. Use: {}.",
                self.label,
                names.join(", ")
            );
            return wrong(name, words);
        };
        if value.is_null() {
            if self.required.contains(&name) {
                let words = format!("\"{name}\" is required and cannot be cleared.");
                return wrong(name, words);
            }
            return Ok(*field);
        }
        let list = value.as_array();
        let fine = match field {
            Text => value.is_string(),
            Number => value.is_number(),
            Object => value.is_object(),
            State => {
                state(name, value)?;
                true
            }
            Words => list.is_some_and(|list| list.iter().all(is_plain)),
            Points => list.is_some_and(|list| list.iter().all(Value::is_number)),
            Log | Items(_) => list.is_some(),
        };
        if !fine {
            let kind = match field {
                Text => "text",
                Number => "a number",
                Object => "an object",
                Words => "a list of text",
                Points => "a list of numbers",
                State | Log | Items(_) => "a list",
            };
            return wrong(name, format!("\"{name}\" must be {kind}."));
        }
        let rows = list.into_iter().flatten().enumerate();
        match field {
            Log => rows.into_iter().try_for_each(|(i, line)| {
                let at = |field: &str| format!("log[{i}].{field}");
                if !line["text"].is_string() {
                    return wrong(at("text"), "Each log line needs \"text\".");
                }
                let entries = line.as_object().into_iter().flatten();
                for (field, value) in entries {
                    if !LINE.contains(&&**field) || !is_plain(value) {
                        let words = format!("A log line has {}.", LINE.join(", "));
                        return wrong(at(field), words);
                    }
                }
                match &line["level"] {
                    Value::Null => Ok(()),
                    level if LEVELS.iter().any(|one| level == one) => Ok(()),
                    _ => wrong(at("level"), format!("Use one of {}.", LEVELS.join(", "))),
                }
            })?,
            Items(known) => rows
                .into_iter()
                .try_for_each(|(i, item)| check_item(name, i, item, known))?,
            _ => {}
        }
        Ok(*field)
    }

    /// Checks an update and puts it into `data`. `replace` starts again from nothing. If there is
    /// a mistake, nothing changes.
    pub fn apply(
        &self,
        data: &mut Map<String, Value>,
        update: Map<String, Value>,
        replace: bool,
        now: u64,
    ) -> Result<(), Wrong> {
        if replace
            && let Some(missing) = self
                .required
                .iter()
                .find(|name| update.get(**name).is_none_or(Value::is_null))
        {
            return wrong(*missing, format!("\"{missing}\" is required."));
        }
        let fields: Result<Vec<_>, _> = update
            .iter()
            .map(|(name, value)| self.check(name, value))
            .collect();
        let mut next = if replace { Map::new() } else { data.clone() };
        for (field, (name, value)) in fields?.into_iter().zip(update) {
            if value.is_null() {
                next.remove(&name);
                continue;
            }
            let old = next.remove(&name);
            let new = match (field, value) {
                (Points, Value::Array(new)) => added(old, new),
                (Log, Value::Array(mut new)) => {
                    for line in &mut new {
                        line["at"] = now.into();
                    }
                    added(old, new)
                }
                (Items(_), Value::Array(new)) => {
                    let items = merged(old, new);
                    if items.len() > MOST_LIVE_ITEMS {
                        let words = format!("\"{name}\" can have at most {MOST_LIVE_ITEMS} items.");
                        return wrong(name, words);
                    }
                    items.into()
                }
                (Object, Value::Object(new)) => {
                    let mut object = match old {
                        Some(Value::Object(old)) => old,
                        _ => Map::new(),
                    };
                    object.extend(new);
                    object.into()
                }
                (_, value) => value,
            };
            next.insert(name, new);
        }
        *data = next;
        Ok(())
    }
}

fn state(field: &str, value: &Value) -> Result<(), Wrong> {
    if STATES.iter().any(|state| value == state) {
        return Ok(());
    }
    wrong(field, format!("Use one of {}.", STATES.join(", ")))
}

fn check_item(list: &str, i: usize, item: &Value, known: &[&str]) -> Result<(), Wrong> {
    let at = |field: &str| format!("{list}[{i}].{field}");
    let Some(entries) = item.as_object().filter(|_| item["id"].is_string()) else {
        return wrong(at("id"), "Each item needs a text \"id\".");
    };
    for (field, value) in entries {
        match &**field {
            "remove" => {}
            name if !known.contains(&name) => {
                let words = format!("\"{name}\" is not a field of {list}.");
                return wrong(at(name), words);
            }
            _ if value.is_null() => {}
            "status" => state(&at("status"), value)?,
            "options" | "cells" => {
                if !value
                    .as_array()
                    .is_some_and(|list| list.iter().all(is_plain))
                {
                    return wrong(at(field), format!("\"{field}\" must be a list of text."));
                }
            }
            "progress" if !value.is_number() => {
                return wrong(at(field), "\"progress\" must be a number.");
            }
            _ if !is_plain(value) => {
                return wrong(at(field), format!("\"{field}\" must be text."));
            }
            _ => {}
        }
    }
    Ok(())
}

/// The newest of a list that only grows.
fn added(old: Option<Value>, new: Vec<Value>) -> Value {
    let mut all = match old {
        Some(Value::Array(old)) => old,
        _ => Vec::new(),
    };
    all.extend(new);
    let first = all.len().saturating_sub(LIVE_LINES);
    all.split_off(first).into()
}

fn merged(old: Option<Value>, new: Vec<Value>) -> Vec<Value> {
    let mut all = match old {
        Some(Value::Array(old)) => old,
        _ => Vec::new(),
    };
    for item in new {
        let Value::Object(mut item) = item else {
            continue;
        };
        let at = all
            .iter()
            .position(|one| Some(&one["id"]) == item.get("id"));
        let remove = item.remove("remove") == Some(true.into());
        match at {
            Some(at) if remove => {
                all.remove(at);
            }
            Some(at) => {
                if let Some(old) = all[at].as_object_mut() {
                    old.extend(item);
                    old.retain(|_, value| !value.is_null());
                }
            }
            None if remove => {}
            None => {
                item.retain(|_, value| !value.is_null());
                all.push(item.into());
            }
        }
    }
    all
}

/// Whether what the tile shows has come to its end.
pub fn is_over(data: &Map<String, Value>) -> bool {
    let state = data.get("status").and_then(Value::as_str);
    state.is_some_and(|state| OVER.contains(&state))
}

/// What a script or a web address said, as an update. Plain text will do for a tile that shows
/// text, and a plain number for one that shows numbers.
pub fn read(kind: &Kind, said: &str) -> Result<Map<String, Value>, String> {
    let said = said.trim();
    let one = |name: &str, value: Value| Map::from_iter([(name.to_string(), value)]);
    if let Ok(Value::Object(update)) = serde_json::from_str(said) {
        return Ok(update);
    }
    let number = said.parse::<f64>().ok().filter(|n| n.is_finite());
    match (kind.name, number) {
        ("text", _) => Ok(one("text", said.into())),
        ("number" | "progress", Some(number)) => Ok(one("value", number.into())),
        ("chart", Some(number)) => Ok(one("points", json!([number]))),
        _ if said.is_empty() => Err("It said nothing.".into()),
        _ => Err("What it said is not a JSON object.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(kind: &str, data: &mut Map<String, Value>, update: Value) -> Result<(), String> {
        let Value::Object(update) = update else {
            panic!("an update is an object")
        };
        let sent = find(kind).unwrap().apply(data, update, false, 7);
        sent.map_err(|wrong| format!("{}: {}", wrong.field, wrong.words))
    }

    #[test]
    fn every_example_can_be_sent() {
        for kind in &KINDS {
            let mut data = Map::new();
            let example = serde_json::from_str(kind.example).unwrap();
            send(kind.name, &mut data, example).unwrap();
            assert!(!data.is_empty(), "{}", kind.name);
        }
    }

    #[test]
    fn what_is_left_out_stays_and_null_clears() {
        let mut data = Map::new();
        send(
            "number",
            &mut data,
            json!({ "value": 4, "unit": "jobs", "title": "Queue" }),
        )
        .unwrap();
        send("number", &mut data, json!({ "value": 5, "unit": null })).unwrap();
        assert_eq!(json!(data), json!({ "value": 5, "title": "Queue" }));
        let update = json!({ "value": 1 }).as_object().unwrap().clone();
        find("number")
            .unwrap()
            .apply(&mut data, update, true, 7)
            .unwrap();
        assert_eq!(json!(data), json!({ "value": 1 }));
    }

    #[test]
    fn items_match_by_their_id() {
        let mut data = Map::new();
        let first = json!({ "items": [
            { "id": "a", "text": "One", "done": false }, { "id": "b", "text": "Two" }, { "id": "c", "remove": true },
        ] });
        send("checklist", &mut data, first).unwrap();
        let next = json!({ "items": [
            { "id": "a", "done": true, "text": null }, { "id": "b", "remove": true }, { "id": "d", "text": "Four", "done": null },
        ] });
        send("checklist", &mut data, next).unwrap();
        assert_eq!(
            data["items"],
            json!([{ "id": "a", "done": true }, { "id": "d", "text": "Four" }])
        );
        let many: Vec<_> = (0..=MOST_LIVE_ITEMS)
            .map(|n| json!({ "id": n.to_string() }))
            .collect();
        let error = send("checklist", &mut data, json!({ "items": many }));
        assert!(error.unwrap_err().starts_with("items: "));
        assert_eq!(data["items"].as_array().unwrap().len(), 2, "all or nothing");
        send("checklist", &mut data, json!({ "items": many[1..] })).unwrap_err();
    }

    #[test]
    fn lines_and_points_are_added_and_the_oldest_go() {
        let mut data = Map::new();
        for n in 0..3 {
            let points = vec![n; LIVE_LINES / 2];
            send(
                "chart",
                &mut data,
                json!({ "points": points, "log": [{ "text": n.to_string(), "level": "warn" }] }),
            )
            .unwrap();
        }
        let points = data["points"].as_array().unwrap();
        assert_eq!(points.len(), LIVE_LINES);
        assert_eq!((&points[0], points.last()), (&json!(1), Some(&json!(2))));
        assert_eq!(
            data["log"][2],
            json!({ "text": "2", "level": "warn", "at": 7 })
        );
        send("html", &mut data, json!({ "data": { "a": 1, "b": 1 } })).unwrap();
        send("html", &mut data, json!({ "data": { "b": 2 } })).unwrap();
        assert_eq!(data["data"], json!({ "a": 1, "b": 2 }));
    }

    #[test]
    fn mistakes_name_their_field_and_change_nothing() {
        let mut data = Map::from_iter([("title".to_string(), json!("Before"))]);
        for (kind, update, field) in [
            ("text", json!({ "title": "After", "value": 1 }), "value"),
            ("text", json!({ "text": 1 }), "text"),
            ("text", json!({ "status": "fine" }), "status"),
            ("text", json!({ "stall_after": "1" }), "stall_after"),
            ("text", json!({ "links": "x" }), "links"),
            (
                "text",
                json!({ "links": [{ "label": "x" }] }),
                "links[0].id",
            ),
            (
                "text",
                json!({ "links": [{ "id": "a" }, { "id": 1 }] }),
                "links[1].id",
            ),
            (
                "text",
                json!({ "links": [{ "id": "a", "to": "x" }] }),
                "links[0].to",
            ),
            (
                "text",
                json!({ "links": [{ "id": "a", "url": {} }] }),
                "links[0].url",
            ),
            (
                "text",
                json!({ "log": [{ "level": "info" }] }),
                "log[0].text",
            ),
            ("text", json!({ "log": ["x"] }), "log[0].text"),
            (
                "text",
                json!({ "log": [{ "text": "x", "level": "bad" }] }),
                "log[0].level",
            ),
            (
                "text",
                json!({ "log": [{ "text": "x", "at": 5 }] }),
                "log[0].at",
            ),
            (
                "text",
                json!({ "log": [{ "text": "x", "agent": [] }] }),
                "log[0].agent",
            ),
            ("html", json!({ "data": [] }), "data"),
            ("table", json!({ "columns": [{}] }), "columns"),
            (
                "table",
                json!({ "rows": [{ "id": "a", "cells": "x" }] }),
                "rows[0].cells",
            ),
            (
                "table",
                json!({ "rows": [{ "id": "a", "cells": [[]] }] }),
                "rows[0].cells",
            ),
            (
                "table",
                json!({ "rows": [{ "id": "a", "status": 1 }] }),
                "rows[0].status",
            ),
            ("chart", json!({ "points": [1, "2"] }), "points"),
            ("agent", json!({ "title": null }), "title"),
            (
                "agent",
                json!({ "tasks": [{ "id": "a", "progress": "1" }] }),
                "tasks[0].progress",
            ),
        ] {
            let error = send(kind, &mut data, update).unwrap_err();
            assert!(error.starts_with(&format!("{field}: ")), "{error}");
        }
        assert_eq!(json!(data), json!({ "title": "Before" }));
        let agent = find("agent").unwrap();
        let half = json!({ "title": "x" }).as_object().unwrap().clone();
        let missing = agent.apply(&mut data, half, true, 7).unwrap_err();
        assert_eq!(missing.field, "status");
    }

    #[test]
    fn plain_answers_of_scripts_are_understood() {
        let read = |kind, said| read(find(kind).unwrap(), said).map(Value::Object);
        assert_eq!(read("text", " hello\n"), Ok(json!({ "text": "hello" })));
        assert_eq!(read("number", "4.5\n"), Ok(json!({ "value": 4.5 })));
        assert_eq!(read("chart", "3"), Ok(json!({ "points": [3.0] })));
        assert_eq!(read("table", r#"{"rows":[]}"#), Ok(json!({ "rows": [] })));
        assert!(read("number", "many").is_err());
        assert!(read("table", "").unwrap_err().contains("nothing"));
    }

    #[test]
    fn some_states_are_the_end() {
        let over = |state| is_over(&Map::from_iter([("status".to_string(), json!(state))]));
        assert!(over("done") && over("failed") && over("cancelled"));
        assert!(!over("running") && !is_over(&Map::new()));
    }

    #[test]
    fn the_fields_are_described() {
        let all = find("agent").unwrap().described();
        assert_eq!(
            all[0],
            json!({ "name": "summary", "takes": "text", "required": false })
        );
        assert_eq!(all[6]["required"], true);
        assert_eq!(all.last().unwrap()["name"], "log");
    }
}
