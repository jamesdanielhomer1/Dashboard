//! What is known about a job, and which options a render may have.

use plugin_kit::{By, Refusal};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::settings::{MOST_CHANGES, MOST_FRAMES};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Render,
    Script,
    Edit,
    New,
    /// Reads a project for the page. It is not in the list of jobs.
    Open,
    /// Finds out what works on this server. Not in the list either.
    Try,
}

impl Kind {
    pub fn is_listed(self) -> bool {
        !matches!(self, Self::Open | Self::Try)
    }

    pub fn changes_project(self) -> bool {
        matches!(self, Self::Script | Self::Edit | Self::New)
    }
}

/// The places for jobs, each with its own locked-away service.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lane {
    /// One render after the other.
    Long = 1,
    /// Everything else, so that a render of hours does not hold up a small change.
    Short = 2,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// A script of an agent that a person has to allow.
    Asking,
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl Status {
    pub fn is_over(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Progress {
    pub first: i64,
    pub last: i64,
    pub frame: i64,
    pub sample: u64,
    pub samples: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Picture {
    pub frame: i64,
    /// Its name in the folder of the job.
    pub file: String,
    pub seconds: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Job {
    pub id: u64,
    pub kind: Kind,
    pub project: String,
    pub by: By,
    pub status: Status,
    pub created: u64,
    pub started: Option<u64>,
    pub ended: Option<u64>,
    /// For a render: the engine, size and so on. What is left out is as in the project.
    #[serde(default)]
    pub options: Map<String, Value>,
    /// The first and the last frame.
    pub frames: Option<[i64; 2]>,
    pub progress: Option<Progress>,
    #[serde(default)]
    pub pictures: Vec<Picture>,
    pub error: Option<String>,
    /// The line of a script with the mistake.
    pub line: Option<u64>,
    /// What a script or a change did.
    pub result: Option<Value>,
    /// A script, or the changes.
    #[serde(default)]
    pub content: Value,
    /// Says which job it is, for whoever may ask for the same one twice.
    pub key: Option<String>,
    /// Someone waits for it: if they stop asking, it is cancelled.
    #[serde(default)]
    pub held: bool,
}

impl Job {
    pub fn lane(&self) -> Lane {
        match self.kind {
            Kind::Render => Lane::Long,
            _ => Lane::Short,
        }
    }

    /// Part of it that is done, from 0 to 1.
    pub fn part(&self) -> f64 {
        let Some(p) = &self.progress else {
            return if self.status == Status::Done { 1. } else { 0. };
        };
        if self.status == Status::Done {
            return 1.;
        }
        let of = (p.last - p.first + 1).max(1) as f64;
        // What a job.py says is not to be trusted, so a sample never counts for more than a frame
        let sample = (p.sample as f64 / p.samples.max(1) as f64).min(1.);
        ((self.pictures.len() as f64 + sample) / of).clamp(0., 1.)
    }

    /// What the page and agents see in the list. The content may be long, so it comes apart.
    pub fn summary(&self) -> Value {
        let mut all = json!(self);
        all["percent"] = json!((self.part() * 100.).floor());
        if let Some(all) = all.as_object_mut() {
            all.remove("content");
            all.remove("held");
            all.retain(|_, value| !value.is_null());
        }
        // An animation can have thousands of pictures; the page asks for them by frame
        all["pictures"] = self.pictures.len().into();
        all["frame_list"] = match self.pictures.len() {
            0..=500 => json!(self.pictures.iter().map(|p| p.frame).collect::<Vec<_>>()),
            _ => json!([
                self.pictures[0].frame,
                self.pictures.last().map(|p| p.frame)
            ]),
        };
        all["words"] = self.words().into();
        all
    }

    /// What it does, in a few words.
    pub fn words(&self) -> String {
        match self.kind {
            Kind::Render => match self.frames {
                Some([a, b]) if a != b => format!("Render frames {a} to {b}"),
                Some([a, _]) => format!("Render frame {a}"),
                None => "Render".into(),
            },
            Kind::Script => {
                let lines = self.content.as_str().unwrap_or_default().trim().lines();
                match lines.count() {
                    1 => "Script, 1 line".into(),
                    n => format!("Script, {n} lines"),
                }
            }
            Kind::Edit => match self.content.as_array().map_or(0, Vec::len) {
                1 => words_of(&self.content[0]),
                n => format!("{n} changes"),
            },
            Kind::New => "New project".into(),
            Kind::Open => "Open".into(),
            Kind::Try => "Check this server".into(),
        }
    }
}

fn words_of(change: &Value) -> String {
    let name = |field: &str| change[field].as_str().unwrap_or_default();
    let object = name("object");
    match name("change") {
        "add" => format!("Add {}", name("shape")),
        "delete" => format!("Delete {object}"),
        "duplicate" => format!("Duplicate {object}"),
        "key" => format!("Key {object}"),
        "clear-keys" => format!("Clear keys of {object}"),
        "frames" => "Change the frames".into(),
        "use-camera" => format!("Use {object} as the camera"),
        _ => format!("Change {object}"),
    }
}

// ---------------------------------------------------------------- what a request may contain

fn number(name: &str, value: &Value, low: f64, high: f64) -> Result<f64, Refusal> {
    match value.as_f64() {
        Some(n) if (low..=high).contains(&n) => Ok(n),
        _ => Err(Refusal::new(format!("{name} is a number from {low} to {high}.")).field(name)),
    }
}

fn whole(name: &str, value: &Value, low: i64, high: i64) -> Result<i64, Refusal> {
    match value.as_i64() {
        Some(n) if (low..=high).contains(&n) => Ok(n),
        _ => {
            Err(Refusal::new(format!("{name} is a whole number from {low} to {high}.")).field(name))
        }
    }
}

fn one_of(name: &str, value: &Value, all: &[&str]) -> Result<(), Refusal> {
    match value.as_str() {
        Some(text) if all.contains(&text) => Ok(()),
        _ => Err(Refusal::new(format!("{name} is one of: {}.", all.join(", "))).field(name)),
    }
}

pub const SHAPES: [&str; 10] = [
    "cube", "sphere", "cylinder", "cone", "torus", "plane", "point", "sun", "area", "camera",
];

pub fn check_options(options: &Map<String, Value>) -> Result<(), Refusal> {
    for (name, value) in options {
        match name.as_str() {
            "engine" => one_of(name, value, &["cycles", "eevee"])?,
            "device" => one_of(name, value, &["auto", "gpu", "cpu"])?,
            "format" => one_of(name, value, &["png", "jpeg", "exr"])?,
            "samples" => drop(whole(name, value, 1, 65_536)?),
            "scale" => drop(whole(name, value, 1, 100)?),
            "denoise" if value.is_boolean() => {}
            "denoise" => return Err(Refusal::new("denoise is true or false.").field(name)),
            "size" => {
                let sides = value.as_array().filter(|sides| sides.len() == 2);
                let sides = sides.ok_or(Refusal::new("size is a width and a height.").field(name));
                for side in sides? {
                    whole(name, side, 4, 16_384)?;
                }
            }
            _ => {
                return Err(
                    Refusal::new(format!("{name} is not an option of a render."))
                        .field(name)
                        .hint("Use: engine, device, size, scale, samples, format, denoise"),
                );
            }
        }
    }
    Ok(())
}

pub fn check_frames(frames: &Value) -> Result<Option<[i64; 2]>, Refusal> {
    if frames.is_null() {
        return Ok(None);
    }
    let bad = || Refusal::new("frames is the first and the last frame.").field("frames");
    let [first, last] = frames.as_array().map(Vec::as_slice).ok_or_else(bad)? else {
        return Err(bad());
    };
    let first = whole("frames", first, 0, 1_048_574)?;
    let last = whole("frames", last, 0, 1_048_574)?;
    if last < first {
        return Err(Refusal::new("The last frame comes before the first one.").field("frames"));
    }
    if last - first >= MOST_FRAMES {
        return Err(Refusal::new(format!(
            "One job has at most {MOST_FRAMES} frames."
        )));
    }
    Ok(Some([first, last]))
}

/// Checks changes to objects, so that job.py only gets what it knows.
pub fn check_changes(changes: &Value) -> Result<(), Refusal> {
    let changes = changes.as_array().filter(|c| !c.is_empty());
    let changes = changes.ok_or_else(|| Refusal::new("There is nothing to change."))?;
    if changes.len() > MOST_CHANGES {
        return Err(Refusal::new(format!(
            "One job has at most {MOST_CHANGES} changes."
        )));
    }
    changes.iter().try_for_each(check_change)
}

fn check_change(change: &Value) -> Result<(), Refusal> {
    let kind = change["change"].as_str().unwrap_or_default();
    let (needed, may): (&[&str], &[&str]) = match kind {
        "set" => (
            &["object"],
            &[
                "location",
                "rotation",
                "scale",
                "hidden",
                "rename",
                "material",
                "color",
                "metallic",
                "roughness",
                "glow",
                "power",
                "lens",
            ],
        ),
        "add" => (&["shape"], &["name", "location"]),
        "delete" | "duplicate" | "clear-keys" | "use-camera" => (&["object"], &[]),
        "key" => (&["object", "frame"], &[]),
        "frames" => (&[], &["start", "end", "now"]),
        _ => {
            return Err(Refusal::new(format!("{kind:?} is not a change."))
                .hint("Use: set, add, delete, duplicate, key, clear-keys, frames, use-camera"));
        }
    };
    if let Some(name) = needed.iter().find(|name| change[**name].is_null()) {
        return Err(Refusal::new(format!("{kind} needs {name}.")).field(name));
    }
    for (name, value) in change.as_object().into_iter().flatten() {
        if name != "change" && !needed.contains(&name.as_str()) && !may.contains(&name.as_str()) {
            return Err(Refusal::new(format!("{kind} cannot have {name}."))
                .field(name)
                .hint(format!("Use: {}", [needed, may].concat().join(", "))));
        }
        check_value(name, value)?;
    }
    Ok(())
}

fn check_value(name: &str, value: &Value) -> Result<(), Refusal> {
    match name {
        "location" | "rotation" | "scale" | "color" => {
            let three = value.as_array().filter(|v| v.len() == 3);
            let three =
                three.ok_or_else(|| Refusal::new(format!("{name} has three numbers.")).field(name));
            let (low, high) = if name == "color" {
                (0., 1.)
            } else {
                (-1e6, 1e6)
            };
            for one in three? {
                number(name, one, low, high)?;
            }
        }
        "object" | "rename" | "name" => {
            let text = value.as_str().unwrap_or_default();
            // Blender's own limit for a name is 255 bytes since 5.0, and 63 before
            if text.trim().is_empty() || text.len() > 255 || text.contains(char::is_control) {
                return Err(Refusal::new(format!("{name} is a name of one line.")).field(name));
            }
        }
        "material" if value.is_null() || value.is_string() => {}
        "hidden" if value.is_boolean() => {}
        "material" => return Err(Refusal::new("material is a name.").field(name)),
        "hidden" => return Err(Refusal::new("hidden is true or false.").field(name)),
        "metallic" | "roughness" => drop(number(name, value, 0., 1.)?),
        "glow" => drop(number(name, value, 0., 1e5)?),
        "power" => drop(number(name, value, 0., 1e7)?),
        "lens" => drop(number(name, value, 1., 5000.)?),
        "frame" | "start" | "end" | "now" => drop(whole(name, value, 0, 1_048_574)?),
        "shape" => one_of(name, value, &SHAPES)?,
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use plugin_kit::Caller;

    use super::*;

    pub fn job(kind: Kind) -> Job {
        Job {
            id: 1,
            kind,
            project: "robot".into(),
            by: Caller::person("alex").by,
            status: Status::Running,
            created: 1,
            started: None,
            ended: None,
            options: Map::new(),
            frames: None,
            progress: None,
            pictures: Vec::new(),
            error: None,
            line: None,
            result: None,
            content: Value::Null,
            key: None,
            held: false,
        }
    }

    #[test]
    fn progress_counts_frames_and_samples() {
        let mut job = job(Kind::Render);
        assert_eq!(job.part(), 0.);
        job.progress = Some(Progress {
            first: 1,
            last: 4,
            frame: 2,
            sample: 32,
            samples: 64,
        });
        assert_eq!(job.part(), 0.125);
        let picture = |frame| Picture {
            frame,
            file: String::new(),
            seconds: 1.,
        };
        job.pictures = vec![picture(1)];
        assert_eq!(job.part(), 0.375);
        assert_eq!(job.summary()["percent"], 37.);
        assert_eq!(job.summary()["frame_list"], json!([1]));
        job.progress.as_mut().unwrap().sample = 1_000_000;
        assert_eq!(job.part(), 0.5);
        job.status = Status::Done;
        assert_eq!(job.part(), 1.);
        job.pictures = (0..501).map(picture).collect();
        assert_eq!(job.summary()["frame_list"], json!([0, 500]));
        assert_eq!(job.summary()["pictures"], 501);
    }

    #[test]
    fn a_job_says_what_it_does() {
        let mut render = job(Kind::Render);
        render.frames = Some([1, 1]);
        assert_eq!(render.words(), "Render frame 1");
        render.frames = Some([1, 9]);
        assert_eq!(render.words(), "Render frames 1 to 9");
        let mut script = job(Kind::Script);
        script.content = "a\nb\n".into();
        assert_eq!(script.words(), "Script, 2 lines");
        assert!(script.summary().get("content").is_none());
        script.content = "a".into();
        assert_eq!(script.words(), "Script, 1 line");
        let mut edit = job(Kind::Edit);
        for (change, words) in [
            (json!({"change": "add", "shape": "cube"}), "Add cube"),
            (json!({"change": "set", "object": "A"}), "Change A"),
            (json!({"change": "delete", "object": "A"}), "Delete A"),
            (json!({"change": "duplicate", "object": "A"}), "Duplicate A"),
            (
                json!({"change": "use-camera", "object": "A"}),
                "Use A as the camera",
            ),
        ] {
            edit.content = json!([change]);
            assert_eq!(edit.words(), words);
        }
        edit.content = json!([1, 2, 3]);
        assert_eq!(edit.words(), "3 changes");
    }

    #[test]
    fn options_are_checked() {
        let check = |value: Value| check_options(value.as_object().unwrap());
        check(
            json!({"engine": "cycles", "device": "auto", "size": [1920, 1080], "scale": 100,
            "samples": 1, "format": "exr", "denoise": true}),
        )
        .unwrap();
        for (bad, field) in [
            (json!({"engine": "povray"}), "engine"),
            (json!({"size": [1920]}), "size"),
            (json!({"size": [1920, 3]}), "size"),
            (json!({"scale": 101}), "scale"),
            (json!({"samples": 0}), "samples"),
            (json!({"samples": 1.5}), "samples"),
            (json!({"device": "abacus"}), "device"),
            (json!({"format": "bmp"}), "format"),
            (json!({"denoise": "yes"}), "denoise"),
            (json!({"output": "/etc"}), "output"),
        ] {
            assert_eq!(check(bad).unwrap_err().field.as_deref(), Some(field));
        }
    }

    #[test]
    fn frames_are_checked() {
        assert_eq!(check_frames(&Value::Null).unwrap(), None);
        assert_eq!(check_frames(&json!([3, 3])).unwrap(), Some([3, 3]));
        for bad in [
            json!([2, 1]),
            json!([1]),
            json!("1-2"),
            json!([-1, 1]),
            json!([0, 100_000]),
        ] {
            assert!(check_frames(&bad).is_err(), "{bad}");
        }
        assert!(check_frames(&json!([1, 100_000])).is_ok());
    }

    #[test]
    fn changes_are_checked() {
        let good = json!([
            {"change": "set", "object": "A", "location": [1, 2.5, -3], "color": [0, 1, 0.5],
             "hidden": true, "material": null, "roughness": 1, "rename": "B"},
            {"change": "add", "shape": "sun"},
            {"change": "key", "object": "A", "frame": 0},
            {"change": "frames", "end": 9},
            {"change": "delete", "object": "A"},
            {"change": "duplicate", "object": "A"},
            {"change": "clear-keys", "object": "A"},
            {"change": "use-camera", "object": "A".repeat(255)},
        ]);
        check_changes(&good).unwrap();
        for bad in [
            json!([]),
            json!({}),
            json!([{"change": "explode"}]),
            json!([{"change": "set"}]),
            json!([{"change": "set", "object": ""}]),
            json!([{"change": "set", "object": "A", "script": "x"}]),
            json!([{"change": "set", "object": "A", "location": [1, 2]}]),
            json!([{"change": "set", "object": "A", "color": [1, 2, 0]}]),
            json!([{"change": "set", "object": "A", "hidden": 1}]),
            json!([{"change": "add", "shape": "teapot"}]),
            json!([{"change": "delete", "object": "A", "location": [0, 0, 0]}]),
            json!([{"change": "key", "object": "A"}]),
            json!([{"change": "key", "object": "A", "frame": -1}]),
            json!([{"change": "frames", "end": 2_000_000}]),
            json!([{"change": "set", "object": "A".repeat(256)}]),
            json!([{"change": "set", "object": "A\nB"}]),
            json!([{"change": "set", "object": "A", "material": 1}]),
            json!([{"change": "set", "object": "A", "metallic": 1.1}]),
            json!([{"change": "set", "object": "A", "roughness": -0.1}]),
            json!([{"change": "set", "object": "A", "glow": -1}]),
            json!([{"change": "set", "object": "A", "power": -1}]),
            json!([{"change": "set", "object": "A", "lens": 0}]),
        ] {
            assert!(check_changes(&bad).is_err(), "{bad}");
        }
        let most = vec![json!({"change": "frames"}); MOST_CHANGES];
        check_changes(&most.into()).unwrap();
        let many = vec![json!({"change": "frames"}); MOST_CHANGES + 1];
        assert!(check_changes(&many.into()).is_err());
    }
}
