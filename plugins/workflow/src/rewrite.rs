//! Puts a changed workflow back into its file while keeping the person's own text: lines that
//! did not change stay as they are, and a comment stays with the card or setting below it.
//!
//! The result is always read again. If it does not say exactly what was asked, nothing is
//! changed and the person is told to edit the text instead.

use std::collections::HashMap;

use mainlib::dashboards::yaml::{Data, Item, Key, Mistake, read};
use serde_json::{Map, Value};

use crate::workflow::{Workflow, parse};

/// Longest list that is written on one line.
const LINE: usize = 80;

/// The file for `new`. `old` is the text it had, or nothing for a new file.
pub fn rewrite(old: Option<&str>, new: &Workflow) -> Result<String, Mistake> {
    let Some(text) = old else {
        return Ok(write(new));
    };
    let before = parse(text)?;
    if before == *new {
        return Ok(text.to_string());
    }
    let item = read(text)?;
    // A renamed card can break a line that names it by its name. The second try writes the
    // ids of all cards and lines.
    for every_id in [false, true] {
        let made = Old::new(text, &item, &before, every_id).put(new);
        if parse(&made).is_ok_and(|after| after == *new) {
            return Ok(made);
        }
    }
    let words = "this file is written in a way that only you can change; edit the text instead";
    Err(Mistake::new(1, words))
}

fn write(new: &Workflow) -> String {
    let mut lines = entry("name", &Value::from(new.name.as_str()), 0);
    if !new.description.is_empty() {
        lines.extend(entry("description", &new.description.as_str().into(), 0));
    }
    lines.extend(write_cards(new));
    lines.join("\n") + "\n"
}

fn write_cards(new: &Workflow) -> Vec<String> {
    if new.cards.is_empty() {
        return vec!["cards: []".into()];
    }
    let cards = new
        .cards
        .iter()
        .flat_map(|card| dashed(&entries_of(card), 2));
    std::iter::once("cards:".to_string()).chain(cards).collect()
}

type Entries = Vec<(String, Value)>;

fn entries_of(card: &crate::workflow::Card) -> Entries {
    let entries = card.entries().into_iter();
    entries
        .map(|(key, value)| (key.to_string(), value))
        .collect()
}

/// One item of a list, with its dash at `indent`.
fn dashed(entries: &Entries, indent: usize) -> Vec<String> {
    let lines = entries
        .iter()
        .flat_map(|(key, value)| entry(key, value, indent + 2));
    with_dash(lines.collect(), indent)
}

/// Puts a dash before the first line that is not a comment.
fn with_dash(mut lines: Vec<String>, indent: usize) -> Vec<String> {
    if let Some(first) = lines.iter_mut().find(|line| !is_free(line))
        && first.is_char_boundary(indent + 1)
        && indent_of(first) > indent
    {
        first.replace_range(indent..=indent, "-");
    }
    lines
}

/// `key: value` as lines.
fn entry(key: &str, value: &Value, indent: usize) -> Vec<String> {
    let pad = " ".repeat(indent);
    match value {
        Value::Object(map) if !map.is_empty() => {
            let inner = map
                .iter()
                .flat_map(|(key, value)| entry(key, value, indent + 2));
            std::iter::once(format!("{pad}{key}:"))
                .chain(inner)
                .collect()
        }
        Value::Array(list) => {
            let words: Vec<_> = list.iter().map(|value| scalar(value, true)).collect();
            let line = format!("{pad}{key}: [{}]", words.join(", "));
            if line.len() <= LINE || list.iter().all(Value::is_number) {
                return vec![line];
            }
            let items = list
                .iter()
                .map(|value| format!("{pad}  - {}", scalar(value, false)));
            std::iter::once(format!("{pad}{key}:"))
                .chain(items)
                .collect()
        }
        Value::String(text) if fits_block(text) => {
            let mark = if text.ends_with('\n') { "|" } else { "|-" };
            let inner = text.lines().map(|line| match line {
                "" => String::new(),
                line => format!("{pad}  {line}"),
            });
            std::iter::once(format!("{pad}{key}: {mark}"))
                .chain(inner)
                .collect()
        }
        value => vec![format!("{pad}{key}: {}", scalar(value, false))],
    }
}

/// Whether a text of several lines can be written as it is, below a `|`.
fn fits_block(text: &str) -> bool {
    let odd = |line: &str| !line.is_empty() && line.trim().is_empty();
    text.trim_end_matches('\n').contains('\n')
        && !text.starts_with([' ', '\t', '\n'])
        && !text.ends_with("\n\n")
        && !text.contains('\r')
        && !text.lines().any(odd)
}

/// A value on one line. Text gets quotes unless it is plainly text.
fn scalar(value: &Value, in_list: bool) -> String {
    const WORDS: [&str; 12] = [
        "true", "false", "yes", "no", "on", "off", "null", "y", "n", "nan", "inf", "infinity",
    ];
    let Value::String(text) = value else {
        return value.to_string();
    };
    let plain = |c: char| c.is_alphanumeric() || " _./()-".contains(c) || (c == ',' && !in_list);
    if text.starts_with(char::is_alphabetic)
        && !text.ends_with(' ')
        && text.chars().all(plain)
        && !WORDS.contains(&text.to_lowercase().as_str())
    {
        return text.clone();
    }
    value.to_string()
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// Whether it is empty or only a comment.
fn is_free(line: &str) -> bool {
    let line = line.trim_start();
    line.is_empty() || line.starts_with('#')
}

/// The comment at the end of a line, with the spaces before it.
fn comment(line: &str) -> &str {
    let mut quote = None;
    let mut before = ' ';
    for (at, c) in line.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if (c == '"' || c == '\'') && " [,".contains(before) => quote = Some(c),
            None if c == '#' && before == ' ' => return &line[line[..at].trim_end().len()..],
            None => {}
        }
        before = c;
    }
    ""
}

/// One entry of a map in the file: the lines above it that belong to it, and its own.
struct Part<'a> {
    key: &'a Key,
    item: &'a Item,
    first: usize,
    /// Lines of the file, counted from 0. The second one is not part of it.
    start: usize,
    end: usize,
}

struct Old<'a> {
    lines: Vec<&'a str>,
    item: &'a Item,
    before: &'a Workflow,
    every_id: bool,
}

impl<'a> Old<'a> {
    fn new(text: &'a str, item: &'a Item, before: &'a Workflow, every_id: bool) -> Self {
        Self {
            lines: text.lines().collect(),
            item,
            before,
            every_id,
        }
    }

    /// Splits lines among things that each start on their own line. Comments above one belong
    /// to it. Gives where the comments start, where it starts, and where it ends.
    fn split(&self, starts: &[usize], from: usize, end: usize) -> Option<Vec<[usize; 3]>> {
        let in_order = starts.windows(2).all(|pair| pair[0] < pair[1]);
        if !in_order || starts.first()? < &from || starts.last()? >= &end {
            return None;
        }
        // Comments at the end belong to what comes after
        let free_above = |mut line: usize, least: usize| {
            while line > least && is_free(self.lines[line - 1]) {
                line -= 1;
            }
            line
        };
        let mut made = Vec::new();
        for (i, &start) in starts.iter().enumerate() {
            let above = if i == 0 {
                from
            } else {
                free_above(start, starts[i - 1] + 1)
            };
            let until = starts.get(i + 1).copied().unwrap_or(end);
            made.push([above, start, free_above(until, start + 1)]);
        }
        Some(made)
    }

    /// The entries of a map that has one entry on each line.
    fn parts(&self, item: &'a Item, from: usize, end: usize) -> Option<Vec<Part<'a>>> {
        let Data::Map(entries) = &item.data else {
            return None;
        };
        let starts: Vec<_> = entries
            .iter()
            .map(|(key, _)| key.line.wrapping_sub(1))
            .collect();
        let places = self.split(&starts, from, end)?.into_iter();
        let parts = entries.iter().zip(places);
        let part = |((key, item), [first, start, end]): (&'a (Key, Item), [usize; 3])| Part {
            key,
            item,
            first,
            start,
            end,
        };
        Some(parts.map(part).collect())
    }

    fn own(&self, from: usize, end: usize) -> Vec<String> {
        self.lines[from..end]
            .iter()
            .map(|line| line.to_string())
            .collect()
    }

    /// The whole file with the new content.
    fn put(&self, new: &Workflow) -> String {
        let count = self.lines.len();
        // A file such as {name: A} is written afresh
        let parts = self.parts(self.item, 0, count);
        let parts = parts.filter(|parts| parts.iter().all(|part| part.key.column == 1));
        let Some(parts) = parts else {
            return write(new);
        };
        let mut made = Vec::new();
        let mut seen = Vec::new();
        for part in &parts {
            made.extend(self.own(part.first, part.start));
            seen.push(part.key.name.as_str());
            let (old, new_text) = match part.key.name.as_str() {
                "name" => (&self.before.name, &new.name),
                "description" => (&self.before.description, &new.description),
                "cards" if self.before.cards != new.cards || self.every_id => {
                    made.extend(self.cards(part, new));
                    continue;
                }
                _ => {
                    made.extend(self.own(part.start, part.end));
                    continue;
                }
            };
            if old == new_text {
                made.extend(self.own(part.start, part.end));
            } else {
                made.extend(self.changed(part, &new_text.as_str().into()));
            }
        }
        let rest = parts.last().map_or(count, |part| part.end);
        if !seen.contains(&"description") && !new.description.is_empty() {
            made.extend(entry("description", &new.description.as_str().into(), 0));
        }
        if !seen.contains(&"cards") && !new.cards.is_empty() {
            made.extend(write_cards(new));
        }
        made.extend(self.own(rest, count));
        made.join("\n") + "\n"
    }

    /// An entry with another value. A comment behind it stays if it was on one line.
    fn changed(&self, part: &Part, value: &Value) -> Vec<String> {
        let mut lines = entry(&part.key.name, value, part.key.column - 1);
        if part.end == part.start + 1 && lines.len() == 1 {
            lines[0] += comment(self.lines[part.start]);
        }
        lines
    }

    fn cards(&self, part: &Part, new: &Workflow) -> Vec<String> {
        let list = match &part.item.data {
            Data::List(list) if !new.cards.is_empty() => list.as_slice(),
            _ => return write_cards(new),
        };
        let starts: Vec<_> = list.iter().map(|item| item.line.wrapping_sub(1)).collect();
        let Some(places) = self.split(&starts, part.start + 1, part.end) else {
            return write_cards(new);
        };
        let dash = indent_of(self.lines[starts[0]]);
        let all_dashes = |&start: &usize| {
            let line = self.lines[start];
            indent_of(line) == dash && line[dash..].starts_with("- ")
        };
        if !starts.iter().all(all_dashes) {
            return write_cards(new);
        }
        let old: HashMap<_, _> = (self.before.cards.iter())
            .zip(list.iter().zip(&places))
            .map(|(card, place)| (card.id.as_str(), (card, place)))
            .collect();
        let mut made = self.own(part.start, part.start + 1);
        for card in &new.cards {
            let entries = entries_of(card);
            match old.get(card.id.as_str()) {
                Some((was, (item, [above, start, end]))) => {
                    made.extend(self.own(*above, *start));
                    if *was == card && !self.every_id {
                        made.extend(self.own(*start, *end));
                    } else {
                        let lines = self.map(item, *start, *end, &entries_of(was), &entries);
                        let lines = lines.map(|lines| with_dash(lines, dash));
                        made.extend(lines.unwrap_or_else(|| dashed(&entries, dash)));
                    }
                }
                None => made.extend(dashed(&entries, dash)),
            }
        }
        made
    }

    /// The lines of a map with the entries of `new`. Nothing if it does not have one entry on
    /// each line.
    fn map(
        &self,
        item: &'a Item,
        start: usize,
        end: usize,
        was: &Entries,
        new: &Entries,
    ) -> Option<Vec<String>> {
        let parts = self.parts(item, start, end)?;
        let indent = parts.first()?.key.column - 1;
        let value_of = |entries: &Entries, name: &str| {
            let found = entries.iter().find(|(key, _)| key == name);
            found.map(|(_, value)| value.clone())
        };
        // Each entry with its name, so that new ones can go to their usual place
        let mut made: Vec<(&str, Vec<String>)> = Vec::new();
        for part in &parts {
            let name = part.key.name.as_str();
            let mut lines = self.own(part.first, part.start);
            let (old, now) = (value_of(was, name), value_of(new, name));
            let names = self.every_id && name == "to";
            if old == now && !names {
                let mut own = self.own(part.start, part.end);
                // The dash is put back later, before whatever comes first then
                own[0].replace_range(..indent, &" ".repeat(indent));
                lines.extend(own);
            } else if let Some(now) = now {
                let inner = match (&old, &now) {
                    (Some(Value::Object(old)), Value::Object(now)) => {
                        let [old, now] = [old, now].map(entries_in);
                        self.map(part.item, part.start + 1, part.end, &old, &now)
                    }
                    _ => None,
                };
                match inner {
                    Some(inner) => {
                        lines.push(self.lines[part.start].to_string());
                        lines.extend(inner);
                    }
                    None => lines.extend(self.changed(part, &now)),
                }
            }
            made.push((name, lines));
        }
        for (at, (name, value)) in new.iter().enumerate() {
            let missing = !made.iter().any(|(there, _)| there == name);
            // An id that is made from the name is written once the card changes
            if missing && (value_of(was, name).as_ref() != Some(value) || name == "id") {
                let earlier =
                    |(there, _): &(&str, _)| new[..at].iter().any(|(key, _)| key == there);
                let place = made.iter().rposition(earlier).map_or(0, |place| place + 1);
                made.insert(place, (name, entry(name, value, indent)));
            }
        }
        Some(made.into_iter().flat_map(|(_, lines)| lines).collect())
    }
}

fn entries_in(map: &Map<String, Value>) -> Entries {
    map.iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::workflow::Card;

    const FILE: &str = "\
# My workflow
name: Nightly # short
cards:
  # It starts here
  - id: start
    type: sched
    name: Every night
    settings:
      # After the backup
      time: \"03:00\"
      days: [mon]
    to: [look]

  # Then it looks
  - type: command
    id: look   # keep this
    name: Look
    runs_on: web # the web server
    to: Result
  - type: log
    name: Result
# The end
";

    fn change(text: &str, how: impl Fn(&mut Workflow)) -> String {
        let mut made = parse(text).unwrap();
        how(&mut made);
        let text = rewrite(Some(text), &made).unwrap();
        assert_eq!(parse(&text).unwrap(), made);
        text
    }

    #[test]
    fn several_lines_stay_readable() {
        assert_eq!(
            entry("command", &json!("one\n\ntwo\n"), 2),
            ["  command: |", "    one", "", "    two"]
        );
        assert_eq!(
            entry("command", &json!("one\ntwo"), 0),
            ["command: |-", "  one", "  two"]
        );
        assert_eq!(entry("settings", &json!({}), 0), ["settings: {}"]);
        for odd in ["one", " a\nb", "a\nb\n\n", "a\r\nb", "a\n  \nb"] {
            assert_eq!(entry("x", &json!(odd), 0).len(), 1, "{odd:?}");
        }
    }

    #[test]
    fn only_the_changed_lines_change() {
        assert_eq!(change(FILE, |_| {}), FILE);
        type Change = fn(&mut Workflow);
        let cases: [(Change, &str, &str); 9] = [
            (
                |w| w.name = "Daily: 1".into(),
                "name: Nightly # short",
                "name: \"Daily: 1\" # short",
            ),
            (
                |w| w.cards[1].runs_on = "db".into(),
                "runs_on: web # the",
                "runs_on: db # the",
            ),
            (
                |w| w.cards[1].runs_on.clear(),
                "    runs_on: web # the web server\n",
                "",
            ),
            (
                |w| w.cards[1].at = Some([5, -6]),
                "to: Result\n",
                "to: Result\n    at: [5, -6]\n",
            ),
            (
                |w| w.cards[1].who = "sam".into(),
                "    runs_on",
                "    who: sam\n    runs_on",
            ),
            (
                |w| drop(w.cards[0].settings.insert("time".into(), json!("04:00"))),
                "\"03:00\"",
                "\"04:00\"",
            ),
            (
                |w| drop(w.cards[0].settings.remove("days")),
                "      days: [mon]\n",
                "",
            ),
            (
                |w| w.cards[0].name = "Night\nly".replace('\n', " "),
                "name: Every night",
                "name: Night ly",
            ),
            (
                |w| w.description = "Why".into(),
                "# The end",
                "description: Why\n# The end",
            ),
        ];
        for (how, from, to) in cases {
            assert_eq!(change(FILE, how), FILE.replacen(from, to, 1));
        }
    }

    #[test]
    fn a_card_takes_its_comments_along() {
        let moved = change(FILE, |w| w.cards.swap(0, 1));
        let at = |text: &str| moved.find(text).unwrap();
        assert!(at("# Then it looks") < at("- type: command"));
        assert!(at("- type: command") < at("# It starts here"));
        assert!(at("# It starts here") < at("- id: start"));
        let gone = change(FILE, |w| {
            w.cards.remove(0);
        });
        assert!(!gone.contains("It starts here") && gone.contains("# Then it looks"));
        assert!(gone.ends_with("name: Result\n# The end\n"));
    }

    #[test]
    fn a_renamed_card_keeps_its_id_and_lines() {
        // "Result" has no id in the file, and a line names it by its name
        let text = change(FILE, |w| w.cards[2].name = "Answer".into());
        assert!(
            text.contains("- type: log\n    id: result")
                || text.contains("- id: result\n    type: log")
        );
        assert!(text.contains("to: [result]"), "{text}");
        assert!(text.contains("# After the backup"));
    }

    #[test]
    fn new_cards_and_empty_files() {
        let card = |id: &str| Card {
            id: id.into(),
            kind: "text".into(),
            name: "B".into(),
            ..Card::default()
        };
        let text = change(FILE, |w| w.cards.push(card("b")));
        assert!(
            text.ends_with("name: Result\n  - id: b\n    type: text\n    name: B\n# The end\n")
        );
        for empty in [
            "name: A\n",
            "name: A\ncards: []\n",
            "name: A\ncards:\n",
            "{name: A}\n",
        ] {
            let text = change(empty, |w| w.cards.push(card("b")));
            assert!(text.contains("  - id: b\n    type: text\n"), "{text}");
            assert_eq!(
                parse(&change(&text, |w| w.cards.clear())).unwrap().cards,
                []
            );
        }
    }

    #[test]
    fn other_ways_to_write_yaml_work_too() {
        let flow = "name: A\ncards:\n- {type: text, name: B} # one\n- {type: text, name: C}\n";
        let text = change(flow, |w| w.cards[1].name = "D".into());
        assert!(text.contains("- {type: text, name: B} # one\n"), "{text}");
        assert!(
            text.contains("- id: c\n  type: text\n  name: D\n"),
            "{text}"
        );
        change("name: A\ncards: [{type: text, name: B}]", |w| {
            w.cards[0].name = "D".into()
        });
        change("name: A\ncards:\n  -\n    type: text\n    name: B\n", |w| {
            w.cards[0].name = "D".into()
        });
        let mistake = rewrite(Some("name: [\n"), &Workflow::default()).unwrap_err();
        assert!(mistake.line > 0);
    }

    #[test]
    fn a_change_that_cannot_be_written_is_refused() {
        let mut made = parse(FILE).unwrap();
        made.cards[0].kind = "magic".into();
        assert!(
            rewrite(Some(FILE), &made)
                .unwrap_err()
                .text
                .contains("edit the text")
        );
    }

    #[test]
    fn every_text_comes_back_the_same() {
        let texts = [
            "plain", "Yes", "no", "12", "1e3", "- a", "a: b", "a #b", "#a", "[a]", "a, b", "'",
            "\"", "a\nb", "a\nb\n", "\na\nb", " a\nb", "a\n\n", "a\n  \nb", "a\n\n  b", "ends ",
            "é, ü", "~", "null", "03:00", "a\\b", "a\tb", "🦦", "@x", "%y", "|", "> z", "NaN", "",
        ];
        let mut made = Workflow {
            name: "A".into(),
            ..Workflow::default()
        };
        for (i, text) in texts.iter().enumerate() {
            made.cards.push(Card {
                id: format!("c{i}"),
                kind: "choose".into(),
                name: "x".into(),
                description: text.to_string(),
                settings: [(
                    "options".to_string(),
                    json!([text.replace(['\n', '\t'], " "), "x"]),
                )]
                .into(),
                ..Card::default()
            });
        }
        assert_eq!(parse(&rewrite(None, &made).unwrap()).unwrap(), made);
        made.cards[0]
            .settings
            .insert("options".into(), json!(vec!["a long, option"; 9]));
        let text = rewrite(None, &made).unwrap();
        assert_eq!(parse(&text).unwrap(), made);
        assert!(text.contains("options:\n        - a long, option\n"));
    }

    #[test]
    fn comments_are_told_from_text() {
        for (line, expected) in [
            ("a: b # c", " # c"),
            ("a: b", ""),
            ("a: b#c", ""),
            ("a: \"b # c\"  # d", "  # d"),
            ("a: 'b # c'", ""),
            ("a: it's # c", " # c"),
        ] {
            assert_eq!(comment(line), expected, "{line}");
        }
    }
}
