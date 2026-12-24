//! What a theme file may contain, and the small file with a person's own choices.

use serde_json::{Map, Value, json};
use yaml_edit::{Document, Mapping};

use super::yaml::{Data, Item, Key, Mistake, read};

pub const DENSITIES: [&str; 3] = ["compact", "cosy", "roomy"];
/// The last one is whatever the device uses. The others come with the dashboard.
pub const FONTS: [&str; 9] = [
    "Hanken Grotesk",
    "Archivo",
    "Arimo",
    "Libre Franklin",
    "IBM Plex Sans",
    "B612",
    "Atkinson Hyperlegible",
    "IBM Plex Mono",
    "System",
];
pub const COLOURS: [&str; 11] = [
    "background",
    "card",
    "text",
    "accent",
    "link",
    "ok",
    "warning",
    "critical",
    "line1",
    "line2",
    "line3",
];
/// The order in a new file.
const ORDER: [&str; 6] = ["name", "font", "density", "corners", "light", "dark"];
const LONGEST_NAME: usize = 60;
const ROUNDEST: f64 = 24.0;

fn wrong(line: usize, words: String) -> Mistake {
    Mistake::new(line, words)
}

fn word<'a>(key: &Key, item: &'a Item) -> Result<&'a str, Mistake> {
    match &item.data {
        Data::Plain(Value::String(text)) if text.chars().count() > LONGEST_NAME => {
            let words = format!("{}: use at most {LONGEST_NAME} letters", key.name);
            Err(wrong(item.line, words))
        }
        Data::Plain(Value::String(text)) if !text.trim().is_empty() => Ok(text),
        _ => Err(wrong(
            item.line,
            format!("{} must be text; put it in quotes", key.name),
        )),
    }
}

fn one_of(key: &Key, item: &Item, choices: &[&str]) -> Result<Value, Mistake> {
    let words = || {
        let choices = choices.join(", ");
        wrong(item.line, format!("{}: use one of {choices}", key.name))
    };
    let value = word(key, item).map_err(|_| words())?;
    choices
        .contains(&value)
        .then(|| value.into())
        .ok_or_else(words)
}

fn colours(key: &Key, item: &Item) -> Result<Value, Mistake> {
    let Data::Map(entries) = &item.data else {
        let words = format!("{} needs colours, such as accent: '#cf4307'", key.name);
        return Err(wrong(item.line, words));
    };
    let mut made = Map::new();
    for (key, value) in entries {
        if !COLOURS.contains(&key.name.as_str()) {
            let names = COLOURS.join(", ");
            let words = format!("\"{}\" is not a colour here; use {names}", key.name);
            return Err(wrong(key.line, words));
        }
        let colour = word(key, value).unwrap_or_default();
        let digits = colour.strip_prefix('#').unwrap_or_default();
        if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            let words = format!("{}: write a colour as '#1f5f86', with quotes", key.name);
            return Err(wrong(value.line, words));
        }
        made.insert(key.name.clone(), colour.into());
    }
    Ok(made.into())
}

fn version(item: &Item) -> Result<(), Mistake> {
    match &item.data {
        Data::Plain(value) if value.as_f64() == Some(1.0) => Ok(()),
        _ => Err(wrong(item.line, "version: use 1".into())),
    }
}

/// Checks a theme file. Everything except the name may be left out.
pub fn check(item: &Item) -> Result<Value, Mistake> {
    let Data::Map(entries) = &item.data else {
        return Err(wrong(item.line, "a theme needs a name".into()));
    };
    let mut made = Map::new();
    for (key, value) in entries {
        let value = match key.name.as_str() {
            "version" => {
                version(value)?;
                continue;
            }
            "name" => word(key, value)?.into(),
            "font" => one_of(key, value, &FONTS)?,
            "density" => one_of(key, value, &DENSITIES)?,
            "corners" => match &value.data {
                // A whole number means the same with and without a point.
                Data::Plain(n)
                    if n.as_f64()
                        .is_some_and(|n| n.fract() == 0.0 && (0.0..=ROUNDEST).contains(&n)) =>
                {
                    json!(n.as_f64().unwrap_or_default().round() as u64)
                }
                _ => {
                    let words = format!("corners: use a whole number from 0 to {ROUNDEST}");
                    return Err(wrong(value.line, words));
                }
            },
            "light" | "dark" => colours(key, value)?,
            other => {
                let words = format!(
                    "\"{other}\" does not belong here; a theme has name, font, density, corners, light and dark"
                );
                return Err(wrong(key.line, words));
            }
        };
        made.insert(key.name.clone(), value);
    }
    if !made.contains_key("name") {
        return Err(wrong(item.line, "a theme needs a name".into()));
    }
    Ok(made.into())
}

/// Puts changed values into the text of a theme. Everything else in the text stays.
pub fn rewrite(text: &str, theme: &Value) -> Result<String, Mistake> {
    const ODD: &str = "this file is written in a way that only you can change; edit it as YAML";
    let odd = |_| Mistake::new(0, ODD);
    let wanted = check(&Item::from_json(theme))?;
    let text = if text.trim().is_empty() {
        "version: 1\n"
    } else {
        text
    };
    let had = read(text)?;
    let had = check(&had).unwrap_or_default();
    let document: Document = text.parse().map_err(odd)?;
    let whole = document.as_mapping().ok_or(Mistake::new(0, ODD))?;
    put(&whole, &had, &wanted);
    let mut made = document.to_string();
    if !made.ends_with('\n') {
        made.push('\n');
    }
    // Whatever the library did, what is saved must say what was asked for.
    if read(&made).and_then(|item| check(&item)).ok() == Some(wanted) {
        return Ok(made);
    }
    Err(Mistake::new(0, ODD))
}

fn put(mapping: &Mapping, had: &Value, wanted: &Value) {
    let none = Map::new();
    let had_map = had.as_object().unwrap_or(&none);
    for name in had_map.keys().filter(|name| wanted.get(name).is_none()) {
        mapping.remove(name.as_str());
    }
    for name in ORDER.iter().chain(&COLOURS) {
        let Some(new) = wanted.get(name).filter(|new| had.get(name) != Some(new)) else {
            continue;
        };
        match (new, mapping.get_mapping(*name)) {
            (Value::Object(_), Some(inside)) if new != &json!({}) => {
                put(&inside, &had_map[*name], new);
            }
            (Value::Object(colours), _) => {
                let inside = Mapping::new();
                for name in COLOURS {
                    if let Some(colour) = colours.get(name).and_then(Value::as_str) {
                        inside.set(name, colour);
                    }
                }
                mapping.set(*name, inside);
            }
            (Value::String(text), _) => mapping.set(*name, text.as_str()),
            (number, _) => mapping.set(*name, number.as_u64().unwrap_or_default()),
        }
    }
}

/// Checks a person's own choices: the order of their tabs, and their theme.
pub fn check_choices(item: &Item) -> Result<Value, Mistake> {
    let mut made = Map::from_iter([
        ("tabs".to_string(), json!([])),
        ("theme".to_string(), Value::Null),
    ]);
    if item.is_empty() {
        return Ok(made.into());
    }
    let Data::Map(entries) = &item.data else {
        return Err(wrong(item.line, "this file has tabs and theme".into()));
    };
    for (key, value) in entries {
        let value = match (key.name.as_str(), &value.data) {
            ("version", _) => {
                version(value)?;
                continue;
            }
            ("theme", Data::Plain(Value::Null)) => Value::Null,
            ("theme", _) => word(key, value)?.into(),
            ("tabs", Data::List(list)) => list
                .iter()
                .map(|item| word(key, item).map(Value::from))
                .collect::<Result<_, _>>()?,
            ("tabs", _) => return Err(wrong(value.line, "tabs must be a list".into())),
            _ => return Err(wrong(key.line, "this file has tabs and theme".into())),
        };
        made.insert(key.name.clone(), value);
    }
    Ok(made.into())
}

/// A JSON Schema for theme files, for text editors.
pub fn schema() -> Value {
    let colour = json!({ "type": "string", "pattern": "^#[0-9a-fA-F]{6}$" });
    let colours: Map<_, _> = COLOURS
        .iter()
        .map(|name| (name.to_string(), colour.clone()))
        .collect();
    let colours = json!({ "type": "object", "properties": colours, "additionalProperties": false });
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Theme",
        "type": "object",
        "properties": {
            "version": { "const": 1 },
            "name": { "type": "string", "maxLength": LONGEST_NAME },
            "font": { "enum": FONTS },
            "density": { "enum": DENSITIES },
            "corners": { "type": "integer", "minimum": 0, "maximum": ROUNDEST },
            "light": colours,
            "dark": colours,
        },
        "required": ["name"],
        "additionalProperties": false,
    })
}

#[cfg(test)]
mod tests {
    use super::{super::yaml::read, *};

    #[test]
    fn a_theme_is_read_and_its_mistakes_are_named() {
        let text = "version: 1\nname: Sea\nfont: System\ndensity: roomy\ncorners: 0\n\
                    light:\n  accent: '#0F6B70'\ndark: {line1: '#ffffff'}\n";
        let theme = check(&read(text).unwrap()).unwrap();
        let expected = json!({ "name": "Sea", "font": "System", "density": "roomy", "corners": 0,
            "light": { "accent": "#0F6B70" }, "dark": { "line1": "#ffffff" } });
        assert_eq!(theme, expected);
        for (old, new, line, words) in [
            ("version: 1", "version: 2", 1, "use 1"),
            ("name: Sea", "font: System", 0, ""),
            ("name: Sea", "title: Sea", 2, "does not belong"),
            ("font: System", "font: Comic", 3, "Hanken"),
            ("density: roomy", "density: 5", 4, "cosy"),
            ("corners: 0", "corners: 25", 5, "0 to 24"),
            ("'#0F6B70'", "teal", 7, "'#1f5f86'"),
            ("'#0F6B70'", "'#0F6B7'", 7, "'#1f5f86'"),
            ("accent:", "glow:", 7, "not a colour"),
            ("dark: {line1: '#ffffff'}", "dark: 3", 8, "needs colours"),
        ] {
            let mistake = read(&text.replace(old, new))
                .and_then(|item| check(&item))
                .unwrap_err();
            if line > 0 {
                assert_eq!(mistake.line, line, "{mistake}");
            }
            assert!(mistake.text.contains(words), "{mistake}");
        }
        let long = |n| check(&read(&format!("name: {}", "é".repeat(n))).unwrap());
        assert!(long(LONGEST_NAME).is_ok());
        assert!(long(LONGEST_NAME + 1).unwrap_err().text.contains("at most"));
        assert!(check(&read("font: System\n").unwrap()).is_err());
        assert!(check(&read("[a]").unwrap()).is_err());
    }

    #[test]
    fn a_changed_theme_keeps_its_comments() {
        let text = "# Mine\nversion: 1\nname: Sea # blue\nlight:\n  # strong\n  accent: '#0f6b70'\n  text: '#000000'\n";
        let mut theme = check(&read(text).unwrap()).unwrap();
        assert_eq!(rewrite(text, &theme).unwrap(), text);
        theme["light"]["accent"] = "#112233".into();
        theme["corners"] = 8.into();
        theme["density"] = "compact".into();
        theme["dark"] = json!({ "line1": "#ffffff", "card": "#000000" });
        let made = rewrite(text, &theme).unwrap();
        for part in [
            "# Mine\n",
            "name: Sea # blue\n",
            "  # strong\n",
            "112233",
            "corners: 8\n",
        ] {
            assert!(made.contains(part), "{part} is not in {made}");
        }
        let small = rewrite(
            &made,
            &json!({ "name": "Sea", "light": { "text": "#000000" } }),
        );
        let small = small.unwrap();
        let read_again = check(&read(&small).unwrap()).unwrap();
        assert_eq!(
            read_again,
            json!({ "name": "Sea", "light": { "text": "#000000" } })
        );
        let new = rewrite("", &json!({ "name": "No", "font": "System" })).unwrap();
        assert_eq!(check(&read(&new).unwrap()).unwrap()["name"], "No");
        assert!(rewrite("", &json!({ "font": "System" })).is_err());
        assert!(rewrite(text, &json!({ "name": "A", "corners": "x" })).is_err());
    }

    #[test]
    fn choices_may_be_empty() {
        let empty = json!({ "tabs": [], "theme": null });
        assert_eq!(
            check_choices(&read("# nothing yet\n---\n").unwrap()).unwrap(),
            empty
        );
        let some = check_choices(&read("version: 1\ntabs: [b, a]\ntheme: sea\n").unwrap());
        assert_eq!(some.unwrap(), json!({ "tabs": ["b", "a"], "theme": "sea" }));
        for bad in ["tabs: a", "tabs: [1]", "colour: red", "theme: [a]", "- a"] {
            assert!(check_choices(&read(bad).unwrap()).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_schema_lists_every_colour() {
        let schema = schema();
        for name in COLOURS {
            assert!(
                schema["properties"]["light"]["properties"]
                    .get(name)
                    .is_some()
            );
        }
    }
}
