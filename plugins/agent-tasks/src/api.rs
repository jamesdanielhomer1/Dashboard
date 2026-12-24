//! The requests of the page. A request with `do` changes something; one with `get` only reads.
//! Text commands become the same requests in `commands.rs`, so both go through these checks.

use std::{fs, path::Path, sync::Arc};

use plugin_kit::{Answer, Caller, Events, Program};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    commands, git,
    local::Local,
    office::{Done, New, Office, no, sentence, text_of},
    record::{Choice, From, Need, Status, StepStatus},
    run::How,
    settings::{CHATS_SHOWN, LIMIT, LONGEST_MESSAGE, MINUTES, usual_effort},
};

pub struct Api(pub Arc<Office>);

impl Program for Api {
    fn answer(&self, caller: &Caller, request: Value) -> Answer {
        self.0.answer_request(caller, request)
    }

    fn events(&self) -> Option<&Events> {
        Some(&self.0.events)
    }
}

/// What a request can carry. Each request uses some of these.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Fields {
    /// The agent it is about.
    id: String,
    text: String,
    title: String,
    folder: String,
    model: Option<String>,
    effort: Option<String>,
    thinking: Option<bool>,
    limit: Option<f64>,
    minutes: Option<u32>,
    own_copy: bool,
    ask: String,
    question: usize,
    all: bool,
    how: String,
    step: Option<String>,
    path: String,
    item: String,
    chat: String,
    find: String,
    key: String,
    on: bool,
    branch_too: bool,
    name: String,
    via: String,
    url: String,
    think: bool,
}

/// What only a person may do. An agent that answers its own questions has no use for them.
const ONLY_PEOPLE: [&str; 16] = [
    "answer",
    "allow",
    "merge",
    "step-move",
    "step-skip",
    "stop",
    "continue",
    "trust",
    "key",
    "limits",
    "remove",
    "chat-delete",
    "model-add",
    "model-remove",
    "clear",
    "unqueue",
];

impl Office {
    pub fn answer_request(self: &Arc<Self>, caller: &Caller, request: Value) -> Answer {
        if let Some(command) = request["command"].as_str() {
            let request = commands::read(command)?;
            return match request["get"] == "help" {
                true => Ok(json!({ "commands": commands::help() })),
                false => self.answer_request(caller, request),
            };
        }
        if let Some(tile) = request["tile"].as_str() {
            return self.tile(tile, &request["settings"]);
        }
        let fields: Fields = serde_json::from_value(request.clone())
            .map_err(|e| no(format!("The request has a field that does not fit: {e}")))?;
        if fields.text.len() > LONGEST_MESSAGE {
            return Err(no("That is too long.").field("text"));
        }
        match (request["get"].as_str(), request["do"].as_str()) {
            (Some(what), None) => self.get(what, &fields),
            (None, Some(what)) => {
                if !caller.is_person() && ONLY_PEOPLE.contains(&what) {
                    return Err(no("Only a person can do that.").hint("Ask them."));
                }
                self.act(what, fields)
            }
            _ => Err(no("That request is not known here.").hint("The command help lists all.")),
        }
    }

    fn get(&self, what: &str, f: &Fields) -> Answer {
        let live = |id: &str| -> Done<Value> {
            let desk = self.desk(id)?;
            let state = desk.lock();
            Ok(json!(state.live.as_ref().map(|l| &l.message)))
        };
        Ok(match what {
            "everything" => self.everything(),
            "agent" => json!({ "agent": self.view(&self.desk(&f.id)?.lock()) }),
            "chat" => {
                let chat = self.desk(&f.id)?.lock().agent.chat.clone();
                json!({ "chat": chat, "messages": self.files.messages(&chat), "live": live(&f.id)? })
            }
            "chats" => json!({ "chats": self.find_chats(&f.find) }),
            "past-chat" => {
                let chat = self
                    .files
                    .chat(&f.chat)
                    .ok_or_else(|| no("There is no such chat."))?;
                json!({ "chat": chat, "messages": self.files.messages(&chat.id) })
            }
            "diff" => json!({ "diff": self.diff(&f.id, f.step.as_deref(), &f.path)? }),
            "log" => {
                self.desk(&f.id)?;
                json!({ "log": self.files.whole_log(&f.id) })
            }
            "folder" => self.about_folder(&f.folder)?,
            "folders" => json!({ "folders": self.folders(&f.folder) }),
            _ => return Err(no(format!("There is nothing called {what} to get."))),
        })
    }

    fn act(self: &Arc<Self>, what: &str, f: Fields) -> Answer {
        let id = f.id.as_str();
        let step = f.step.clone().unwrap_or_default();
        match what {
            "start" => {
                let model = f.model.clone();
                let with = choice(
                    None,
                    &f,
                    model.unwrap_or(crate::settings::MODELS[0].0.into()),
                );
                let id = self.create(New {
                    task: f.text,
                    title: f.title,
                    folder: f.folder,
                    own_copy: f.own_copy,
                    with,
                    limit: f.limit.unwrap_or(LIMIT),
                    minutes: f.minutes.unwrap_or(MINUTES),
                })?;
                return Ok(json!({ "id": id }));
            }
            "send" => {
                let now = self.desk(id)?.lock().agent.with.clone();
                let model = f.model.clone().unwrap_or(now.model.clone());
                self.send(id, &f.text, Some(choice(Some(&now), &f, model)))?;
            }
            "choose" => {
                let now = self.desk(id)?.lock().agent.with.clone();
                let model = f.model.clone().unwrap_or(now.model.clone());
                self.choose(id, choice(Some(&now), &f, model))?;
            }
            "stop" => self.stop(id)?,
            "continue" => self.go_on(id)?,
            "again" => self.again(id)?,
            "answer" => self.answer(id, &f.ask, f.question, &f.text, f.all)?,
            "allow" => {
                let how = match f.how.as_str() {
                    "once" => How::Once,
                    "always" => How::Always,
                    "no" => How::No(f.text),
                    _ => return Err(no("Say how: once, always or no.").field("how")),
                };
                self.allow(id, &f.ask, how)?;
            }
            "unqueue" => self.set(id, |agent| {
                let at = agent.queue.iter().position(|m| m.id == f.item && !m.answer);
                agent
                    .queue
                    .remove(at.ok_or("that message is not waiting any more")?);
                Ok(())
            })?,
            "clear" => self.set(id, |agent| {
                agent.queue.retain(|m| m.answer);
                Ok(())
            })?,
            "step-add" => self.set(id, |agent| {
                agent.add_step(&f.text, "", From::Person, None).map(drop)
            })?,
            "step-move" => self.set(id, |agent| agent.move_step(&step, f.how == "up"))?,
            "step-skip" => self.set(id, |agent| agent.skip_step(&step, f.on))?,
            "title" => self.set(id, |agent| {
                match crate::record::title_of(&f.text).as_str() {
                    "" => return Err("give it a name".into()),
                    title => agent.title = title.to_string(),
                }
                Ok(())
            })?,
            "limits" => {
                let (limit, minutes) = {
                    let desk = self.desk(id)?;
                    let state = desk.lock();
                    (state.agent.limit, state.agent.minutes)
                };
                self.limits(id, f.limit.unwrap_or(limit), f.minutes.unwrap_or(minutes))?;
            }
            "seen" => self.set(id, |agent| {
                agent.news = false;
                Ok(())
            })?,
            "merge" => return self.merge(id),
            "remove" => self.remove(id, f.branch_too)?,
            "new-chat" => self.new_chat(id)?,
            "chat-open" => return Ok(json!({ "id": self.open_chat(&f.chat)? })),
            "chat-delete" => self.delete_chat(&f.chat)?,
            "key" => self.set_key(f.key.trim())?,
            "trust" => {
                let folder = self.folder(&f.folder)?;
                let saved = self.files.trust(&folder.to_string_lossy(), f.on);
                saved.map_err(|e| sentence(e.to_string()))?;
                self.tell_all();
            }
            "model-add" => self.try_local(Local {
                name: f.name.trim().into(),
                via: f.via.trim().into(),
                url: f.url.trim().into(),
                think: f.think,
            })?,
            "model-remove" => {
                crate::local::remove(&self.files.settings, &f.name).map_err(sentence)?;
                self.tell_all();
            }
            _ => return Err(no(format!("There is nothing called {what} to do."))),
        }
        Ok(json!({}))
    }

    fn set_key(&self, key: &str) -> Done {
        let plain = key.chars().all(|c| c.is_ascii_graphic());
        if !key.is_empty() && !(key.starts_with("sk-ant-") && plain && key.len() < 300) {
            return Err(no("That is not an Anthropic API key.")
                .field("key")
                .hint("It starts with sk-ant-."));
        }
        self.files
            .set_key(key)
            .map_err(|e| sentence(e.to_string()))?;
        self.tell_all();
        Ok(())
    }

    /// Past chats whose title or text has these words, the newest first.
    fn find_chats(&self, words: &str) -> Vec<Value> {
        let words = words.to_lowercase();
        let open: Vec<_> = self
            .desks()
            .iter()
            .map(|d| d.lock().agent.chat.clone())
            .collect();
        let chats = self.files.chats().into_iter().filter_map(|chat| {
            let messages = self.files.messages(&chat.id);
            let last = messages
                .last()
                .map(text_of)
                .filter(|_| !messages.is_empty())?;
            let has = |text: &str| text.to_lowercase().contains(&words);
            if !(has(&chat.title) || messages.iter().any(|m| has(&text_of(m)))) {
                return None;
            }
            let mut view = json!(chat);
            view["count"] = messages.len().into();
            view["last"] = crate::record::line(&last).into();
            view["open"] = open.contains(&chat.id).into();
            Some(view)
        });
        chats.take(CHATS_SHOWN).collect()
    }

    /// What someone should know before an agent works in a folder.
    fn about_folder(&self, typed: &str) -> Done<Value> {
        let folder = self.folder(typed)?;
        let git = git::repository(&folder);
        let mut rules = git::own_rules(&folder);
        if let Some((top, _)) = &git
            && *top != folder
        {
            rules.extend(git::own_rules(top));
        }
        let path = folder.display().to_string();
        Ok(json!({
            "branch": git.map(|(_, branch)| branch),
            "rules": rules,
            "trusted": self.files.trusted().contains(&path),
            "folder": path,
        }))
    }

    /// Folders to offer while someone types: those used before, or those inside what is typed.
    fn folders(&self, typed: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        if typed.trim().is_empty() {
            found.extend(self.files.chats().into_iter().map(|c| c.folder));
        }
        let typed = if typed.trim().is_empty() {
            "~/"
        } else {
            typed.trim()
        };
        let (start, part) = typed.rsplit_once('/').unwrap_or(("~", typed));
        let start = if start.is_empty() { "/" } else { start };
        if let Ok(folder) = self.folder(start) {
            let mut inside: Vec<_> = fs::read_dir(&folder)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|name| {
                    name.starts_with(part) && (!name.starts_with('.') || part.starts_with('.'))
                })
                .map(|name| folder.join(name).display().to_string())
                .collect();
            inside.sort();
            found.extend(inside);
        }
        let mut seen = std::collections::HashSet::new();
        found.retain(|f| Path::new(f).is_dir() && seen.insert(f.clone()));
        found.truncate(30);
        found
    }

    /// What the two tiles show.
    fn tile(&self, tile: &str, settings: &Value) -> Answer {
        let word = |agent: &crate::record::Agent| match agent.status {
            Status::Running => "running",
            Status::Blocked => "blocked",
            Status::Paused | Status::Ready => "queued",
            Status::Done => "done",
            Status::Failed => "failed",
        };
        let desks = self.desks();
        if tile == "state" {
            let tasks: Vec<_> = desks.iter().map(|desk| {
                let agent = &desk.lock().agent;
                json!({ "title": agent.title, "status": word(agent), "text": says(agent), "open": agent.id })
            }).collect();
            return Ok(match tasks.is_empty() {
                true => json!({ "text": "No agents yet. Start one on the Agents tab." }),
                false => json!({ "tasks": tasks }),
            });
        }
        // An agent is named by its title or its id. Without a name it is the newest one.
        let name = settings["agent"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        let fits = |desk: &&Arc<crate::office::Desk>| {
            let agent = &desk.lock().agent;
            name.is_empty() || agent.id == name || agent.title.to_lowercase().contains(&name)
        };
        let Some(desk) = desks.iter().find(fits) else {
            let words = if name.is_empty() {
                "No agents yet.".into()
            } else {
                format!("There is no agent called {name}.")
            };
            return Ok(json!({ "text": words }));
        };
        let agent = &desk.lock().agent;
        let steps: Vec<_> = agent
            .steps
            .iter()
            .filter(|s| s.status != StepStatus::Skipped)
            .collect();
        let done = steps
            .iter()
            .filter(|s| s.status == StepStatus::Done)
            .count();
        Ok(json!({
            "title": agent.title,
            "status": word(agent),
            "text": says(agent),
            "progress": (!steps.is_empty()).then(|| done * 100 / steps.len().max(1)),
            "open": agent.id,
            "tasks": steps.iter().map(|s| json!({
                "title": s.title,
                "status": match s.status {
                    StepStatus::Running if agent.status == Status::Blocked => "blocked",
                    StepStatus::Running => "running",
                    StepStatus::Done => "done",
                    _ => "queued",
                },
            })).collect::<Vec<_>>(),
        }))
    }
}

/// One line on how an agent is doing.
fn says(agent: &crate::record::Agent) -> String {
    if let Some(ask) = agent.asks.first() {
        return match &ask.need {
            Need::Questions(list) => {
                let open = list.iter().find(|q| q.answer.is_none()).or(list.first());
                open.map(|q| q.text.clone()).unwrap_or_default()
            }
            Need::Permission { title, .. } => format!("Asks to: {title}"),
        };
    }
    match agent.status {
        Status::Running => match agent.current_step() {
            Some(step) => format!("{}. {}", step.title, agent.doing),
            None => agent.doing.clone(),
        },
        Status::Done => agent.summary.clone(),
        Status::Paused => "Paused".into(),
        Status::Failed => agent.log.last().map(|l| l.text.clone()).unwrap_or_default(),
        _ => "Ready for your next message".into(),
    }
}

/// The model and effort for a message. Another model starts with its own usual effort.
fn choice(now: Option<&Choice>, f: &Fields, model: String) -> Choice {
    let same = now.filter(|now| now.model == model);
    let effort = f.effort.clone().or(same.map(|now| now.effort.clone()));
    Choice {
        effort: effort.unwrap_or_else(|| usual_effort(&model).into()),
        thinking: f.thinking.or(now.map(|now| now.thinking)).unwrap_or(true),
        model,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Agent, Ask, Level, Question, tests::agent};

    #[test]
    fn one_line_says_how_an_agent_is_doing() {
        let is = |change: &dyn Fn(&mut Agent)| {
            let mut agent = agent();
            agent.doing = "Reading a.rs".into();
            agent.summary = "All good".into();
            agent.log(1, Level::Error, "It broke");
            change(&mut agent);
            says(&agent)
        };
        assert_eq!(is(&|a| a.status = Status::Running), "Reading a.rs");
        let in_step = is(&|a| {
            a.status = Status::Running;
            a.add_step("Look around", "", From::Agent, None).unwrap();
            a.steps[0].status = StepStatus::Running;
        });
        assert_eq!(in_step, "Look around. Reading a.rs");
        assert_eq!(is(&|a| a.status = Status::Done), "All good");
        assert_eq!(is(&|a| a.status = Status::Paused), "Paused");
        assert_eq!(is(&|a| a.status = Status::Failed), "It broke");
        assert!(is(&|a| a.status = Status::Ready).starts_with("Ready"));

        let asks = |need: Need| {
            is(&|a| {
                a.asks.push(Ask {
                    id: "q1".into(),
                    t: 1,
                    need: need.clone(),
                    tool: "Bash".into(),
                    input: json!({}),
                    parked: false,
                })
            })
        };
        let question = |text: &str, answer: Option<&str>| Question {
            text: text.into(),
            header: String::new(),
            options: Vec::new(),
            several: false,
            answer: answer.map(String::from),
        };
        let two = vec![question("First?", Some("yes")), question("Second?", None)];
        assert_eq!(asks(Need::Questions(two)), "Second?");
        let permission = Need::Permission {
            title: "Run the tests".into(),
            detail: String::new(),
            always: String::new(),
        };
        assert_eq!(asks(permission), "Asks to: Run the tests");
    }

    #[test]
    fn another_model_starts_with_its_own_effort() {
        let now = Choice {
            model: "claude-opus-5-6".into(),
            effort: "max".into(),
            thinking: false,
        };
        let same = choice(Some(&now), &Fields::default(), now.model.clone());
        assert_eq!(same, now);
        let other = choice(Some(&now), &Fields::default(), "claude-fable-5-2".into());
        assert_eq!((other.effort.as_str(), other.thinking), ("high", false));
        let wanted = Fields {
            effort: Some("low".into()),
            thinking: Some(true),
            ..Fields::default()
        };
        let chosen = choice(Some(&now), &wanted, now.model.clone());
        assert_eq!((chosen.effort.as_str(), chosen.thinking), ("low", true));
    }
}
