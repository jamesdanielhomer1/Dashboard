//! The commands for agents, scripts and the Workflow plugin on this server. They talk to the
//! program of the plugin that already runs for this person, as an agent.

use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::Path,
    thread,
    time::Duration,
};

use plugin_kit::{By, Caller, Kind, Message, Refusal};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{commands::value_of, files::Files};

const NOT_THERE: &str = "The Blender plugin does not run for this person. \
     An administrator can look at: sudo mainlib plugin list";
/// How often a step tries again while the plugin is being restarted or updated.
const TRIES: usize = 20;
const BETWEEN: Duration = Duration::from_millis(1500);

fn ask(socket: &Path, name: &str, request: &Value) -> io::Result<Value> {
    let mut stream = UnixStream::connect(socket)?;
    let message = Message {
        caller: Caller {
            user: String::new(),
            by: By {
                kind: Kind::Agent,
                name: name.into(),
            },
        },
        request: request.clone(),
    };
    let mut line = serde_json::to_vec(&message)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(serde_json::from_str(&answer)?)
}

/// `mainlib-blender do "COMMAND" [--as NAME]`: prints the answer. More lines, such as a script,
/// may be in the text itself, or come on standard input if it ends with "-".
pub fn command(text: &str, name: &str) -> Result<bool, String> {
    let mut text = text.to_string();
    if let Some(start) = text.strip_suffix(" -") {
        text = format!("{start}\n");
        let read = io::stdin().read_to_string(&mut text);
        read.map_err(|e| e.to_string())?;
    }
    let files = Files::of_this_person()?;
    let request = json!({ "do": "command", "text": text });
    let answer = ask(&files.socket(), name, &request).map_err(|_| NOT_THERE)?;
    println!("{answer:#}");
    Ok(answer["ok"] == true)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    /// The same id is the same job, so asking again after a restart does not render twice.
    id: String,
    project: String,
    /// As in a command, such as "1-48", or as in a request. The same goes for the options.
    #[serde(default)]
    frames: Value,
    #[serde(default)]
    options: Map<String, Value>,
}

impl Step {
    fn request(&self) -> Result<Value, Refusal> {
        let read = |name: &str, value: &Value| match value.as_str() {
            Some(text) => value_of(name, text),
            None => Ok(value.clone()),
        };
        let options = self.options.iter();
        let options: Map<_, _> = options
            .map(|(name, value)| Ok((name.clone(), read(name, value)?)))
            .collect::<Result<_, Refusal>>()?;
        Ok(
            json!({ "do": "render", "id": self.project, "frames": read("frames", &self.frames)?,
            "options": options, "key": self.id, "held": true }),
        )
    }
}

/// `mainlib-blender step`: one render for a workflow. It reads JSON, waits for the job, and
/// prints one line of JSON. If this program is ended, the job is cancelled a minute later.
pub fn step() -> Result<bool, String> {
    let mut text = String::new();
    io::stdin()
        .take(64 * 1024)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    let files = Files::of_this_person()?;
    let answer = match serde_json::from_str::<Step>(&text) {
        Ok(step) => perform(&files.socket(), &step),
        Err(error) => Err(format!("The step could not be read: {error}")),
    };
    let answer = match answer {
        Ok(text) => json!({ "status": "done", "text": text }),
        Err(error) => json!({ "status": "failed", "error": error }),
    };
    println!("{answer}");
    Ok(answer["status"] == "done")
}

fn perform(socket: &Path, step: &Step) -> Result<String, String> {
    let error_of = |answer: &Value| {
        let part = |name: &str| answer[name].as_str().unwrap_or_default().to_string();
        format!("{} {}", part("error"), part("hint"))
            .trim()
            .to_string()
    };
    let patient = |request: &Value| -> Result<Value, String> {
        for _ in 0..TRIES {
            if let Ok(answer) = ask(socket, "Workflow", request) {
                return match answer["ok"] == true {
                    true => Ok(answer["job"].clone()),
                    false => Err(error_of(&answer)),
                };
            }
            thread::sleep(BETWEEN);
        }
        Err(NOT_THERE.into())
    };
    let request = step.request().map_err(|refusal| refusal.error)?;
    let mut job = patient(&request)?;
    let wait = json!({ "get": "wait", "id": job["id"] });
    loop {
        match job["status"].as_str() {
            Some("done") => {
                let folder = job["folder"].as_str().unwrap_or_default();
                let count = job["pictures"].as_u64().unwrap_or_default();
                return Ok(match count {
                    1 => format!("1 picture in {folder}"),
                    _ => format!("{count} pictures in {folder}"),
                });
            }
            Some("failed" | "cancelled") => {
                let why = job["error"].as_str().unwrap_or("It failed.");
                return Err(why.into());
            }
            _ => job = patient(&wait)?,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use plugin_kit::{Answer, Program};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::testing::temp_dir;

    /// Answers one after the other, and keeps what it was asked.
    struct Says(Mutex<Vec<Answer>>, Mutex<Vec<(Caller, Value)>>);

    impl Program for Says {
        fn answer(&self, caller: &Caller, request: Value) -> Answer {
            self.1.lock().unwrap().push((caller.clone(), request));
            self.0.lock().unwrap().remove(0)
        }
    }

    fn try_step(answers: Vec<Answer>) -> (Result<String, String>, Arc<Says>) {
        let socket = temp_dir().join("a.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let says = Arc::new(Says(Mutex::new(answers), Mutex::default()));
        let program = says.clone();
        thread::spawn(move || plugin_kit::serve(&listener, program));
        let step = json!({ "id": "run-1", "project": "robot", "frames": "1-2",
            "options": { "size": "640x360", "samples": 8, "engine": "cycles" } });
        let step = serde_json::from_value(step).unwrap();
        (perform(&socket, &step), says)
    }

    fn job(status: &str) -> Answer {
        Ok(json!({ "job": { "id": 7, "status": status, "pictures": 2, "folder": "/x/7" } }))
    }

    #[test]
    fn a_step_waits_for_its_job_and_says_where_the_pictures_are() {
        let (end, says) = try_step(vec![job("queued"), job("running"), job("done")]);
        assert_eq!(end.unwrap(), "2 pictures in /x/7");
        let asked = says.1.lock().unwrap();
        assert_eq!(asked[0].0.by.kind, Kind::Agent);
        assert_eq!(asked[0].1["key"], "run-1");
        assert_eq!(asked[0].1["held"], true);
        assert_eq!(asked[0].1["frames"], json!([1, 2]));
        let options = json!({ "size": [640, 360], "samples": 8, "engine": "cycles" });
        assert_eq!(asked[0].1["options"], options);
        assert_eq!(asked[2].1, json!({ "get": "wait", "id": 7 }));
    }

    #[test]
    fn a_step_with_odd_frames_asks_for_nothing() {
        let step = json!({ "id": "run-1", "project": "robot", "frames": "all" });
        let step = serde_json::from_value(step).unwrap();
        let why = perform(Path::new("/no/such.sock"), &step).unwrap_err();
        assert!(why.contains("frames"), "{why}");
    }

    #[test]
    fn a_step_tells_why_it_failed() {
        let failed = Ok(json!({ "job": { "id": 7, "status": "failed", "error": "No camera." } }));
        assert_eq!(try_step(vec![failed]).0.unwrap_err(), "No camera.");
        let refused = Err(Refusal::new("No project.").hint("Make one."));
        assert_eq!(
            try_step(vec![refused]).0.unwrap_err(),
            "No project. Make one."
        );
    }
}
