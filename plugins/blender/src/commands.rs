//! Short text commands, for agents and for the Commands tab. Each becomes one of the requests
//! in api.rs, so they can do what the page can and nothing else.

use std::time::{Duration, Instant};

use plugin_kit::{Answer, Caller, Refusal};
use serde_json::{Map, Value, json};

use crate::{
    api::{act, answer},
    settings::WAIT,
    studio::Studio,
};

/// Each command: how to write it, and what it does.
const COMMANDS: [(&str, &str); 25] = [
    ("help", "List every command"),
    ("state", "Projects, jobs, and what works on this server"),
    (
        "new PROJECT",
        "Make a project with Blender's own start scene",
    ),
    (
        "objects PROJECT",
        "List the objects, frames and render settings of a project",
    ),
    (
        "get PROJECT OBJECT",
        "One object with everything known about it",
    ),
    (
        "set PROJECT OBJECT location=1,0,2 rotation=0,0,45 scale=1,1,1 color=#cc4400",
        "Change an object. Also: hidden, rename, material, metallic, roughness, glow, power, lens",
    ),
    (
        "add PROJECT SHAPE name=Moon location=0,0,3",
        "Add a cube, sphere, cylinder, cone, torus, plane, point, sun, area or camera",
    ),
    ("delete PROJECT OBJECT", "Delete an object"),
    ("duplicate PROJECT OBJECT", "Copy an object"),
    (
        "key PROJECT OBJECT frame=10",
        "Keep its place, rotation and scale at a frame",
    ),
    ("clear-keys PROJECT OBJECT", "Take its animation away"),
    (
        "frames PROJECT start=1 end=48",
        "Set the first and the last frame",
    ),
    ("use-camera PROJECT OBJECT", "Render from this camera"),
    (
        "script PROJECT",
        "Run a Python script on a project. The script goes on the next lines",
    ),
    (
        "render PROJECT frames=1-48 engine=cycles samples=64 size=1920x1080",
        "Render. Also: scale, format, device, denoise. What is left out is as in the project",
    ),
    ("jobs", "List the jobs"),
    ("job ID", "One job, with the folder of its pictures"),
    ("wait ID", "Wait up to 15 seconds for a job to end"),
    ("log ID", "The end of the log of a job"),
    ("cancel ID", "Cancel a job"),
    ("again ID", "Do a render or script again"),
    ("undo PROJECT", "Undo the last change"),
    ("redo PROJECT", "Do it again"),
    (
        "allow ID",
        "Allow a script that an agent asked for (only people)",
    ),
    ("decline ID", "Refuse it (only people)"),
];

pub fn help() -> Value {
    let list: Vec<_> = COMMANDS
        .iter()
        .map(|(usage, does)| json!({ "use": usage, "does": does }))
        .collect();
    json!({
        "commands": list,
        "notes": "Quote names with spaces. Rotation is in degrees. A change is a job: the answer \
            has its number, and wait tells how it ended. Scripts of agents may have to wait until \
            a person allows them.",
    })
}

struct Command {
    words: Vec<String>,
    named: Map<String, Value>,
    /// The lines after the first one.
    body: String,
}

/// Splits a line into words. Quotes keep spaces together.
fn split(line: &str) -> Result<Vec<String>, Refusal> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut letters = line.chars();
    while let Some(c) = letters.next() {
        match (c, quote) {
            ('\\', Some(_)) => word.get_or_insert_default().extend(letters.next()),
            (c, Some(q)) if c == q => quote = None,
            (c, Some(_)) => word.get_or_insert_default().push(c),
            ('"' | '\'', None) => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (c, None) if c.is_whitespace() => words.extend(word.take()),
            (c, None) => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err(Refusal::new("A quote is not closed."));
    }
    words.extend(word);
    Ok(words)
}

fn parse(text: &str) -> Result<Command, Refusal> {
    let text = text.trim_start();
    let (line, body) = text.split_once('\n').unwrap_or((text, ""));
    let (mut words, mut named) = (Vec::new(), Map::new());
    for word in split(line)? {
        let is_name = |name: &str| !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase());
        match word.split_once('=') {
            Some((name, value)) if !words.is_empty() && is_name(name) => {
                named.insert(name.into(), value_of(name, value)?);
            }
            _ => words.push(word),
        }
    }
    Ok(Command {
        words,
        named,
        body: body.into(),
    })
}

/// The value of `name=value`, in the form that requests have.
pub fn value_of(name: &str, value: &str) -> Result<Value, Refusal> {
    let bad = |words: &str| Err(Refusal::new(format!("{name} looks like {words}.")).field(name));
    let numbers = |by: char| -> Option<Vec<Value>> {
        value.split(by).map(|n| Some(json!(number(n)?))).collect()
    };
    Ok(match name {
        "location" | "rotation" | "scale" if value.contains(',') => match numbers(',') {
            Some(three) => three.into(),
            None => return bad("1,0,2"),
        },
        "color" => match color(value) {
            Some(color) => json!(color),
            None => return bad("#cc4400"),
        },
        "size" => match numbers('x') {
            Some(two) => two.into(),
            None => return bad("1920x1080"),
        },
        "frames" => match numbers('-').as_deref() {
            Some([one]) => json!([one, one]),
            Some([first, last]) => json!([first, last]),
            _ => return bad("7 or 1-48"),
        },
        // Names stay text, also when they look like something else
        "name" | "rename" | "material" => value.into(),
        _ => match value {
            "true" | "yes" => true.into(),
            "false" | "no" => false.into(),
            _ => number(value).unwrap_or(value.into()),
        },
    })
}

fn number(text: &str) -> Option<Value> {
    let whole = text.parse::<i64>().map(Value::from).ok();
    whole.or_else(|| Some(text.parse::<f64>().ok().filter(|n| n.is_finite())?.into()))
}

/// `#cc4400` as Blender has colours: without the curve that screens use.
fn color(text: &str) -> Option<[f64; 3]> {
    let hex = text
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.is_ascii())?;
    let mut color = [0.; 3];
    for (i, part) in color.iter_mut().enumerate() {
        let c = f64::from(u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?) / 255.;
        *part = match c <= 0.04045 {
            true => c / 12.92,
            false => ((c + 0.055) / 1.055).powf(2.4),
        };
    }
    Some(color)
}

pub fn run(studio: &Studio, caller: &Caller, text: &str) -> Answer {
    let command = parse(text)?;
    let word = |i: usize, what: &str| {
        let word = command.words.get(i).map(String::as_str);
        word.ok_or_else(|| {
            Refusal::new(format!("Say which {what}.")).hint("Send help for the list of commands.")
        })
    };
    let name = command.words.first().map_or("", String::as_str);
    let takes = COMMANDS
        .iter()
        .map(|(usage, _)| usage.split(' '))
        .find(|usage| usage.clone().next() == Some(name))
        .map(|usage| usage.skip(1).filter(|w| !w.contains('=')).count());
    let Some(takes) = takes else {
        return Err(Refusal::new(format!("There is no command {name:?}."))
            .hint("Send help for the list of commands."));
    };
    if let Some(extra) = command.words.get(takes + 1) {
        return Err(Refusal::new(format!("{extra:?} is one word too many."))
            .hint("Put names with spaces in quotes."));
    }
    let named = Value::Object(command.named.clone());
    let named = named.as_object().unwrap_or(&command.named);
    if !named.is_empty() && !matches!(name, "set" | "add" | "key" | "frames" | "render") {
        return Err(Refusal::new(format!("{name} takes no settings.")));
    }
    let edit = |change: &str, field: Option<&str>| {
        let mut all = named.clone();
        all.insert("change".into(), change.into());
        if let Some(field) = field {
            all.insert(field.into(), word(2, field)?.into());
        }
        let request = json!({ "id": word(1, "project")?, "changes": [all] });
        act(studio, caller, "edit", &request)
    };
    match name {
        "help" => Ok(help()),
        "state" => {
            let mut all = answer(studio, caller, &json!({ "get": "all" }))?;
            // A list for reading, without what only the page needs
            let list = all["projects"].as_array().into_iter().flatten();
            all["projects"] = list.map(|one| one["name"].clone()).collect();
            all["settings"] = all["settings"]["settings"].clone();
            Ok(all)
        }
        "jobs" => {
            let all = answer(studio, caller, &json!({ "get": "all" }))?;
            Ok(json!({ "jobs": all["jobs"] }))
        }
        "objects" => {
            let mut scene = scene(studio, caller, word(1, "project")?)?;
            let list = scene["objects"].as_array().into_iter().flatten();
            let list: Vec<_> = list
                .map(|o| json!({ "name": o["name"], "type": o["type"], "location": o["location"], "hidden": o["hidden"] }))
                .collect();
            Ok(json!({ "objects": list, "frames": scene["frames"].take(),
                "render": scene["render"].take(), "camera": scene["camera"].take(),
                "materials": scene["materials"].take(), "missing": scene["missing"].take() }))
        }
        "get" => {
            let scene = scene(studio, caller, word(1, "project")?)?;
            let wanted = word(2, "object")?;
            let mut list = scene["objects"].as_array().into_iter().flatten();
            let object = list.find(|o| o["name"] == wanted);
            let object = object.ok_or_else(|| {
                Refusal::new(format!("There is no object named {wanted}."))
                    .hint("Send objects to list them.")
            })?;
            let mut object = object.clone();
            object["about_material"] =
                scene["materials"][object["material"].as_str().unwrap_or_default()].clone();
            Ok(json!({ "object": object }))
        }
        "set" => edit("set", Some("object")),
        "add" => edit("add", Some("shape")),
        "delete" | "duplicate" | "key" | "clear-keys" | "use-camera" => edit(name, Some("object")),
        "frames" => edit("frames", None),
        "script" => {
            let request = json!({ "id": word(1, "project")?, "script": command.body });
            act(studio, caller, name, &request)
        }
        "render" => {
            let mut options = named.clone();
            let frames = options.remove("frames");
            let request =
                json!({ "id": word(1, "project")?, "frames": frames, "options": options });
            act(studio, caller, name, &request)
        }
        "job" | "wait" | "log" => answer(
            studio,
            caller,
            &json!({ "get": name, "id": word(1, "job")? }),
        ),
        "new" | "undo" | "redo" => act(studio, caller, name, &json!({ "id": word(1, "project")? })),
        _ => act(studio, caller, name, &json!({ "id": word(1, "job")? })),
    }
}

/// Waits until Blender has looked at a project, if it has to.
fn scene(studio: &Studio, caller: &Caller, project: &str) -> Answer {
    let until = Instant::now() + WAIT;
    loop {
        let mut scene = studio.scene(project, &caller.by)?;
        if let Some(why) = scene["failed"].as_str() {
            return Err(Refusal::new(format!(
                "Blender could not open {project}. {why}"
            )));
        }
        if scene["waiting"] != true {
            return Ok(scene["scene"].take());
        }
        if Instant::now() >= until {
            return Err(Refusal::new(format!("Blender is still opening {project}."))
                .hint("Send the same again in a while."));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_quotes_and_settings_are_told_apart() {
        let command =
            parse("set 'film/shot 1' \"The \\\"big\\\" one\" location=1,-2.5,0 rename=5\nx=1\ny")
                .unwrap();
        assert_eq!(command.words, ["set", "film/shot 1", "The \"big\" one"]);
        assert_eq!(command.named["location"], json!([1, -2.5, 0]));
        assert_eq!(command.named["rename"], "5");
        assert_eq!(command.body, "x=1\ny");
        assert!(parse("get 'robot").is_err());
        assert_eq!(parse("").unwrap().words.len(), 0);
        assert_eq!(
            parse("get a A=B ''").unwrap().words,
            ["get", "a", "A=B", ""]
        );
    }

    #[test]
    fn settings_get_the_form_of_requests() {
        for (name, text, value) in [
            ("frames", "7", json!([7, 7])),
            ("frames", "1-48", json!([1, 48])),
            ("size", "1920x1080", json!([1920, 1080])),
            ("scale", "50", json!(50)),
            ("scale", "1,1,2", json!([1, 1, 2])),
            ("denoise", "false", json!(false)),
            ("hidden", "yes", json!(true)),
            ("engine", "cycles", json!("cycles")),
            ("glow", "0.5", json!(0.5)),
            ("name", "true", json!("true")),
        ] {
            assert_eq!(value_of(name, text).unwrap(), value, "{name}={text}");
        }
        for (name, text) in [
            ("frames", "a-b"),
            ("frames", "1-2-3"),
            ("size", "big"),
            ("color", "red"),
            ("color", "#ff00é"),
            ("location", "1,b"),
        ] {
            let error = value_of(name, text).unwrap_err();
            assert_eq!(error.field.as_deref(), Some(name));
        }
        assert_eq!(value_of("glow", "inf").unwrap(), "inf");
    }

    #[test]
    fn colours_lose_the_curve_of_screens() {
        assert_eq!(color("#000000"), Some([0., 0., 0.]));
        let [r, g, b] = color("#ff8003").unwrap();
        assert!(
            (r - 1.).abs() < 1e-9 && (g - 0.21586).abs() < 1e-4,
            "{r} {g}"
        );
        assert!((b - 0.00091).abs() < 1e-4, "{b}");
    }
}
