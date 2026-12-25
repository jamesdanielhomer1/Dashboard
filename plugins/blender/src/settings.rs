//! What a person can set, in ~/.config/mainlib/blender.yaml, and the fixed numbers.

use std::{fs, path::Path, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use yaml_edit::{Document, Mapping};

use crate::files::write;

/// The version that `mainlib-blender get` fetches. The plugin was tested with it.
pub const TESTED: &str = "5.3.1";
/// Older ones lack things that job.py uses.
pub const OLDEST: (u32, u32) = (4, 2);

/// How often the projects folder and the settings file are looked at.
pub const LOOK_EVERY: Duration = Duration::from_secs(4);
/// A held job is cancelled when nobody asked about it for this long.
pub const HELD_FOR: Duration = Duration::from_secs(60);
/// How long one request may wait for a job. The dashboard gives up after 20 seconds.
pub const WAIT: Duration = Duration::from_secs(15);
/// Bytes of a file in one answer. An answer may be 8 MB, and text needs a third more.
pub const PIECE: u64 = 3 * 1024 * 1024;
pub const LONGEST_SCRIPT: usize = 512 * 1024;
pub const MOST_CHANGES: usize = 2000;
pub const MOST_FRAMES: i64 = 100_000;
/// Finished jobs in the list. Pictures of older ones stay in the projects folder.
pub const KEPT_JOBS: usize = 200;
/// Requests of agents that wait for a person at the same time.
pub const MOST_ASKING: usize = 10;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Agents {
    /// A person allows each script.
    #[default]
    Ask,
    Allow,
    Off,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// The longest a job may take.
    pub minutes: u64,
    /// The most memory a job may use. The service itself never gives it more than 80%.
    pub memory_gb: Option<u64>,
    /// Jobs that may wait.
    pub waiting: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            minutes: 720,
            memory_gb: None,
            waiting: 20,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scripts {
    /// Whether scripts can run at all.
    pub on: bool,
    pub agents: Agents,
}

impl Default for Scripts {
    fn default() -> Self {
        Self {
            on: true,
            agents: Agents::Ask,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub version: u32,
    /// The Blender program, if it is not in a usual place.
    pub blender: Option<String>,
    pub limits: Limits,
    pub scripts: Scripts,
    /// Earlier versions that are kept of each project.
    pub undo: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            blender: None,
            limits: Limits::default(),
            scripts: Scripts::default(),
            undo: 20,
        }
    }
}

/// A first file, so that there is something to change.
pub const FIRST: &str = "\
# Settings of the Blender plugin. Change them here or on its page.
version: 1
limits:
  minutes: 720      # the longest a job may take
  waiting: 20       # jobs that may wait
  # memory_gb: 16   # the most memory a job may use
scripts:
  on: true          # whether Python scripts can run
  agents: ask       # scripts of AI agents: ask, allow or off
undo: 20            # earlier versions kept of each project
# blender: /opt/blender/blender   # if it is not found by itself
";

impl Settings {
    pub fn parse(text: &str) -> Result<Self, String> {
        // An empty file means that nothing was changed
        let settings: Option<Self> = serde_saphyr::from_str(text).map_err(|error| {
            let error = error.without_snippet();
            let words = error
                .to_string()
                .replace("invalid u64", "This needs a whole number");
            let words = words.lines().next().unwrap_or_default();
            match error.location() {
                Some(at) if !words.contains("line ") => format!("Line {}: {words}", at.line()),
                _ => words.to_string(),
            }
        })?;
        let settings = settings.unwrap_or_default();
        settings.check()?;
        Ok(settings)
    }

    fn check(&self) -> Result<(), String> {
        let within = |name: &str, value: u64, most: u64| match (1..=most).contains(&value) {
            true => Ok(()),
            false => Err(format!("{name}: use a number from 1 to {most}")),
        };
        if self.version != 1 {
            return Err(format!("version: {} is not known; use 1", self.version));
        }
        within("limits, minutes", self.limits.minutes, 7 * 24 * 60)?;
        within("limits, waiting", self.limits.waiting as u64, 1000)?;
        within(
            "limits, memory_gb",
            self.limits.memory_gb.unwrap_or(1),
            4096,
        )?;
        within("undo", self.undo as u64, 1000)?;
        if self.blender.as_ref().is_some_and(|b| !b.starts_with('/')) {
            return Err("blender: use a full path, such as /opt/blender/blender".into());
        }
        Ok(())
    }
}

/// Changes single settings in the text and keeps the person's comments. `set` has the shape of
/// the file, with only what changes; `null` takes a setting away.
pub fn rewrite(text: &str, set: &Map<String, Value>) -> Result<String, String> {
    const ODD: &str = "This file is written in a way that cannot be changed here. Edit its text.";
    let before = Settings::parse(text)?;
    let mut wanted = json!(before);
    merge(&mut wanted, &Value::Object(set.clone()));
    let wanted: Settings = serde_json::from_value(wanted).map_err(|e| e.to_string())?;
    wanted.check()?;
    let start = if text.trim().is_empty() {
        "version: 1\n"
    } else {
        text
    };
    let document: Document = start.parse().map_err(|_| ODD)?;
    let mapping = document.as_mapping().ok_or(ODD)?;
    put(&mapping, set);
    let text = document.to_string();
    // Whatever the text looked like, it must now say exactly what was asked
    match Settings::parse(&text) {
        Ok(got) if got == wanted => Ok(text),
        _ => Err(ODD.into()),
    }
}

fn merge(into: &mut Value, from: &Value) {
    match (into, from) {
        (Value::Object(into), Value::Object(from)) => {
            for (name, value) in from {
                merge(into.entry(name.clone()).or_insert(Value::Null), value);
            }
        }
        (into, from) => *into = from.clone(),
    }
}

fn put(mapping: &Mapping, set: &Map<String, Value>) {
    for (name, value) in set {
        let name = name.as_str();
        match value {
            Value::Null => drop(mapping.remove(name)),
            Value::Object(inside) => match mapping.get_mapping(name) {
                Some(mapping) => put(&mapping, inside),
                None => {
                    let new = Mapping::new();
                    put(&new, inside);
                    mapping.set(name, new);
                }
            },
            Value::Bool(on) => mapping.set(name, *on),
            Value::Number(number) => mapping.set(name, number.as_u64().unwrap_or_default()),
            Value::String(text) => mapping.set(name, text.as_str()),
            Value::Array(_) => {}
        }
    }
}

/// The settings in use. A mistake in the file keeps the last good ones, also after a restart.
pub struct Live {
    pub text: String,
    pub settings: Settings,
    pub problem: Option<String>,
}

impl Live {
    /// `before` is what was in use until now.
    pub fn load(file: &Path, last_good: &Path, before: Option<&Settings>) -> Self {
        let text = match fs::read_to_string(file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let _ = write(file, FIRST);
                FIRST.to_string()
            }
            Err(error) => {
                return Self::fall_back(String::new(), error.to_string(), last_good, before);
            }
            Ok(text) => text,
        };
        match Settings::parse(&text) {
            Ok(settings) => {
                let _ = write(last_good, &text);
                Self {
                    text,
                    settings,
                    problem: None,
                }
            }
            Err(problem) => Self::fall_back(text, problem, last_good, before),
        }
    }

    fn fall_back(text: String, problem: String, good: &Path, before: Option<&Settings>) -> Self {
        let saved = || Settings::parse(&fs::read_to_string(good).ok()?).ok();
        let settings = before.cloned().or_else(saved).unwrap_or_else(|| {
            // Nobody knows what the person allowed, so nothing that needs allowing
            let mut careful = Settings::default();
            careful.scripts.on = false;
            careful.scripts.agents = Agents::Off;
            careful
        });
        Self {
            text,
            settings,
            problem: Some(problem),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn the_first_file_says_what_goes_without_a_file() {
        assert_eq!(Settings::parse(FIRST).unwrap(), Settings::default());
        assert_eq!(Settings::parse("").unwrap(), Settings::default());
    }

    #[test]
    fn mistakes_are_named() {
        for (text, words) in [
            ("version: 2", "version"),
            ("limits: {minutes: 0}", "minutes"),
            ("limits: {minutes: 10081}", "10080"),
            ("limits: {waiting: 0}", "waiting"),
            ("limits: {memory_gb: 0}", "memory_gb"),
            ("undo: 0", "undo"),
            ("blender: blender", "full path"),
            ("version: 1\nlimit: 1", "ine 2"),
            ("scripts: {agents: maybe}", "maybe"),
        ] {
            let error = Settings::parse(text).unwrap_err();
            assert!(error.contains(words), "{error:?} lacks {words:?}");
        }
        assert!(Settings::parse("limits: {minutes: 10080}").is_ok());
    }

    fn set(text: &str, change: Value) -> Result<String, String> {
        rewrite(text, change.as_object().unwrap())
    }

    #[test]
    fn a_change_keeps_the_rest_of_the_file() {
        let text = set(
            FIRST,
            json!({"limits": {"minutes": 60, "memory_gb": 8}, "scripts": {"agents": "off"}}),
        )
        .unwrap();
        let got = Settings::parse(&text).unwrap();
        assert_eq!((got.limits.minutes, got.limits.memory_gb), (60, Some(8)));
        assert_eq!(got.scripts.agents, Agents::Off);
        for line in [
            "# Settings of the Blender",
            "# jobs that may wait",
            "undo: 20 ",
        ] {
            assert!(
                text.contains(line) || line.contains("waiting"),
                "{line} in {text}"
            );
        }
        assert!(text.contains("# whether Python scripts can run"), "{text}");
        let text = set(&text, json!({"limits": {"memory_gb": null}})).unwrap();
        assert_eq!(Settings::parse(&text).unwrap().limits.memory_gb, None);
        let text = set(
            "",
            json!({"blender": "/opt/b/blender", "scripts": {"on": false}}),
        )
        .unwrap();
        let got = Settings::parse(&text).unwrap();
        assert_eq!(got.blender.as_deref(), Some("/opt/b/blender"));
        assert!(!got.scripts.on);
    }

    #[test]
    fn a_change_that_is_not_allowed_changes_nothing() {
        assert!(set(FIRST, json!({"limits": {"minutes": 0}})).is_err());
        assert!(set(FIRST, json!({"nonsense": 1})).is_err());
        assert!(set(FIRST, json!({"undo": "many"})).is_err());
        assert!(set("version: 7", json!({"undo": 3})).is_err());
    }

    #[test]
    fn a_broken_file_keeps_what_was_allowed_before() {
        let dir = temp_dir();
        let (file, good) = (dir.join("blender.yaml"), dir.join("good.yaml"));
        let live = Live::load(&file, &good, None);
        assert_eq!(live.settings, Settings::default());
        assert_eq!(fs::read_to_string(&file).unwrap(), FIRST);
        fs::write(&file, "scripts: {agents: allow}\nundo: 3").unwrap();
        let live = Live::load(&file, &good, None);
        assert_eq!((live.settings.undo, live.problem), (3, None));
        fs::write(&file, "undo: [").unwrap();
        let after = Live::load(&file, &good, None);
        assert_eq!(after.settings.undo, 3);
        assert_eq!(after.settings.scripts.agents, Agents::Allow);
        assert!(after.problem.is_some() && after.text == "undo: [");
        // With nothing to go by, no script runs
        fs::remove_file(&good).unwrap();
        let careful = Live::load(&file, &good, None);
        assert!(!careful.settings.scripts.on);
        let kept = Live::load(&file, &good, Some(&live.settings));
        assert_eq!(kept.settings.undo, 3);
    }
}
