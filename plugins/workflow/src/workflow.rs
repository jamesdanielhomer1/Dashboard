//! A workflow and its YAML file: what the file may contain, and what is wrong with it.
//! `rewrite.rs` puts changes back into the file.

use std::collections::{BTreeMap, HashMap, HashSet};

use mainlib::dashboards::yaml::{Data, Item, Key, Mistake, read};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::cards::{Accepts, CONTROLS, CardType, DAYS, DIRECTIONS, Kind, TYPES, card_type};

pub const MOST_CARDS: usize = 500;
pub const LONGEST_FILE: usize = 256 * 1024;
const LONGEST_NAME: usize = 120;
const LONGEST_TEXT: usize = 4000;
/// How far from the middle of the canvas a card may be.
const FURTHEST: f64 = 100_000.0;

/// The settings of a card, in the order they are written.
pub const CARD_KEYS: [&str; 15] = [
    "id",
    "type",
    "name",
    "text",
    "description",
    "who",
    "direction",
    "controls",
    "model",
    "runs_on",
    "settings",
    "to",
    "at",
    "size",
    "edited_by",
];

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Card {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    /// The text of a note is kept here too.
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub who: String,
    /// Left out means Internal.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub direction: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub runs_on: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, Value>,
    /// The ids of the cards its lines go to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<String>,
    /// Nothing if the page should find a place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[i64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<[i64; 2]>,
    /// The agent that changed it last, until a person changes it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub edited_by: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Workflow {
    pub name: String,
    pub description: String,
    pub cards: Vec<Card>,
}

impl Card {
    pub fn card_type(&self) -> &'static CardType {
        // The check refuses unknown types, so this only guards against a mistake in the code.
        card_type(&self.kind).unwrap_or(&TYPES[TYPES.len() - 1])
    }

    /// Its name, or what its type is called if it has none.
    pub fn title(&self) -> &str {
        match self.name.trim() {
            "" => self.card_type().label,
            name => name,
        }
    }

    pub fn is(&self, kind: Kind) -> bool {
        self.card_type().kind == kind
    }

    /// AI, human and system cards do something. The others carry or show it.
    pub fn is_step(&self) -> bool {
        matches!(self.card_type().kind, Kind::Ai | Kind::Human | Kind::System)
    }

    pub fn has(&self, control: &str) -> bool {
        self.controls.iter().any(|name| name == control)
    }

    /// The limit that goes with a control, or nothing if the card does not have the control.
    pub fn limit(&self, control: &str) -> Option<u64> {
        let control = CONTROLS.iter().find(|c| c.name == control)?;
        if !self.has(control.name) {
            return None;
        }
        let set = self.settings.get(control.setting?.name);
        Some(set.and_then(Value::as_u64).unwrap_or(control.default))
    }

    /// Whether it changes something on the server.
    pub fn changes_server(&self) -> bool {
        self.card_type().changes && !self.has(crate::cards::READ_ONLY)
    }

    /// The card as it is written in the file, without anything that is left out.
    pub fn entries(&self) -> Vec<(&'static str, Value)> {
        let Ok(Value::Object(mut map)) = serde_json::to_value(self) else {
            return Vec::new();
        };
        if self.kind == "note"
            && let Some(text) = map.remove("name")
        {
            map.insert("text".into(), text);
        }
        CARD_KEYS
            .into_iter()
            .filter_map(|key| Some((key, map.remove(key)?)))
            .collect()
    }
}

impl Workflow {
    pub fn card(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|card| card.id == id)
    }

    pub fn card_mut(&mut self, id: &str) -> Option<&mut Card> {
        self.cards.iter_mut().find(|card| card.id == id)
    }

    /// The cards with a line to this one.
    pub fn before<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Card> {
        let goes_here = move |card: &&Card| card.to.iter().any(|to| to == id);
        self.cards.iter().filter(goes_here)
    }

    /// The cards this one has a line to.
    pub fn after<'a>(&'a self, card: &'a Card) -> impl Iterator<Item = &'a Card> {
        card.to.iter().filter_map(|id| self.card(id))
    }
}

/// Reads and checks a file.
pub fn parse(text: &str) -> Result<Workflow, Mistake> {
    if text.len() > LONGEST_FILE {
        return Err(Mistake::new(1, "this file is larger than 256 KB"));
    }
    check(&read(text)?)
}

/// Checks a workflow that came from the page or a command, by the same rules as a file.
pub fn from_json(value: &Value) -> Result<Workflow, Mistake> {
    let mut value = value.clone();
    if let Some(cards) = value.get_mut("cards").and_then(Value::as_array_mut) {
        for card in cards.iter_mut().filter_map(Value::as_object_mut) {
            if card.get("type").is_some_and(|kind| kind == "note")
                && let Some(name) = card.remove("name")
            {
                card.entry("text").or_insert(name);
            }
        }
    }
    check(&Item::from_json(&value))
}

const SHAPE: &str = "a workflow has a name, a description and cards";

pub fn check(item: &Item) -> Result<Workflow, Mistake> {
    let Data::Map(entries) = &item.data else {
        return Err(Mistake::new(item.line, SHAPE));
    };
    let mut made = Workflow::default();
    let mut cards: &[Item] = &[];
    for (key, value) in entries {
        match key.name.as_str() {
            "version" if plain(value) == Some(&json!(1)) => {}
            "version" => return Err(Mistake::new(value.line, "version: use 1")),
            "name" => made.name = line_of_text(key, value, LONGEST_NAME)?,
            "description" => made.description = text(key, value, LONGEST_TEXT)?,
            "cards" => match &value.data {
                Data::List(list) => cards = list,
                _ if value.is_empty() => {}
                _ => {
                    let words = "cards is a list; start each card with \"- \"";
                    return Err(Mistake::new(value.line, words));
                }
            },
            other => {
                let words = format!("\"{other}\" does not belong here; {SHAPE}");
                return Err(Mistake::new(key.line, words));
            }
        }
    }
    if made.name.trim().is_empty() {
        return Err(Mistake::new(item.line, "name: give the workflow a name"));
    }
    if cards.len() > MOST_CARDS {
        let words = format!("a workflow can have at most {MOST_CARDS} cards");
        return Err(Mistake::new(item.line, words));
    }
    let mut taken = given_ids(cards);
    let mut lines = Vec::new();
    for item in cards {
        let (card, to) = card(item, &mut taken)?;
        if made.card(&card.id).is_some() {
            let words = format!("the id \"{}\" is used twice", card.id);
            return Err(Mistake::new(item.line, words));
        }
        made.cards.push(card);
        lines.push(to);
    }
    connect(&mut made, lines)?;
    Ok(made)
}

/// The ids that are written down, so that a made-up one is never the same.
fn given_ids(cards: &[Item]) -> HashSet<String> {
    let id = |item: &Item| match &item.data {
        Data::Map(entries) => {
            let (_, id) = entries.iter().find(|(key, _)| key.name == "id")?;
            Some(match plain(id)? {
                Value::String(id) => id.clone(),
                other => other.to_string(),
            })
        }
        _ => None,
    };
    cards.iter().filter_map(id).collect()
}

/// A place in a list where a line of the drawing is named.
type Ends = Vec<(usize, String)>;

/// Turns the names after `to` into ids. A card can be named by its id, or by its name if only
/// one card has it.
fn connect(made: &mut Workflow, lines: Vec<Ends>) -> Result<(), Mistake> {
    let mut by_name: HashMap<&str, Vec<&str>> = HashMap::new();
    for card in &made.cards {
        by_name.entry(&card.name).or_default().push(&card.id);
    }
    let mut all = Vec::new();
    for (from, ends) in made.cards.iter().zip(lines) {
        let mut to: Vec<String> = Vec::new();
        for (line, name) in ends {
            let named = by_name.get(name.as_str()).filter(|ids| ids.len() == 1);
            let end = made.card(&name).or_else(|| made.card(named?[0]));
            let refuse = |why: String| Err(Mistake::new(line, format!("to: {why}")));
            let Some(end) = end else {
                return refuse(format!("there is no card \"{name}\""));
            };
            if end.id == from.id {
                return refuse("a card cannot connect to itself".into());
            }
            if end.is(Kind::Area) || from.is(Kind::Area) {
                return refuse("groups and notes cannot be connected".into());
            }
            if !to.contains(&end.id) {
                to.push(end.id.clone());
            }
        }
        all.push(to);
    }
    for (card, to) in made.cards.iter_mut().zip(all) {
        card.to = to;
    }
    Ok(())
}

fn plain(item: &Item) -> Option<&Value> {
    match &item.data {
        Data::Plain(value) => Some(value),
        _ => None,
    }
}

/// Text, which may have several lines. Nothing counts as empty.
fn text(key: &Key, item: &Item, longest: usize) -> Result<String, Mistake> {
    let text = match plain(item) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) => String::new(),
        Some(Value::Number(number)) => number.to_string(),
        _ => {
            let words = format!("{} must be text; put it in quotes", key.name);
            return Err(Mistake::new(item.line, words));
        }
    };
    let odd = |c: char| c.is_control() && c != '\n' && c != '\t';
    if text.chars().count() > longest || text.chars().any(odd) {
        let words = format!("{}: use at most {longest} letters", key.name);
        return Err(Mistake::new(item.line, words));
    }
    Ok(text)
}

fn line_of_text(key: &Key, item: &Item, longest: usize) -> Result<String, Mistake> {
    let text = text(key, item, longest)?;
    if text.contains(['\n', '\t']) {
        let words = format!("{}: use one line", key.name);
        return Err(Mistake::new(item.line, words));
    }
    Ok(text)
}

fn list(item: &Item) -> Vec<&Item> {
    match &item.data {
        Data::List(list) => list.iter().collect(),
        _ if item.is_empty() => Vec::new(),
        _ => vec![item],
    }
}

fn texts(key: &Key, item: &Item) -> Result<Vec<String>, Mistake> {
    let parts = list(item).into_iter();
    parts
        .map(|item| line_of_text(key, item, LONGEST_NAME))
        .collect()
}

fn one_of(key: &Key, item: &Item, choices: &[&str]) -> Result<String, Mistake> {
    let text = line_of_text(key, item, LONGEST_NAME)?;
    let same = |choice: &&&str| choice.eq_ignore_ascii_case(&text);
    choices
        .iter()
        .find(same)
        .map(|choice| choice.to_string())
        .ok_or_else(|| {
            let words = format!("{}: use one of {}", key.name, choices.join(", "));
            Mistake::new(item.line, words)
        })
}

/// Two whole numbers, such as [120, 40].
fn pair(key: &Key, item: &Item, least: f64) -> Result<Option<[i64; 2]>, Mistake> {
    if item.is_empty() {
        return Ok(None);
    }
    let numbers: Vec<f64> = match &item.data {
        Data::List(list) => list
            .iter()
            .filter_map(|item| plain(item)?.as_f64())
            .collect(),
        _ => Vec::new(),
    };
    match numbers[..] {
        [a, b] if list(item).len() == 2 => Ok(Some(
            [a, b].map(|n| n.clamp(least, FURTHEST).round() as i64),
        )),
        _ => {
            let words = format!("{} is two numbers, such as [120, 40]", key.name);
            Err(Mistake::new(item.line, words))
        }
    }
}

fn is_id(id: &str) -> bool {
    let good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    (1..=60).contains(&id.len()) && id.chars().all(good)
}

/// Makes an id from a name: "Find the cause" becomes "find-the-cause", or "find-the-cause-2".
pub fn new_id(name: &str, taken: &HashSet<String>) -> String {
    let mut id = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c);
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
        if id.len() == 40 {
            break;
        }
    }
    let id = id.trim_end_matches('-');
    let id = if id.is_empty() { "card" } else { id };
    let others = (2..).map(|n| format!("{id}-{n}"));
    let mut names = std::iter::once(id.to_string()).chain(others);
    names.find(|id| !taken.contains(id)).unwrap_or_default()
}

fn card(item: &Item, taken: &mut HashSet<String>) -> Result<(Card, Ends), Mistake> {
    let Data::Map(entries) = &item.data else {
        return Err(Mistake::new(item.line, "each card needs a type and a name"));
    };
    let find = |name: &str| entries.iter().find(|(key, _)| key.name == name);
    let Some((key, kind)) = find("type") else {
        return Err(Mistake::new(item.line, "this card needs a type"));
    };
    let kind = line_of_text(key, kind, LONGEST_NAME)
        .ok()
        .and_then(|name| card_type(&name))
        .ok_or_else(|| {
            let names: Vec<_> = TYPES.iter().map(|card| card.name).collect();
            let words = format!("type: use one of {}", names.join(", "));
            Mistake::new(kind.line, words)
        })?;
    let mut card = Card {
        kind: kind.name.into(),
        ..Card::default()
    };
    let step = card.is_step();
    let mut to = Vec::new();
    let mut settings = None;
    for (key, value) in entries {
        // Which cards have it, for settings that not every card has
        let only = match key.name.as_str() {
            "who" | "direction" | "controls" if !step => "steps have",
            "model" if kind.kind != Kind::Ai => "AI steps have",
            "runs_on" if kind.kind != Kind::System => "system steps have",
            "size" if kind.kind != Kind::Area => "groups and notes have",
            "text" if kind.name != "note" => "notes have",
            _ => "",
        };
        if !only.is_empty() {
            let words = format!("only {only} \"{}\"", key.name);
            return Err(Mistake::new(key.line, words));
        }
        match key.name.as_str() {
            "type" => {}
            "id" => {
                card.id = line_of_text(key, value, LONGEST_NAME)?;
                if !is_id(&card.id) {
                    let words = "id: use letters, numbers and dashes, at most 60";
                    return Err(Mistake::new(value.line, words));
                }
            }
            "text" => card.name = text(key, value, LONGEST_TEXT)?,
            "name" => card.name = line_of_text(key, value, LONGEST_NAME)?,
            "description" => card.description = text(key, value, LONGEST_TEXT)?,
            "who" => card.who = line_of_text(key, value, LONGEST_NAME)?,
            "model" => card.model = line_of_text(key, value, LONGEST_NAME)?,
            "runs_on" => card.runs_on = line_of_text(key, value, LONGEST_NAME)?,
            "edited_by" => card.edited_by = line_of_text(key, value, LONGEST_NAME)?,
            "direction" => {
                card.direction = one_of(key, value, &DIRECTIONS)?;
                if card.direction == "Internal" {
                    card.direction.clear();
                }
            }
            "controls" => {
                let names: Vec<_> = CONTROLS.iter().map(|control| control.name).collect();
                for item in list(value) {
                    let name = one_of(key, item, &names)?;
                    if !card.controls.contains(&name) {
                        card.controls.push(name);
                    }
                }
            }
            "settings" => settings = Some(value),
            "to" => {
                for item in list(value) {
                    to.push((item.line, line_of_text(key, item, LONGEST_NAME)?));
                }
            }
            "at" => card.at = pair(key, value, -FURTHEST)?,
            "size" => card.size = pair(key, value, 80.0)?,
            other => {
                let words = format!(
                    "\"{other}\" is not a setting of a card; use {}",
                    CARD_KEYS.join(", ")
                );
                return Err(Mistake::new(key.line, words));
            }
        }
    }
    if let Some(item) = settings {
        card.settings = settings_of(&card, item)?;
    }
    if card.id.is_empty() {
        let name = if card.kind == "note" {
            "note"
        } else {
            &card.name
        };
        card.id = new_id(name, taken);
        taken.insert(card.id.clone());
    }
    Ok((card, to))
}

fn settings_of(card: &Card, item: &Item) -> Result<BTreeMap<String, Value>, Mistake> {
    let allowed = crate::cards::settings_for(card.card_type(), &card.controls);
    let entries = match &item.data {
        Data::Map(entries) => entries.as_slice(),
        _ if item.is_empty() => &[],
        _ => {
            let words = "settings: write one \"name: value\" on each line";
            return Err(Mistake::new(item.line, words));
        }
    };
    let mut made = BTreeMap::new();
    for (key, value) in entries {
        let Some(setting) = allowed.iter().find(|setting| setting.name == key.name) else {
            let names: Vec<_> = allowed.iter().map(|setting| setting.name).collect();
            let hint = match names.len() {
                0 => "this card has none".to_string(),
                _ => format!("this card has {}", names.join(", ")),
            };
            let words = format!("\"{}\" is not a setting here; {hint}", key.name);
            return Err(Mistake::new(key.line, words));
        };
        if !value.is_empty() {
            made.insert(key.name.clone(), accept(setting.accepts, key, value)?);
        }
    }
    Ok(made)
}

/// Checks the value of a setting. The commands and the page's forms come through here too.
fn accept(accepts: Accepts, key: &Key, item: &Item) -> Result<Value, Mistake> {
    match accepts {
        Accepts::Text => text(key, item, LONGEST_TEXT).map(Value::String),
        Accepts::List => texts(key, item).map(|list| json!(list)),
        Accepts::OneOf(choices) => one_of(key, item, choices).map(Value::String),
        Accepts::Number(least, most) => {
            // A form or a command sends numbers as text
            let number = plain(item).and_then(|value| match value {
                Value::String(text) => text.trim().parse().ok(),
                other => other.as_u64(),
            });
            let fits = |n: &u64| (least..=most).contains(n);
            number.filter(fits).map(|n| json!(n)).ok_or_else(|| {
                let words = format!("{}: use a whole number from {least} to {most}", key.name);
                Mistake::new(item.line, words)
            })
        }
        Accepts::Time => {
            let text = text(key, item, LONGEST_NAME)?;
            minute_of_day(&text).map(|_| json!(text)).ok_or_else(|| {
                let words = format!("{}: use a time such as \"03:00\"", key.name);
                Mistake::new(item.line, words)
            })
        }
        Accepts::Days => {
            let mut days = Vec::new();
            for item in list(item) {
                days.push(one_of(key, item, &DAYS)?);
            }
            Ok(json!(days))
        }
    }
}

/// "03:30" as minutes since midnight.
pub fn minute_of_day(text: &str) -> Option<u32> {
    let (hours, minutes) = text.split_once(':')?;
    let number = |part: &str, below: u32| {
        let digits = part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit());
        part.parse::<u32>().ok().filter(|n| digits && *n < below)
    };
    Some(number(hours, 24)? * 60 + number(minutes, 60)?)
}

/// A JSON Schema for text editors.
pub fn schema() -> Value {
    let names = |list: Vec<&str>| json!({ "enum": list });
    let text = json!({ "type": "string" });
    let pair =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 });
    let texts = json!({ "type": "array", "items": text });
    let mut card: Map<String, Value> = Map::new();
    for key in CARD_KEYS {
        let shape = match key {
            "type" => names(TYPES.iter().map(|card| card.name).collect()),
            "direction" => names(DIRECTIONS.to_vec()),
            "controls" => json!({ "type": "array",
                "items": names(CONTROLS.iter().map(|control| control.name).collect()) }),
            "settings" => json!({ "type": "object" }),
            "to" => texts.clone(),
            "at" | "size" => pair.clone(),
            _ => text.clone(),
        };
        card.insert(key.into(), shape);
    }
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Workflow",
        "type": "object",
        "required": ["name"],
        "additionalProperties": false,
        "properties": {
            "version": { "const": 1 },
            "name": text,
            "description": text,
            "cards": { "type": "array", "items": {
                "type": "object", "required": ["type"], "additionalProperties": false,
                "properties": card,
            } },
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = "\
name: Nightly
cards:
  - id: start
    type: sched
    name: Every night
    settings:
      time: \"03:00\"
      days: [Mon, fri]
    to: [look]
  - id: look
    type: command
    name: Look
    controls: [time limit, Read-only]
    runs_on: web
    settings: {command: uptime, minutes: 5}
    to: Result
    at: [10, 20.4]
  - type: log
    name: Result
  - type: note
    text: |
      Two
      lines
    size: [10, 100]
";

    #[test]
    fn a_file_is_read() {
        let made = parse(SMALL).unwrap();
        assert_eq!(made.name, "Nightly");
        let [start, look, result, note] = &made.cards[..] else {
            panic!()
        };
        assert_eq!(start.settings["time"], "03:00");
        assert_eq!(start.settings["days"], json!(["mon", "fri"]));
        assert_eq!(start.to, ["look"]);
        assert_eq!(look.controls, ["Time limit", "Read-only"]);
        assert_eq!(look.to, ["result"], "a card can be named by its name");
        assert_eq!(look.at, Some([10, 20]));
        assert_eq!(look.limit("Time limit"), Some(5));
        assert_eq!(look.limit("Retry limit"), None);
        assert!(!look.changes_server(), "it is read-only");
        assert!(look.is_step() && !start.is_step() && !result.is_step());
        assert_eq!(result.id, "result", "an id is made from the name");
        assert_eq!(
            (note.id.as_str(), note.name.as_str()),
            ("note", "Two\nlines\n")
        );
        assert_eq!(note.size, Some([80, 100]), "never too small to hold");
        let before: Vec<_> = made.before("look").map(|card| &card.id).collect();
        assert_eq!(before, ["start"]);
        let after: Vec<_> = made.after(look).map(|card| &card.id).collect();
        assert_eq!(after, ["result"]);
    }

    #[test]
    fn the_page_and_the_file_mean_the_same() {
        let made = parse(SMALL).unwrap();
        let sent = serde_json::to_value(&made).unwrap();
        assert_eq!(from_json(&sent).unwrap(), made);
    }

    #[test]
    fn mistakes_name_their_line() {
        let card = |rest: &str| format!("name: A\ncards:\n  - type: logs\n    name: B\n{rest}");
        for (text, line, says) in [
            ("- a", 1, SHAPE),
            ("name: ''\ncards: []", 1, "give the workflow a name"),
            ("name: A\nversion: 2", 2, "use 1"),
            ("name: A\ntiles: []", 2, "\"tiles\" does not belong here"),
            ("name: A\ncards: many", 2, "cards is a list"),
            ("name: A\ncards:\n  - B", 3, "needs a type and a name"),
            ("name: A\ncards:\n  - name: B", 3, "needs a type"),
            (
                "name: A\ncards:\n  - name: B\n    type: magic",
                4,
                "use one of plan, ",
            ),
            (
                "name: A\ncards:\n  - {type: text, model: X}",
                3,
                "only AI steps have",
            ),
            (
                "name: A\ncards:\n  - {type: text, who: X}",
                3,
                "only steps have",
            ),
            (
                "name: A\ncards:\n  - {type: ask, runs_on: X}",
                3,
                "only system steps have",
            ),
            (
                "name: A\ncards:\n  - {type: ask, size: [90, 90]}",
                3,
                "only groups and notes",
            ),
            (
                "name: A\ncards:\n  - {type: ask, text: X}",
                3,
                "only notes have",
            ),
            (
                "name: A\ncards:\n  - {type: ask, id: a}\n  - {type: ask, id: a}",
                4,
                "used twice",
            ),
            (
                &card("    colour: red"),
                5,
                "\"colour\" is not a setting of a card",
            ),
            (&card("    id: a b"), 5, "letters, numbers and dashes"),
            (&card("    direction: up"), 5, "Inbound, Internal, Outbound"),
            (&card("    controls: [Magic]"), 5, "Token budget"),
            (&card("    at: [1]"), 5, "two numbers"),
            (&card("    at: [1, 2, 3]"), 5, "two numbers"),
            (&card("    at: [1, 2, x]"), 5, "two numbers"),
            (&card("    to: [C]"), 5, "there is no card \"C\""),
            (&card("    to: [B]"), 5, "cannot connect to itself"),
            (
                &card("    to: [G]\n  - {type: group, name: G}"),
                5,
                "groups and notes",
            ),
            (&card("    settings: 5"), 5, "name: value"),
            (&card("    settings:\n      lines: 0"), 6, "from 1 to 5000"),
            (
                &card("    settings:\n      command: x"),
                6,
                "this card has lines",
            ),
            (&card("    who: [a]"), 5, "must be text"),
            (&card("    who: \"a\\nb\""), 5, "use one line"),
        ] {
            let mistake = parse(text).unwrap_err();
            assert_eq!(mistake.line, line, "{text}: {mistake}");
            assert!(mistake.text.contains(says), "{text}: {mistake}");
        }
        assert!(parse(&format!("name: {}", "a".repeat(LONGEST_FILE))).is_err());
        assert!(parse(&format!("name: {}", "a".repeat(LONGEST_NAME + 1))).is_err());
        assert!(parse(&format!("name: {}", "a".repeat(LONGEST_NAME))).is_ok());
        let many = |count| format!("name: A\ncards:\n{}", "  - type: text\n".repeat(count));
        assert_eq!(parse(&many(MOST_CARDS)).unwrap().cards.len(), MOST_CARDS);
        assert!(parse(&many(MOST_CARDS + 1)).is_err());
    }

    #[test]
    fn two_cards_with_one_name_need_an_id() {
        let text = "name: A\ncards:\n  - {type: ask, name: B, to: C}\n  - {type: text, name: C}\n  - {type: text, name: C}\n";
        assert!(parse(text).unwrap_err().text.contains("no card \"C\""));
        let made = parse(&text.replace("to: C", "to: c-2")).unwrap();
        assert_eq!(made.cards[0].to, ["c-2"]);
    }

    #[test]
    fn times_and_numbers_are_exact() {
        for (text, minutes) in [
            ("00:00", Some(0)),
            ("23:59", Some(1439)),
            ("03:07", Some(187)),
        ] {
            assert_eq!(minute_of_day(text), minutes);
        }
        for text in ["24:00", "12:60", "3:00", "+3:00", "0300", "03:0", ""] {
            assert_eq!(minute_of_day(text), None, "{text}");
        }
        // A form sends text
        let card = json!({ "name": "A", "cards": [
            { "type": "logs", "name": "B", "settings": { "lines": "12" } }] });
        assert_eq!(from_json(&card).unwrap().cards[0].settings["lines"], 12);
    }

    #[test]
    fn new_ids_are_readable_and_free() {
        let taken = HashSet::from(["find-the-cause".to_string()]);
        assert_eq!(new_id("Find the cause!", &taken), "find-the-cause-2");
        assert_eq!(new_id("  ", &taken), "card");
        assert_eq!(new_id(&"a".repeat(90), &taken).len(), 40);
    }

    #[test]
    fn the_schema_knows_every_type_and_setting() {
        let schema = schema();
        let card = &schema["properties"]["cards"]["items"]["properties"];
        assert_eq!(card["type"]["enum"].as_array().unwrap().len(), TYPES.len());
        assert_eq!(card.as_object().unwrap().len(), CARD_KEYS.len());
        assert_eq!(card["at"]["minItems"], 2);
        assert_eq!(card["to"]["type"], "array");
        assert_eq!(card["controls"]["items"]["enum"][0], "Token budget");
        assert_eq!(card["direction"]["enum"][0], "Inbound");
        assert_eq!(card["settings"]["type"], "object");
    }
}
