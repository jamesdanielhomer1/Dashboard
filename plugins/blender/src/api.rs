//! What the page and agents can ask. Every request comes through here, with who is asking.

use std::{sync::Arc, time::Duration};

use plugin_kit::{Answer, By, Caller, Events, Kind as Asks, Program, Refusal};
use serde_json::{Value, json};

use crate::{
    commands,
    files::{as_text, piece},
    record::{Job, Status},
    settings::{PIECE, WAIT},
    studio::{Studio, text},
};

pub struct Api(pub Arc<Studio>);

/// The same for agents on this server. They reach it through a socket that only programs of the
/// person can open, and they are never taken for the person.
pub struct ForAgents(pub Arc<Studio>);

impl Program for Api {
    fn answer(&self, caller: &Caller, request: Value) -> Answer {
        answer(&self.0, caller, &request)
    }

    fn events(&self) -> Option<&Events> {
        Some(&self.0.events)
    }
}

impl Program for ForAgents {
    fn answer(&self, caller: &Caller, request: Value) -> Answer {
        let name: String = caller
            .by
            .name
            .chars()
            .filter(|c| !c.is_control())
            .take(40)
            .collect();
        let name = name.trim();
        let by = By {
            kind: Asks::Agent,
            name: if name.is_empty() { "An agent" } else { name }.into(),
        };
        let caller = Caller {
            user: caller.user.clone(),
            by,
        };
        answer(&self.0, &caller, &request)
    }
}

pub fn answer(studio: &Studio, caller: &Caller, request: &Value) -> Answer {
    if request["tile"].is_string() {
        return Ok(tile(studio));
    }
    match (request["get"].as_str(), request["do"].as_str()) {
        (Some(what), _) => get(studio, caller, what, request),
        (_, Some(action)) => act(studio, caller, action, request),
        _ => Err(Refusal::new("Say what to get or to do.")),
    }
}

/// The number of a job. The page sends it as text, because the action log wants that.
fn number(request: &Value) -> Result<u64, Refusal> {
    let id = &request["id"];
    let id = id.as_u64().or_else(|| id.as_str()?.parse().ok());
    id.ok_or_else(|| Refusal::new("Say which job, by its number.").field("id"))
}

fn get(studio: &Studio, caller: &Caller, what: &str, request: &Value) -> Answer {
    let from = request["from"].as_u64().unwrap_or(0);
    match what {
        "all" => {
            let state = studio.state();
            let listed = state.jobs.iter().filter(|job| job.kind.is_listed());
            Ok(json!({
                "projects": studio.projects(&state),
                "jobs": listed.map(Job::summary).collect::<Vec<_>>(),
                "settings": studio.settings(&state),
                "ability": state.ability,
                "paused": state.paused,
                "folder": studio.folder.path,
            }))
        }
        "scene" => studio.scene(text(request, "id"), &caller.by),
        "shapes" => {
            let mut file = studio.shapes(text(request, "id"), text(request, "stamp"))?;
            part(&mut file, from)
        }
        "picture" => {
            let frame = request["frame"].as_i64().unwrap_or_default();
            let original = request["original"] == true;
            let (mut file, name) = studio.picture(number(request)?, frame, original)?;
            let mut answer = part(&mut file, from)?;
            answer["name"] = name.into();
            Ok(answer)
        }
        "log" => {
            let id = number(request)?;
            studio.job(id)?;
            let Ok(mut file) = std::fs::File::open(studio.files.log(id)) else {
                return Ok(json!({ "text": "", "next": 0 }));
            };
            let size = file.metadata().map_or(0, |m| m.len());
            // Of a long log only the end, unless the page goes on from where it was
            const END: u64 = 256 * 1024;
            let start = if size > from + END { size - END } else { from };
            let (bytes, _) = piece(&mut file, start, END).map_err(cannot_read)?;
            Ok(
                json!({ "text": String::from_utf8_lossy(&bytes), "from": start,
                "next": start + bytes.len() as u64 }),
            )
        }
        "job" => {
            let job = studio.job(number(request)?)?;
            let mut all = studio.with_files(&job);
            all["content"] = job.content;
            Ok(json!({ "job": all }))
        }
        "wait" => {
            let most = request["seconds"]
                .as_u64()
                .map_or(WAIT, Duration::from_secs);
            Ok(json!({ "job": studio.wait(number(request)?, most)? }))
        }
        "help" => Ok(commands::help()),
        _ => Err(Refusal::new(format!("There is no {what:?} to get."))),
    }
}

fn cannot_read(error: std::io::Error) -> Refusal {
    Refusal::new(format!("The file could not be read: {error}."))
}

/// A part of a file as text. The page asks again until it has everything.
fn part(file: &mut std::fs::File, from: u64) -> Answer {
    let (bytes, size) = piece(file, from, PIECE).map_err(cannot_read)?;
    let next = from + bytes.len() as u64;
    Ok(json!({ "data": as_text(&bytes), "size": size, "next": next }))
}

pub fn act(studio: &Studio, caller: &Caller, action: &str, request: &Value) -> Answer {
    let done = |result: Result<(), Refusal>| result.map(|()| json!({}));
    let job = |result: Result<Value, Refusal>| result.map(|job| json!({ "job": job }));
    let id = text(request, "id");
    match action {
        "render" => job(studio.render(caller, request)),
        "edit" => job(studio.edit(caller, id, &request["changes"])),
        "script" => job(studio.script(caller, id, text(request, "script"))),
        "new" => job(studio.new_project(caller, id)),
        "open" => studio.open_again(id, &caller.by),
        "undo" => studio.step(caller, id, true),
        "redo" => studio.step(caller, id, false),
        "cancel" => done(studio.cancel(caller, number(request)?)),
        "again" => job(studio.again(caller, number(request)?)),
        "allow" => done(studio.answer(caller, number(request)?, true)),
        "decline" => done(studio.answer(caller, number(request)?, false)),
        "first" => done(studio.first(caller, number(request)?)),
        "remove" => {
            let pictures = request["pictures"] == true;
            done(studio.remove(caller, number(request)?, pictures))
        }
        "pause" => done(studio.pause(caller, request["on"] == true)),
        "settings" => studio.set(caller, request),
        "check" => {
            studio.try_out(true);
            Ok(json!({}))
        }
        "command" => commands::run(studio, caller, text(request, "text")),
        _ => Err(Refusal::new(format!("There is no {action:?} to do."))),
    }
}

/// What the tile on a dashboard shows.
fn tile(studio: &Studio) -> Value {
    let state = studio.state();
    let status = |job: &Job| match job.status {
        Status::Asking => "blocked",
        Status::Queued => "queued",
        Status::Running => "running",
        Status::Done => "done",
        Status::Failed => "failed",
        Status::Cancelled => "cancelled",
    };
    let line = |job: &Job| {
        let text = match job.status {
            Status::Asking => format!("{} asks to run it", job.by.name),
            Status::Running => format!("{:.0}%", job.part() * 100.),
            _ => job.error.clone().unwrap_or_default(),
        };
        json!({ "title": format!("{}: {}", job.project, job.words()), "status": status(job),
            "text": text, "open": job.id.to_string() })
    };
    let listed = || state.jobs.iter().filter(|job| job.kind.is_listed());
    let now = listed().filter(|job| job.status == Status::Asking);
    let now = now.chain(listed().filter(|job| job.status == Status::Running));
    let now = now.chain(listed().filter(|job| job.status == Status::Queued));
    let over = listed().rev().filter(|job| job.status.is_over()).take(3);
    let tasks: Vec<_> = now.chain(over).take(8).map(line).collect();
    let mut answer = json!({ "tasks": tasks });
    if let Some(problem) = &state.ability.problem {
        answer["text"] = json!(problem);
        answer["status"] = json!("failed");
    } else if let Some(job) = listed().find(|job| job.status == Status::Running) {
        answer["title"] = json!(job.project);
        answer["status"] = json!("running");
        answer["progress"] = json!((job.part() * 100.).floor());
        answer["open"] = json!(job.id.to_string());
    } else if state.paused {
        answer["text"] = json!("Renders are paused");
    } else if tasks_empty(&answer) {
        answer["text"] = json!("Nothing to render");
    }
    answer
}

fn tasks_empty(answer: &Value) -> bool {
    answer["tasks"].as_array().is_none_or(Vec::is_empty)
}
