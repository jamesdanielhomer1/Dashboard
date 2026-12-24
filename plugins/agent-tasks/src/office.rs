//! All agents of one person. Each has a desk: its record, and the run that is going on. A run
//! is one start of Claude's program for one message; `run.rs` follows it.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
    time::Instant,
};

use plugin_kit::{Events, Refusal};
use serde_json::{Value, json};

use crate::{
    claude,
    files::{Chat, Files, Message, Part, PartKind, new_id, new_session, now},
    git::{self, Merged},
    local::{self, Local},
    record::{
        Agent, Branch, Choice, FileChange, From, Level, Queued, Status, StepStatus, title_of,
    },
    settings::{EFFORTS, HIGHEST_LIMIT, MODELS, MOST_AGENTS, MOST_MINUTES},
};

/// Why a run is stopped before its end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    Person,
    /// It waited too long for an answer. The answer starts a new run.
    Parked,
    Time,
}

/// The run that is going on.
pub struct Live {
    pub pid: Option<u32>,
    pub token: String,
    pub why: Option<Why>,
    pub stopping: Option<Instant>,
    pub message: Message,
    /// Tools that run now: their place in the message, and the words for when they are done.
    pub tools: HashMap<String, (Option<usize>, String, bool)>,
    /// What people decided, by the id of what was asked.
    pub answers: HashMap<String, Value>,
}

pub struct State {
    pub agent: Agent,
    pub live: Option<Live>,
    /// A thread works through the queue.
    pub busy: bool,
    pub gone: bool,
}

pub struct Desk {
    state: Mutex<State>,
    /// Something changed that a waiting thread wants to know.
    pub news: Condvar,
}

impl Desk {
    fn new(agent: Agent) -> Arc<Self> {
        let state = State {
            agent,
            live: None,
            busy: false,
            gone: false,
        };
        Arc::new(Self {
            state: Mutex::new(state),
            news: Condvar::new(),
        })
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        // A crash in one request must not take the agent with it
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Office {
    pub files: Files,
    pub events: Events,
    /// The person's own list of folders with programs.
    pub path: String,
    pub program: Option<PathBuf>,
    /// This program, for starting the small process of `tools.rs`.
    pub own_program: PathBuf,
    desks: Mutex<BTreeMap<String, Arc<Desk>>>,
    /// Local models that are being tried, and what came of it.
    tries: Mutex<BTreeMap<String, String>>,
}

/// What a person fills in for a new agent.
pub struct New {
    pub task: String,
    pub title: String,
    pub folder: String,
    pub own_copy: bool,
    pub with: Choice,
    pub limit: f64,
    pub minutes: u32,
}

pub type Done<T = ()> = Result<T, Refusal>;

pub fn no(words: impl Into<String>) -> Refusal {
    Refusal::new(words)
}

/// A sentence that starts with a capital and ends with a full stop.
pub fn sentence(text: impl AsRef<str>) -> Refusal {
    let text = text.as_ref().trim().trim_end_matches('.');
    let mut letters = text.chars();
    let first = letters
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    Refusal::new(format!("{first}{}.", letters.as_str()))
}

impl Office {
    pub fn open(files: Files, path: String, own_program: PathBuf) -> Arc<Self> {
        let program = claude::find(&path);
        let desks = files
            .agents()
            .into_iter()
            .map(|a| (a.id.clone(), Desk::new(a)));
        Arc::new(Self {
            desks: Mutex::new(desks.collect()),
            files,
            events: Events::default(),
            path,
            program,
            own_program,
            tries: Mutex::default(),
        })
    }

    /// Lets the agents go on that were working when this program ended.
    pub fn revive(self: &Arc<Self>) {
        for desk in self.desks() {
            let mut state = desk.lock();
            state.agent.revive(now());
            self.changed(&mut state);
            drop(state);
            self.start(&desk);
        }
    }

    /// The desks, the newest agent first.
    pub fn desks(&self) -> Vec<Arc<Desk>> {
        let desks: Vec<_> = self.desks.lock().unwrap().values().cloned().collect();
        let mut dated: Vec<_> = desks
            .into_iter()
            .map(|d| (d.lock().agent.created, d.clone()))
            .collect();
        dated.sort_by_key(|(created, _)| std::cmp::Reverse(*created));
        dated.into_iter().map(|(_, desk)| desk).collect()
    }

    pub fn desk(&self, id: &str) -> Done<Arc<Desk>> {
        let desk = self.desks.lock().unwrap().get(id).cloned();
        desk.ok_or_else(|| {
            no("There is no such agent.")
                .field("id")
                .hint("Load the list again.")
        })
    }

    /// Saves a record and tells the pages. Call it after every change.
    pub fn changed(&self, state: &mut State) {
        state.agent.changed = now();
        if state.gone {
            return;
        }
        if let Err(error) = self.files.save(&state.agent) {
            eprintln!("could not save an agent: {error}");
        }
        self.events.push("agent", self.view(state));
    }

    pub fn log(&self, agent: &mut Agent, level: Level, text: &str) {
        agent.log(now(), level, text);
        if let Some(line) = agent.log.last()
            && let Err(error) = self.files.log(&agent.id, line)
        {
            eprintln!("could not write to an agent's log: {error}");
        }
    }

    /// An agent as the page gets it.
    pub fn view(&self, state: &State) -> Value {
        let mut view = json!(state.agent);
        view["live"] = state.live.is_some().into();
        view["stopping"] = state.live.as_ref().is_some_and(|l| l.why.is_some()).into();
        view["trusted"] = self.files.trusted().contains(&state.agent.folder).into();
        view
    }

    pub fn locals(&self) -> Vec<Local> {
        local::read(&self.files.settings).unwrap_or_default()
    }

    /// Everything the page needs at first.
    pub fn everything(&self) -> Value {
        let models = MODELS.map(|(id, name)| {
            json!({ "id": id, "name": name, "usual": crate::settings::usual_effort(id) })
        });
        let locals = local::read(&self.files.settings);
        json!({
            "agents": self.desks().iter().map(|d| self.view(&d.lock())).collect::<Vec<_>>(),
            "models": models,
            "efforts": EFFORTS,
            "locals": locals.as_ref().map(Vec::as_slice).unwrap_or_default(),
            "locals_problem": locals.as_ref().err(),
            "tries": *self.tries.lock().unwrap(),
            "key": self.files.key().is_some(),
            "claude": self.program.is_some(),
            "install": claude::INSTALL,
            "limit": crate::settings::LIMIT,
            "minutes": crate::settings::MINUTES,
        })
    }

    /// Something that is not about one agent changed: the models, the key.
    pub fn tell_all(&self) {
        self.events.push("again", Value::Null);
    }

    fn check_choice(&self, with: &Choice) -> Done {
        if let Some(name) = with.model.strip_prefix(local::PREFIX) {
            if !self.locals().iter().any(|m| m.name == name) {
                return Err(no("That local model is not in the list.").field("model"));
            }
        } else if !MODELS.iter().any(|(id, _)| *id == with.model) {
            return Err(no("That model is not known here.").field("model"));
        } else if self.files.key().is_none() {
            return Err(no("Claude's models need an Anthropic API key.")
                .hint("Add one under More, or choose a local model."));
        }
        if !EFFORTS.contains(&with.effort.as_str()) {
            return Err(no("That effort is not known here.").field("effort"));
        }
        if self.program.is_none() {
            return Err(
                no("Claude's program is not installed for you on this server.").hint(format!(
                    "See {}, then start this plugin again.",
                    claude::INSTALL
                )),
            );
        }
        Ok(())
    }

    fn check_limits(limit: f64, minutes: u32) -> Done {
        if !(0.01..=HIGHEST_LIMIT).contains(&limit) {
            let words = format!("The spending limit is from 0.01 to {HIGHEST_LIMIT} US dollars.");
            return Err(no(words).field("limit"));
        }
        if !(1..=MOST_MINUTES).contains(&minutes) {
            return Err(no("The time limit is from 1 minute to 24 hours.").field("minutes"));
        }
        Ok(())
    }

    /// The real path of a project folder, from what someone typed.
    pub fn folder(&self, typed: &str) -> Done<PathBuf> {
        let typed = typed.trim();
        let path = match typed.strip_prefix('~') {
            Some(rest) => self.files.home.join(rest.trim_start_matches('/')),
            None => PathBuf::from(typed),
        };
        let refuse = |words: &str| Err(no(words).field("folder"));
        if !path.is_absolute() {
            return refuse("Give the whole path of the folder, such as ~/app.");
        }
        match path.canonicalize() {
            Ok(path) if path.is_dir() => Ok(path),
            _ => refuse("There is no such folder, or you may not open it."),
        }
    }

    pub fn create(self: &Arc<Self>, new: New) -> Done<String> {
        if new.task.trim().is_empty() {
            return Err(no("Say what the agent should do.").field("task"));
        }
        self.check_choice(&new.with)?;
        Self::check_limits(new.limit, new.minutes)?;
        if self.desks.lock().unwrap().len() >= MOST_AGENTS {
            return Err(no(format!("There are {MOST_AGENTS} agents already."))
                .hint("Remove one that is done."));
        }
        let folder = self.folder(&new.folder)?;
        let title = match new.title.trim() {
            "" => title_of(&new.task),
            title => title_of(title),
        };
        let id = new_id('a');
        let branch = match new.own_copy {
            false => None,
            true => {
                let found = git::repository(&folder);
                let (repo, base) = found.ok_or_else(|| {
                    no("This folder has no Git branch with a commit.")
                        .field("folder")
                        .hint("Start it without its own branch, or make a first commit.")
                })?;
                let from = git::head(&repo).map_err(sentence)?;
                let name = git::free_branch(&repo, &title);
                let tree = self.files.tree_of(&id);
                git::add_tree(&repo, &tree, &name, &from).map_err(sentence)?;
                Some(Branch {
                    name,
                    base,
                    from,
                    repo: repo.display().to_string(),
                    tree: tree.display().to_string(),
                    files: Vec::new(),
                    commits: 0,
                    merged: None,
                    conflicts: Vec::new(),
                })
            }
        };
        let t = now();
        let agent = Agent {
            title,
            task: new.task.trim().to_string(),
            folder: folder.display().to_string(),
            branch,
            limit: new.limit,
            minutes: new.minutes,
            queue: vec![Queued {
                id: new_id('m'),
                text: new.task.trim().to_string(),
                with: new.with.clone(),
                answer: false,
            }],
            ..blank(id.clone(), new.with, t)
        };
        self.settle_in(agent);
        Ok(id)
    }

    fn settle_in(self: &Arc<Self>, agent: Agent) {
        let desk = Desk::new(agent);
        let mut state = desk.lock();
        self.desks
            .lock()
            .unwrap()
            .insert(state.agent.id.clone(), desk.clone());
        self.save_chat(&state.agent);
        self.changed(&mut state);
        drop(state);
        self.start(&desk);
    }

    pub fn save_chat(&self, agent: &Agent) {
        let created = self.files.chat(&agent.chat).map_or(now(), |c| c.created);
        let chat = Chat {
            id: agent.chat.clone(),
            agent: agent.id.clone(),
            title: agent.title.clone(),
            folder: agent.folder.clone(),
            with: agent.with.clone(),
            session: agent.session.clone(),
            spent: agent.session_cost,
            created,
            changed: now(),
        };
        if let Err(error) = self.files.save_chat(&chat) {
            eprintln!("could not save a chat: {error}");
        }
    }

    pub fn say(&self, agent: &Agent, message: &Message) {
        if let Err(error) = self.files.say(&agent.chat, message) {
            eprintln!("could not save a message: {error}");
        }
        self.save_chat(agent);
        self.events.push(
            "message",
            json!({ "agent": agent.id, "chat": agent.chat, "message": message }),
        );
    }

    /// Starts working through the queue, unless that is happening already.
    pub fn start(self: &Arc<Self>, desk: &Arc<Desk>) {
        let mut state = desk.lock();
        if state.busy || state.gone {
            return;
        }
        state.busy = true;
        drop(state);
        let (office, desk) = (self.clone(), desk.clone());
        thread::spawn(move || {
            loop {
                let mut state = desk.lock();
                let next = if state.gone {
                    None
                } else {
                    state.agent.take_next()
                };
                let Some(next) = next else {
                    state.busy = false;
                    desk.news.notify_all();
                    return;
                };
                state.agent.status = Status::Running;
                state.agent.news = false;
                state.agent.heard = now();
                state.agent.now_doing(now(), "Starting");
                office.changed(&mut state);
                drop(state);
                office.run(&desk, next);
            }
        });
    }

    /// Sends a message. Someone who writes to a paused agent wants it to work again, so then
    /// it goes first.
    pub fn send(self: &Arc<Self>, id: &str, text: &str, with: Option<Choice>) -> Done {
        if text.trim().is_empty() {
            return Err(no("The message is empty.").field("text"));
        }
        let desk = self.desk(id)?;
        let mut state = desk.lock();
        let with = with.unwrap_or_else(|| state.agent.with.clone());
        self.check_choice(&with)?;
        state.agent.with = with.clone();
        let message = Queued {
            id: new_id('m'),
            text: text.trim().to_string(),
            with,
            answer: false,
        };
        if matches!(state.agent.status, Status::Paused | Status::Failed) {
            state.agent.queue.insert(0, message);
            state.agent.settle();
        } else {
            state.agent.queue.push(message);
        }
        self.changed(&mut state);
        drop(state);
        self.start(&desk);
        Ok(())
    }

    pub fn stop(&self, id: &str) -> Done {
        let desk = self.desk(id)?;
        let mut state = desk.lock();
        if state.agent.status == Status::Paused {
            return Err(no("It is paused already."));
        }
        if state.live.is_none() {
            // Between two messages, or waiting for an answer with no run
            state.agent.status = Status::Paused;
        } else {
            interrupt(&mut state, Why::Person);
        }
        self.changed(&mut state);
        desk.news.notify_all();
        Ok(())
    }

    pub fn go_on(self: &Arc<Self>, id: &str) -> Done {
        let desk = self.desk(id)?;
        let mut state = desk.lock();
        self.check_choice(&state.agent.with.clone())?;
        state.agent.go_on(new_id('m')).map_err(sentence)?;
        self.changed(&mut state);
        drop(state);
        self.start(&desk);
        Ok(())
    }

    /// Sends the last message of the person again.
    pub fn again(self: &Arc<Self>, id: &str) -> Done {
        let chat = self.desk(id)?.lock().agent.chat.clone();
        let messages = self.files.messages(&chat);
        let last = messages.iter().rfind(|m| m.from == From::Person);
        let text = last
            .map(text_of)
            .ok_or_else(|| no("There is no message to send again."))?;
        self.send(id, &text, None)
    }

    pub fn set(&self, id: &str, change: impl FnOnce(&mut Agent) -> Result<(), String>) -> Done {
        let desk = self.desk(id)?;
        let mut state = desk.lock();
        change(&mut state.agent).map_err(sentence)?;
        self.changed(&mut state);
        Ok(())
    }

    pub fn choose(&self, id: &str, with: Choice) -> Done {
        self.check_choice(&with)?;
        self.set(id, |agent| {
            agent.with = with;
            Ok(())
        })
    }

    pub fn limits(&self, id: &str, limit: f64, minutes: u32) -> Done {
        Self::check_limits(limit, minutes)?;
        self.set(id, |agent| {
            agent.limit = limit;
            agent.minutes = minutes;
            Ok(())
        })
    }

    /// A desk whose agent does nothing now, so that its folder or chat can be changed.
    fn resting(&self, id: &str) -> Done<Arc<Desk>> {
        let desk = self.desk(id)?;
        if desk.lock().busy {
            return Err(no("The agent is working.").hint("Stop it first."));
        }
        Ok(desk)
    }

    /// Clears the view. The agent remembers the conversation, and the chat is with the others.
    pub fn new_chat(&self, id: &str) -> Done {
        let desk = self.resting(id)?;
        let mut state = desk.lock();
        if self.files.messages(&state.agent.chat).is_empty() {
            return Err(no("This chat is empty already."));
        }
        state.agent.chat = new_id('c');
        self.save_chat(&state.agent);
        self.changed(&mut state);
        Ok(())
    }

    /// Goes on with a past chat: with its agent, or with a new one if that is gone.
    pub fn open_chat(self: &Arc<Self>, chat: &str) -> Done<String> {
        let chat = self
            .files
            .chat(chat)
            .ok_or_else(|| no("There is no such chat."))?;
        let same = self
            .files
            .chats()
            .into_iter()
            .filter(|c| c.session == chat.session);
        let spent = same.map(|c| c.spent).fold(0.0, f64::max);
        let take = |agent: &mut Agent| {
            agent.chat = chat.id.clone();
            agent.session = chat.session.clone();
            agent.session_cost = spent;
            agent.begun = true;
        };
        if self.desk(&chat.agent).is_ok() {
            let desk = self.resting(&chat.agent)?;
            let mut state = desk.lock();
            take(&mut state.agent);
            self.changed(&mut state);
            return Ok(chat.agent);
        }
        self.folder(&chat.folder)?;
        let mut agent = Agent {
            title: chat.title.clone(),
            task: chat.title.clone(),
            folder: chat.folder.clone(),
            status: Status::Done,
            ..blank(new_id('a'), chat.with.clone(), now())
        };
        take(&mut agent);
        let id = agent.id.clone();
        self.settle_in(agent);
        Ok(id)
    }

    pub fn delete_chat(&self, chat: &str) -> Done {
        let chat = self
            .files
            .chat(chat)
            .ok_or_else(|| no("There is no such chat."))?;
        if self.desks().iter().any(|d| d.lock().agent.chat == chat.id) {
            return Err(no("This chat is open.").hint("Start a new chat with that agent first."));
        }
        self.files
            .delete_chat(&chat)
            .map_err(|e| sentence(e.to_string()))
    }

    /// Takes an agent off the list. Its chats stay, and its branch too unless asked otherwise.
    pub fn remove(&self, id: &str, branch_too: bool) -> Done {
        let desk = self.resting(id)?;
        let mut state = desk.lock();
        if let Some(branch) = &state.agent.branch {
            let (repo, tree) = (Path::new(&branch.repo), Path::new(&branch.tree));
            if tree.exists() && !branch_too {
                git::commit(tree, "Work that was not finished", "").map_err(sentence)?;
            }
            git::remove_tree(repo, tree).map_err(sentence)?;
            if branch_too {
                git::delete_branch(repo, &branch.name).map_err(sentence)?;
            }
        }
        state.gone = true;
        drop(state);
        self.desks.lock().unwrap().remove(id);
        self.files.forget(id).map_err(|e| sentence(e.to_string()))?;
        self.events.push("gone", json!({ "id": id }));
        Ok(())
    }

    /// Merges the branch into the project. Only when the agent is done, and all or nothing.
    pub fn merge(&self, id: &str) -> Done<Value> {
        let desk = self.resting(id)?;
        let mut state = desk.lock();
        if state.agent.status != Status::Done {
            return Err(no("You can merge when the agent has finished."));
        }
        let title = state.agent.title.clone();
        let Some(branch) = &mut state.agent.branch else {
            return Err(no("This agent has no branch."));
        };
        if branch.merged.is_some() {
            return Err(no("This branch is merged already."));
        }
        let (repo, tree) = (PathBuf::from(&branch.repo), PathBuf::from(&branch.tree));
        git::commit(&tree, &title, "").map_err(sentence)?;
        let merged = git::merge(&repo, &branch.base, &branch.name, &title).map_err(sentence)?;
        let (level, words) = match merged {
            Merged::Yes => {
                branch.merged = Some(now());
                branch.conflicts.clear();
                if let Err(error) = git::remove_tree(&repo, &tree) {
                    eprintln!("could not remove an agent's copy: {error}");
                }
                (
                    Level::Info,
                    format!("You merged {} into {}", branch.name, branch.base),
                )
            }
            Merged::Conflicts(files) => {
                let words = format!("Not merged: {} changed on both sides", files.join(", "));
                branch.conflicts = files;
                (Level::Warn, words)
            }
        };
        let answer = json!({ "conflicts": branch.conflicts });
        self.log(&mut state.agent, level, &words);
        self.changed(&mut state);
        Ok(answer)
    }

    /// The folder where an agent works, made again if its branch was merged before.
    pub fn workplace(&self, agent: &mut Agent) -> Result<PathBuf, String> {
        let folder = PathBuf::from(&agent.folder);
        let Some(branch) = &mut agent.branch else {
            return match folder.is_dir() {
                true => Ok(folder),
                false => Err(format!("The folder {} is gone", folder.display())),
            };
        };
        let (repo, tree) = (Path::new(&branch.repo), PathBuf::from(&branch.tree));
        if !tree.exists() {
            git::add_tree(repo, &tree, &branch.name, &branch.from)?;
            if branch.merged.take().is_some() {
                branch.from = git::head(&tree)?;
                branch.files.clear();
                branch.commits = 0;
            }
        }
        let inside = folder.strip_prefix(repo).unwrap_or(Path::new(""));
        let place = tree.join(inside);
        match place.is_dir() {
            true => Ok(place),
            false => Err(format!(
                "{} is not in the branch {}",
                inside.display(),
                branch.name
            )),
        }
    }

    /// Looks up which files changed, in the whole branch and in the step under way.
    pub fn look(&self, desk: &Desk) {
        let (branch, step) = {
            let state = desk.lock();
            let step = state.agent.current_step().or(state
                .agent
                .steps
                .iter()
                .rfind(|s| s.end.is_some()));
            (state.agent.branch.clone(), step.cloned())
        };
        let Some(branch) = branch.filter(|b| b.merged.is_none()) else {
            return;
        };
        let tree = Path::new(&branch.tree);
        let Ok(files) = git::changes(tree, &branch.from, None) else {
            return;
        };
        let commits = git::count(tree, &branch.from);
        let of_step: Option<(String, Vec<FileChange>)> = step.and_then(|step| {
            let start = step.start.as_deref()?;
            let end = step
                .end
                .as_deref()
                .filter(|_| step.status == StepStatus::Done);
            Some((step.id, git::changes(tree, start, end).ok()?))
        });
        let mut state = desk.lock();
        if let Some(branch) = &mut state.agent.branch {
            branch.files = files;
            branch.commits = commits;
        }
        if let Some((id, files)) = of_step
            && let Some(step) = state.agent.steps.iter_mut().find(|s| s.id == id)
        {
            step.files = files;
        }
    }

    /// The changes in one file: of one step, or of the whole branch.
    pub fn diff(&self, id: &str, step: Option<&str>, path: &str) -> Done<String> {
        let state = self.desk(id)?;
        let state = state.lock();
        let branch = state
            .agent
            .branch
            .clone()
            .ok_or_else(|| no("This agent has no branch."))?;
        let step = step.map(|id| {
            let found = state.agent.steps.iter().find(|s| s.id == id);
            found
                .cloned()
                .ok_or_else(|| no("There is no such step.").field("step"))
        });
        drop(state);
        let step = step.transpose()?;
        // After a merge the agent's copy is gone, and everything is in the repository
        let gone = !Path::new(&branch.tree).exists();
        let folder = Path::new(if gone { &branch.repo } else { &branch.tree });
        let (from, to) = match &step {
            Some(step) => (
                step.start.clone().unwrap_or(branch.from.clone()),
                step.end.clone(),
            ),
            None => (branch.from.clone(), None),
        };
        let to = to.or(gone.then(|| branch.name.clone()));
        git::diff(folder, &from, to.as_deref(), path).map_err(sentence)
    }

    /// Tries a local model: it must read a file and say what is in it. Only then is it added.
    pub fn try_local(self: &Arc<Self>, model: Local) -> Done {
        let Some(program) = self.program.clone() else {
            return Err(no(
                "Claude's program is not installed for you on this server.",
            ));
        };
        if self.locals().iter().any(|m| m.name == model.name) {
            return Err(no("That model is in the list already.").field("name"));
        }
        local::is_there(&model).map_err(|e| sentence(e).field("url"))?;
        let mut tries = self.tries.lock().unwrap();
        if tries.get(&model.name).is_some_and(String::is_empty) {
            return Err(no("That model is being tried now."));
        }
        tries.insert(model.name.clone(), String::new());
        drop(tries);
        self.tell_all();
        let office = self.clone();
        thread::spawn(move || {
            let tried = crate::run::try_model(&office, &program, &model);
            let added = tried.and_then(|()| local::add(&office.files.settings, &model));
            let mut tries = office.tries.lock().unwrap();
            match added {
                Ok(()) => tries.remove(&model.name),
                Err(problem) => tries.insert(model.name.clone(), problem),
            };
            drop(tries);
            office.tell_all();
        });
        Ok(())
    }

    pub fn claude(&self, with: &Choice) -> Result<Command, String> {
        let program = self
            .program
            .as_ref()
            .ok_or("Claude's program is not installed")?;
        claude::command(program, &self.path, &self.files, with, &self.locals())
    }
}

/// Asks the run to stop. The first reason counts.
pub fn interrupt(state: &mut State, why: Why) {
    let Some(live) = &mut state.live else { return };
    live.why.get_or_insert(why);
    // Asked twice, the program would leave without saying what it cost
    let first = live.stopping.is_none();
    live.stopping.get_or_insert_with(Instant::now);
    if let Some(pid) = live.pid.filter(|_| first) {
        crate::run::signal(pid, nix::sys::signal::Signal::SIGINT);
    }
    state.agent.doing = "Stopping".into();
}

pub fn text_of(message: &Message) -> String {
    let texts = message.parts.iter().filter(|p| p.kind == PartKind::Text);
    texts
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub fn message(from: From, text: &str) -> Message {
    Message {
        id: new_id('m'),
        t: now(),
        from,
        parts: vec![Part {
            kind: PartKind::Text,
            text: text.to_string(),
        }],
        with: None,
        took: 0,
    }
}

/// An agent before anything is known about it.
fn blank(id: String, with: Choice, t: u64) -> Agent {
    Agent {
        id,
        title: String::new(),
        task: String::new(),
        folder: String::new(),
        branch: None,
        with,
        limit: crate::settings::LIMIT,
        minutes: crate::settings::MINUTES,
        status: Status::Ready,
        created: t,
        changed: t,
        heard: t,
        worked: 0,
        summary: String::new(),
        steps: Vec::new(),
        next_step: 0,
        doing: String::new(),
        doing_since: t,
        asks: Vec::new(),
        queue: Vec::new(),
        grants: Vec::new(),
        log: Vec::new(),
        tokens: Default::default(),
        cost: 0.0,
        news: false,
        session: new_session(),
        begun: false,
        session_cost: 0.0,
        chat: new_id('c'),
        plan_changed: false,
        revived: 0,
    }
}
