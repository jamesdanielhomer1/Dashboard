//! One run: Claude's program works on one message. This starts it, follows what it prints,
//! answers its tools, and stops it when a person or a limit says so.

use std::{
    collections::HashMap,
    env,
    io::{BufRead, BufReader, Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use nix::{
    sys::signal::{Signal, kill, killpg},
    unistd::Pid,
};
use serde_json::{Value, json};

use crate::{
    claude::{self, Run},
    files::{Part, PartKind, new_id, new_session, now},
    git,
    local::{self, Local},
    office::{Desk, Done, Live, Office, Why, interrupt, message, no, text_of},
    record::{
        Ask, Choice, From, Level, Need, Queued, Status, StepStatus, Tokens, answers_in_words, line,
        questions, title_of,
    },
    settings::{LOOK_EVERY, PATIENCE, STOPPING, TRY_FOR},
    stream::{Heard, Problem, changes_files, hear, in_words, wish},
    tools::{self, Call},
};

/// Sends a signal to a program that this one started.
pub fn signal(pid: u32, signal: Signal) {
    let _ = kill(Pid::from_raw(pid as i32), signal);
}

/// Whether a run has used up its time.
fn is_over(seconds: u64, minutes: u32) -> bool {
    seconds >= u64::from(minutes) * 60
}

/// What to send a program that was asked to stop this long ago and is still there.
fn harder(asked: Duration) -> Option<Signal> {
    if asked > STOPPING * 2 {
        Some(Signal::SIGKILL)
    } else if asked > STOPPING {
        Some(Signal::SIGTERM)
    } else {
        None
    }
}

/// How a run ended, before it is known who wanted that.
struct Ending {
    problem: Option<Problem>,
    cost: Option<f64>,
    tokens: Tokens,
}

impl Ending {
    fn of(problem: String) -> Self {
        Self {
            problem: Some(Problem::Other(problem)),
            cost: None,
            tokens: Tokens::default(),
        }
    }
}

impl Office {
    /// Works on one message from start to end. Every way out goes through `wrap_up`.
    pub fn run(self: &Arc<Self>, desk: &Arc<Desk>, next: Queued) {
        let began = Instant::now();
        let started = self.prepare(desk, &next);
        let ending = match started {
            Ok(None) => return,
            Ok(Some(child)) => self.follow(desk, child),
            Err(problem) => Ending::of(problem),
        };
        self.look(desk);
        self.wrap_up(desk, &next, ending, began);
    }

    /// Puts everything in place and starts the program. None if a person stopped the agent
    /// a moment ago.
    fn prepare(self: &Arc<Self>, desk: &Arc<Desk>, next: &Queued) -> Result<Option<Child>, String> {
        let token = new_id('t');
        let mut state = desk.lock();
        if state.agent.status != Status::Running {
            state.agent.queue.insert(0, next.clone());
            self.changed(&mut state);
            return Ok(None);
        }
        self.say(&state.agent, &message(From::Person, &next.text));
        let mut answer = message(From::Agent, "");
        answer.parts.clear();
        answer.with = Some(next.with.clone());
        state.live = Some(Live {
            pid: None,
            token: token.clone(),
            why: None,
            stopping: None,
            message: answer,
            tools: HashMap::new(),
            answers: HashMap::new(),
        });
        let mut agent = state.agent.clone();
        drop(state);

        // Git can take a while, so this part does not hold the desk
        let place = self.workplace(&mut agent)?;
        let is_local = next.with.model.starts_with(local::PREFIX);
        let left = agent.limit - agent.cost;
        if left <= 0.0 && !is_local {
            return Err(limit_words(agent.limit));
        }
        let mut prompt = agent.prompt(&next.text);
        if agent.begun && self.files.conversation(&agent.session).is_none() {
            // Someone deleted Claude's own copy
            agent.session = new_session();
            agent.session_cost = 0.0;
            agent.begun = false;
            prompt = format!("{}\n\n{prompt}", self.so_far(&agent.chat));
            self.log(
                &mut agent,
                Level::Warn,
                "Claude's copy of this chat was gone, so it starts again with a summary",
            );
        }
        let config = self.files.folder_of(&agent.id).join("tools.json");
        let text = tools::config(
            &self.own_program.to_string_lossy(),
            &self.files.socket().to_string_lossy(),
            &agent.id,
            &token,
        );
        crate::files::write(&config, &text.to_string()).map_err(|e| e.to_string())?;
        let mut command = self.claude(&next.with)?;
        command.args(claude::args(&Run {
            with: &next.with,
            session: &agent.session,
            resume: agent.begun,
            trusted: self.files.trusted().contains(&agent.folder),
            own_copy: agent.branch.is_some(),
            left,
            tools: &config,
        }));

        let mut state = desk.lock();
        state.agent.branch = agent.branch;
        state.agent.session = agent.session;
        state.agent.session_cost = agent.session_cost;
        state.agent.plan_changed = agent.plan_changed;
        state.agent.log = agent.log;
        if state.live.as_ref().is_some_and(|l| l.why.is_some()) {
            return Err(String::new());
        }
        let child = spawn(&mut command, &place, prompt)?;
        if let Some(live) = &mut state.live {
            live.pid = Some(child.id());
        }
        state.agent.begun = true;
        self.changed(&mut state);
        Ok(Some(child))
    }

    /// The last part of a chat, for an agent that has to start without its memory.
    fn so_far(&self, chat: &str) -> String {
        let mut words = Vec::new();
        let mut size = 0;
        for message in self.files.messages(chat).iter().rev().skip(1) {
            let who = if message.from == From::Person {
                "Person"
            } else {
                "You"
            };
            let text = format!("{who}: {}", text_of(message));
            size += text.len();
            if size > 20_000 {
                break;
            }
            words.push(text);
        }
        words.reverse();
        format!(
            "Your memory of this conversation is gone. This is how it went:\n\n{}",
            words.join("\n\n")
        )
    }

    fn follow(self: &Arc<Self>, desk: &Arc<Desk>, mut child: Child) -> Ending {
        let errors = child.stderr.take().map(last_words);
        let (over, watch) = mpsc::channel::<()>();
        let watcher = {
            let (office, desk, pid) = (self.clone(), desk.clone(), child.id());
            thread::spawn(move || office.watch(&desk, pid, &watch))
        };
        let mut ending = Ending {
            problem: None,
            cost: None,
            tokens: Tokens::default(),
        };
        let mut heard_end = false;
        let mut looked = Instant::now();
        for text in BufReader::new(child.stdout.take().expect("it is a pipe")).lines() {
            let Ok(text) = text else { break };
            for heard in hear(&text) {
                match heard {
                    Heard::End {
                        problem,
                        cost,
                        tokens,
                    } => {
                        heard_end = true;
                        ending = Ending {
                            problem,
                            cost: Some(cost),
                            tokens,
                        };
                    }
                    heard => {
                        if self.take_in(desk, heard, &mut looked) {
                            self.look(desk);
                            self.changed(&mut desk.lock());
                        }
                    }
                }
            }
            desk.lock().agent.heard = now();
        }
        let status = child.wait();
        drop(over);
        let _ = watcher.join();
        // Commands that the agent left running go with it
        let _ = killpg(Pid::from_raw(child.id() as i32), Signal::SIGKILL);
        if !heard_end {
            let words = errors.and_then(|e| e.join().ok()).unwrap_or_default();
            let words = match (words.trim(), status) {
                ("", Ok(status)) => format!("Claude's program ended without an answer ({status})"),
                ("", Err(error)) => error.to_string(),
                (words, _) => words.to_string(),
            };
            ending.problem = Some(Problem::Other(words));
        }
        ending
    }

    /// Once a second: counts the time it works, and makes a run end that has to.
    fn watch(&self, desk: &Desk, pid: u32, over: &mpsc::Receiver<()>) {
        let mut seconds = 0;
        while let Err(mpsc::RecvTimeoutError::Timeout) = over.recv_timeout(Duration::from_secs(1)) {
            let mut state = desk.lock();
            let waits = state.agent.asks.iter().any(|a| !a.parked);
            if !waits {
                seconds += 1;
                state.agent.worked += 1000;
            }
            if is_over(seconds, state.agent.minutes) {
                interrupt(&mut state, Why::Time);
                desk.news.notify_all();
            }
            let stopping = state.live.as_ref().and_then(|l| l.stopping);
            match stopping.and_then(|since| harder(since.elapsed())) {
                Some(Signal::SIGKILL) => {
                    let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGKILL);
                }
                Some(how) => signal(pid, how),
                None => {}
            }
        }
    }

    /// Takes in one thing that happened in a run. True if files may have changed since the
    /// last look at them.
    fn take_in(&self, desk: &Desk, heard: Heard, looked: &mut Instant) -> bool {
        let mut state = desk.lock();
        let state = &mut *state;
        let Some(live) = &mut state.live else {
            return false;
        };
        let agent = &mut state.agent;
        let (id, message) = (agent.id.clone(), &mut live.message);
        match heard {
            Heard::Text(text) | Heard::Thinking(text) if text.is_empty() => {}
            Heard::Text(text) => self.write(&id, message, PartKind::Text, &text),
            Heard::Thinking(text) => self.write(&id, message, PartKind::Thinking, &text),
            Heard::BlockEnd => {
                // An empty part at the end means: the next text starts a new one
                if message
                    .parts
                    .last()
                    .is_some_and(|p| p.kind != PartKind::Tool)
                {
                    message.parts.push(Part {
                        kind: PartKind::Tool,
                        text: String::new(),
                    });
                }
            }
            Heard::Tool { name, .. } if name.starts_with(claude::TOOLS) => {}
            Heard::Tool {
                id: tool,
                name,
                input,
                helper,
            } => {
                let place = agent.branch.as_ref().map_or(&agent.folder, |b| &b.tree);
                let (doing, done) = in_words(&name, &input, place);
                let part = (!helper).then(|| {
                    message.parts.retain(|p| !p.text.is_empty());
                    message.parts.push(Part {
                        kind: PartKind::Tool,
                        text: doing.clone(),
                    });
                    message.parts.len() - 1
                });
                live.tools.insert(tool, (part, done, changes_files(&name)));
                agent.now_doing(now(), &doing);
                self.show(&id, &live.message);
                self.changed(state);
            }
            Heard::ToolDone {
                id: tool,
                failed,
                text,
            } => {
                let Some((part, done, changes)) = live.tools.remove(&tool) else {
                    return false;
                };
                let words = match failed {
                    true => format!("{done}, which failed: {}", line(&text)),
                    false => done,
                };
                if let Some(part) = part.and_then(|at| message.parts.get_mut(at)) {
                    part.text = words.clone();
                    if failed {
                        part.kind = PartKind::Problem;
                    }
                }
                if live.tools.is_empty() {
                    agent.now_doing(now(), "Thinking");
                }
                self.show(&id, &live.message);
                self.log(
                    agent,
                    if failed { Level::Warn } else { Level::Info },
                    &words,
                );
                self.changed(state);
                if changes && looked.elapsed() >= LOOK_EVERY {
                    *looked = Instant::now();
                    return true;
                }
            }
            Heard::End { .. } => {}
        }
        false
    }

    /// Adds to the answer, and sends only what is new to the pages.
    fn write(&self, agent: &str, message: &mut crate::files::Message, kind: PartKind, text: &str) {
        match message.parts.last_mut() {
            Some(part) if part.kind == kind => part.text.push_str(text),
            _ => {
                message.parts.retain(|p| !p.text.is_empty());
                message.parts.push(Part {
                    kind,
                    text: text.to_string(),
                });
            }
        }
        let at = message.parts.len() - 1;
        self.events.push(
            "text",
            json!({ "agent": agent, "message": message.id, "at": at, "kind": kind, "add": text }),
        );
    }

    fn show(&self, agent: &str, message: &crate::files::Message) {
        self.events
            .push("live", json!({ "agent": agent, "message": message }));
    }

    fn wrap_up(&self, desk: &Desk, next: &Queued, ending: Ending, began: Instant) {
        let mut state = desk.lock();
        let Some(mut live) = state.live.take() else {
            return;
        };
        let agent = &mut state.agent;
        let is_local = next.with.model.starts_with(local::PREFIX);
        if let Some(cost) = ending.cost {
            // The program gives the total of the whole conversation
            let new = (cost - agent.session_cost).max(0.0);
            agent.session_cost = cost;
            if !is_local {
                agent.cost += new;
            }
        }
        agent.tokens.input += ending.tokens.input;
        agent.tokens.output += ending.tokens.output;

        let parked = live.why == Some(Why::Parked);
        if !parked {
            agent.asks.retain(|a| a.parked);
        }
        for ask in &mut agent.asks {
            ask.parked = true;
        }
        let problem = match (live.why, ending.problem) {
            (Some(Why::Parked), _) => None,
            (Some(Why::Person), _) => {
                agent.status = Status::Paused;
                Some("You stopped it here.".to_string())
            }
            (Some(Why::Time), _) => {
                agent.status = Status::Paused;
                Some(format!(
                    "Stopped after {} minutes, its time limit. Continue lets it go on.",
                    agent.minutes
                ))
            }
            (None, Some(problem)) => {
                agent.status = Status::Failed;
                Some(match problem {
                    Problem::Limit => limit_words(agent.limit),
                    Problem::Other(words) => words,
                })
            }
            (None, None) => None,
        };
        let message = &mut live.message;
        message.parts.retain(|p| !p.text.is_empty());
        if let Some(words) = &problem {
            message.parts.push(Part {
                kind: PartKind::Problem,
                text: words.clone(),
            });
            let level = if agent.status == Status::Failed {
                Level::Error
            } else {
                Level::Warn
            };
            self.log(agent, level, words);
        } else {
            agent.settle();
        }
        agent.doing.clear();
        message.took = began.elapsed().as_millis() as u64;
        // An agent that did not report a summary still ends with one
        if agent.status == Status::Done && agent.summary.is_empty() {
            let last = message.parts.iter().rfind(|p| p.kind == PartKind::Text);
            let first = last.and_then(|p| p.text.split("\n\n").next());
            agent.summary = first.map(line).unwrap_or_default();
        }
        agent.news = true;
        if !message.parts.is_empty() {
            self.say(agent, message);
        }
        let leftover = (agent.status == Status::Done)
            .then(|| agent.branch.clone())
            .flatten();
        let title = agent.title.clone();
        self.changed(&mut state);
        drop(state);
        if let Some(branch) = leftover {
            // What was changed outside a step belongs to the branch too
            if let Err(error) = git::commit(Path::new(&branch.tree), &title, "") {
                eprintln!("could not commit: {error}");
            }
            self.look(desk);
            self.changed(&mut desk.lock());
        }
        desk.news.notify_all();
    }

    /// Answers the tools of the runs, on a socket that only this person can open.
    pub fn answer_tools(self: &Arc<Self>) -> Result<(), String> {
        let place = self.files.socket();
        crate::files::write(&place, "").map_err(|e| format!("{}: {e}", place.display()))?;
        let _ = std::fs::remove_file(&place);
        let listener =
            UnixListener::bind(&place).map_err(|e| format!("{}: {e}", place.display()))?;
        let only_me = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(&place, only_me).map_err(|e| e.to_string())?;
        let office = self.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let office = office.clone();
                thread::spawn(move || {
                    let _ = office.answer_tool(stream);
                });
            }
        });
        Ok(())
    }

    fn answer_tool(self: &Arc<Self>, mut stream: UnixStream) -> std::io::Result<()> {
        let mut text = String::new();
        BufReader::new((&stream).take(8 * 1024 * 1024)).read_line(&mut text)?;
        let call = serde_json::from_str::<Call>(&text).map_err(|e| e.to_string());
        let answer = call.and_then(|call| self.tool(&call));
        writeln!(stream, "{}", serde_json::to_string(&answer)?)
    }

    pub fn tool(self: &Arc<Self>, call: &Call) -> Result<String, String> {
        let desk = self.desk(&call.agent).map_err(|r| r.error)?;
        let current = |state: &crate::office::State| {
            state.live.as_ref().is_some_and(|l| l.token == call.token)
        };
        if !current(&desk.lock()) {
            return Err("This run is over".into());
        }
        match call.tool.as_str() {
            "approve" => {
                let name = call.input["tool_name"].as_str().unwrap_or_default();
                Ok(self.permit(&desk, name, &call.input["input"]).to_string())
            }
            tool => self.report(&desk, tool, &call.input),
        }
    }

    /// The agent says how it goes.
    fn report(self: &Arc<Self>, desk: &Desk, tool: &str, input: &Value) -> Result<String, String> {
        let text = |name: &str| input[name].as_str().unwrap_or_default().trim().to_string();
        let tree = desk.lock().agent.branch.as_ref().map(|b| b.tree.clone());
        let head = || tree.as_ref().and_then(|t| git::head(Path::new(t)).ok());
        let answer = match tool {
            "plan" => {
                let steps = input["steps"].as_array().cloned().unwrap_or_default();
                let field =
                    |s: &Value, name: &str| s[name].as_str().unwrap_or_default().to_string();
                // A step can also be given as plain text
                let title = |s: &Value| s.as_str().map_or_else(|| field(s, "title"), String::from);
                let steps: Vec<_> = steps.iter().map(|s| (title(s), field(s, "goal"))).collect();
                let mut state = desk.lock();
                state.agent.set_plan(&steps)?;
                if !text("title").is_empty() {
                    state.agent.title = title_of(&text("title"));
                }
                let list = state
                    .agent
                    .steps
                    .iter()
                    .map(|s| format!("{} {}", s.id, s.title));
                let list = list.collect::<Vec<_>>().join("\n");
                self.changed(&mut state);
                return Ok(format!("The steps are now:\n{list}"));
            }
            "progress" => {
                let commit = head();
                let mut state = desk.lock();
                let agent = &mut state.agent;
                agent.begin_step(&text("step"), commit)?;
                let step = agent.steps.iter_mut().find(|s| s.id == text("step"));
                let step = step.ok_or("there is no such step")?;
                if !text("about").is_empty() {
                    step.about = text("about");
                }
                step.progress = input["percent"]
                    .as_u64()
                    .map(|p| p.min(100) as u8)
                    .or(step.progress);
                let words = format!("Works on: {}", step.title);
                if agent.log.last().is_none_or(|l| l.text != words) {
                    self.log(agent, Level::Info, &words);
                }
                self.changed(&mut state);
                "Shown.".to_string()
            }
            "step_done" => {
                let (id, note) = (text("step"), text("note"));
                let title = {
                    let commit = head();
                    let mut state = desk.lock();
                    let step = state.agent.steps.iter().find(|s| s.id == id);
                    let step = step.ok_or_else(|| format!("there is no step {id}"))?;
                    let title = step.title.clone();
                    if step.status == StepStatus::Queued {
                        state.agent.begin_step(&id, commit)?;
                    }
                    title
                };
                let commit = match &tree {
                    Some(tree) => Some(git::commit(Path::new(tree), &title, &note)?),
                    None => None,
                };
                {
                    let mut state = desk.lock();
                    state.agent.finish_step(&id, &note, commit)?;
                    self.log(&mut state.agent, Level::Info, &format!("Done: {title}"));
                }
                self.look(desk);
                let mut state = desk.lock();
                self.changed(&mut state);
                let next = state
                    .agent
                    .steps
                    .iter()
                    .find(|s| s.status == StepStatus::Queued);
                match next {
                    Some(step) => format!("Saved. The next step is {}: {}", step.id, step.title),
                    None => "Saved. That was the last step.".to_string(),
                }
            }
            "finish" => {
                let mut state = desk.lock();
                let open: Vec<_> = state
                    .agent
                    .steps
                    .iter()
                    .filter(|s| matches!(s.status, StepStatus::Queued | StepStatus::Running))
                    .map(|s| s.id.clone())
                    .collect();
                if !open.is_empty() {
                    return Err(format!(
                        "These steps are still open: {}. Finish them, or change the plan",
                        open.join(", ")
                    ));
                }
                state.agent.summary = text("summary");
                self.changed(&mut state);
                "Shown.".to_string()
            }
            _ => return Err(format!("there is no tool {tool}")),
        };
        Ok(answer)
    }

    /// Asks the person, and waits. If the answer takes too long, the run ends and what was
    /// asked stays on the page.
    fn permit(&self, desk: &Desk, name: &str, input: &Value) -> Value {
        let mut state = desk.lock();
        let asks = name == "AskUserQuestion";
        if !asks && state.agent.may(name, input) {
            self.changed(&mut state);
            return allow(input);
        }
        let place = state
            .agent
            .branch
            .as_ref()
            .map_or(&state.agent.folder, |b| &b.tree);
        let need = match asks {
            true => Need::Questions(questions(input)),
            false => {
                let (title, detail, always) = wish(name, input, place);
                Need::Permission {
                    title,
                    detail,
                    always,
                }
            }
        };
        if matches!(&need, Need::Questions(list) if list.is_empty()) {
            return refuse("Give at least one question");
        }
        let id = new_id('q');
        state.agent.asks.push(Ask {
            id: id.clone(),
            t: now(),
            need,
            tool: name.to_string(),
            input: input.clone(),
            parked: false,
        });
        state.agent.status = Status::Blocked;
        state.agent.news = true;
        self.log(
            &mut state.agent,
            Level::Info,
            if asks {
                "Asked you a question"
            } else {
                "Asked for permission"
            },
        );
        self.changed(&mut state);
        let until = Instant::now() + PATIENCE;
        loop {
            let Some(live) = &mut state.live else {
                return refuse("This run is over");
            };
            if let Some(answer) = live.answers.remove(&id) {
                return answer;
            }
            if live.why.is_some() {
                return refuse("The person stopped this run");
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                if let Some(ask) = state.agent.asks.iter_mut().find(|a| a.id == id) {
                    ask.parked = true;
                }
                interrupt(&mut state, Why::Parked);
                self.changed(&mut state);
                return refuse(
                    "The person has not answered yet. Stop here; the answer comes later",
                );
            }
            let (next, _) = desk
                .news
                .wait_timeout(state, left)
                .unwrap_or_else(|e| e.into_inner());
            state = next;
        }
    }

    /// The person answers one question. The agent gets all answers together, after the last
    /// one or when `now` is set.
    pub fn answer(
        self: &Arc<Self>,
        id: &str,
        ask: &str,
        question: usize,
        text: &str,
        all: bool,
    ) -> Done {
        self.decide(id, ask, |ask, _| {
            let Need::Questions(questions) = &mut ask.need else {
                return Err(no("That is not a question."));
            };
            if !text.trim().is_empty() {
                let question = questions.get_mut(question);
                let question =
                    question.ok_or_else(|| no("There is no such question.").field("question"))?;
                question.answer = Some(text.trim().to_string());
            } else if !all {
                return Err(no("The answer is empty.").field("text"));
            }
            if !all && questions.iter().any(|q| q.answer.is_none()) {
                return Ok(None);
            }
            let answers: serde_json::Map<_, _> = questions
                .iter()
                .map(|q| {
                    (
                        q.text.clone(),
                        q.answer.clone().unwrap_or("(no answer)".into()).into(),
                    )
                })
                .collect();
            let mut input = ask.input.clone();
            input["answers"] = answers.into();
            let Need::Questions(questions) = &ask.need else {
                unreachable!()
            };
            Ok(Some((allow(&input), answers_in_words(questions))))
        })
    }

    /// The person allows something or refuses it.
    pub fn allow(self: &Arc<Self>, id: &str, ask: &str, how: How) -> Done {
        self.decide(id, ask, |ask, agent| {
            let Need::Permission { title, detail, .. } = &ask.need else {
                return Err(no("That is a question. Answer it."));
            };
            let what = format!("{title}\n{detail}");
            Ok(Some(match how {
                How::No(reason) => {
                    let reason = match reason.trim() {
                        "" => "The person refused this".to_string(),
                        reason => format!("The person refused this: {reason}"),
                    };
                    let words = format!("{reason}\n\nIt was about: {what}");
                    (refuse(&reason), words)
                }
                How::Once | How::Always => {
                    let once = matches!(how, How::Once);
                    // Its run is over, or it allows more than this one time: remember it
                    if ask.parked || !once {
                        agent.grant(&ask.tool, &ask.input, once);
                    }
                    let words = format!("The person allowed what you asked for. Do it now, exactly as you asked:\n{what}");
                    (allow(&ask.input), words)
                }
            }))
        })
    }

    /// Changes what was asked. With an answer, it goes to the run that waits, or starts one.
    fn decide(
        self: &Arc<Self>,
        id: &str,
        ask: &str,
        change: impl FnOnce(&mut Ask, &mut crate::record::Agent) -> Done<Option<(Value, String)>>,
    ) -> Done {
        let desk = self.desk(id)?;
        let mut state = desk.lock();
        let at = state.agent.asks.iter().position(|a| a.id == ask);
        let at = at.ok_or_else(|| no("That was answered already.").field("ask"))?;
        let mut asked = state.agent.asks[at].clone();
        let answer = change(&mut asked, &mut state.agent)?;
        let Some((answer, words)) = answer else {
            state.agent.asks[at] = asked;
            self.changed(&mut state);
            return Ok(());
        };
        state.agent.asks.remove(at);
        // A run that is about to end takes no more answers
        let live = state
            .live
            .as_mut()
            .filter(|l| l.why.is_none() && !asked.parked);
        if let Some(live) = live {
            live.answers.insert(asked.id, answer);
            if state.agent.asks.iter().all(|a| a.parked) {
                state.agent.status = Status::Running;
            }
        } else {
            let with = state.agent.with.clone();
            let next = Queued {
                id: new_id('m'),
                text: words,
                with,
                answer: true,
            };
            state.agent.queue.insert(0, next);
            if state.live.is_none() {
                state.agent.settle();
            }
        }
        self.changed(&mut state);
        drop(state);
        desk.news.notify_all();
        self.start(&desk);
        Ok(())
    }
}

/// What a person decided about a permission.
pub enum How {
    Once,
    Always,
    No(String),
}

fn allow(input: &Value) -> Value {
    json!({ "behavior": "allow", "updatedInput": input })
}

fn refuse(why: &str) -> Value {
    json!({ "behavior": "deny", "message": why })
}

fn limit_words(limit: f64) -> String {
    format!(
        "It has reached its spending limit of ${limit:.2}. Raise the limit under More, then continue."
    )
}

/// Starts a program in its own group, so that everything it starts can be ended with it.
fn spawn(command: &mut Command, place: &Path, prompt: String) -> Result<Child, String> {
    let child = command
        .current_dir(place)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn();
    let mut child = child.map_err(|e| format!("Claude's program could not start: {e}"))?;
    if let Some(mut input) = child.stdin.take() {
        thread::spawn(move || {
            let _ = input.write_all(prompt.as_bytes());
        });
    }
    Ok(child)
}

/// Collects the end of what a program says about its problems.
fn last_words(mut errors: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut kept = Vec::new();
        let mut part = [0; 4096];
        while let Ok(n @ 1..) = errors.read(&mut part) {
            kept.extend_from_slice(&part[..n]);
            let over = kept.len().saturating_sub(2000);
            kept.drain(..over);
        }
        String::from_utf8_lossy(&kept).into_owned()
    })
}

/// A run without a page: no questions, no tools of ours. It gives the answer and what it used.
pub struct Plain {
    pub text: String,
    pub cost: f64,
    pub tokens: Tokens,
    pub problem: Option<String>,
}

pub fn plain(
    mut command: Command,
    place: &Path,
    prompt: String,
    longest: Duration,
    most_tokens: Option<u64>,
) -> Result<Plain, String> {
    let mut child = spawn(&mut command, place, prompt)?;
    let errors = child.stderr.take().map(last_words);
    let (over, watch) = mpsc::channel::<()>();
    let pid = child.id();
    let watcher = thread::spawn(move || {
        let late = watch
            .recv_timeout(longest)
            .is_err_and(|e| e == mpsc::RecvTimeoutError::Timeout);
        if late {
            signal(pid, Signal::SIGINT);
            if watch
                .recv_timeout(STOPPING)
                .is_err_and(|e| e == mpsc::RecvTimeoutError::Timeout)
            {
                let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGKILL);
            }
        }
        late
    });
    let mut out = Plain {
        text: String::new(),
        cost: 0.0,
        tokens: Tokens::default(),
        problem: None,
    };
    let mut heard_end = false;
    let mut asked = false;
    for line in BufReader::new(child.stdout.take().expect("it is a pipe"))
        .lines()
        .map_while(Result::ok)
    {
        for heard in hear(&line) {
            match heard {
                Heard::Text(text) => out.text.push_str(&text),
                Heard::BlockEnd if !out.text.is_empty() => out.text.push_str("\n\n"),
                Heard::End {
                    problem,
                    cost,
                    tokens,
                } => {
                    heard_end = true;
                    (out.cost, out.tokens) = (cost, tokens);
                    out.problem = problem.map(|p| match p {
                        Problem::Limit => "It reached its spending limit".into(),
                        Problem::Other(words) => words,
                    });
                }
                _ => {}
            }
        }
        // Four letters are about one token. The exact number comes only at the end.
        // Asked twice, the program would leave without saying what it cost.
        if !asked && most_tokens.is_some_and(|most| out.text.len() as u64 / 4 > most) {
            asked = true;
            signal(pid, Signal::SIGINT);
        }
    }
    let _ = child.wait();
    drop(over);
    let late = watcher.join().unwrap_or(false);
    let _ = killpg(Pid::from_raw(pid as i32), Signal::SIGKILL);
    if late {
        out.problem = Some(format!("It took longer than {} seconds", longest.as_secs()));
    } else if !heard_end {
        let words = errors.and_then(|e| e.join().ok()).unwrap_or_default();
        out.problem = Some(match words.trim() {
            "" => "Claude's program ended without an answer".into(),
            words => words.to_string(),
        });
    }
    out.text = out.text.trim().to_string();
    Ok(out)
}

/// A local model is good for agents only if it can use a tool: here, read a file.
pub fn try_model(office: &Office, program: &Path, model: &Local) -> Result<(), String> {
    let with = Choice {
        model: format!("{}{}", local::PREFIX, model.name),
        effort: "medium".into(),
        thinking: false,
    };
    let word = new_id('w');
    let place = office.files.state.join("try");
    crate::files::write(&place.join("word.txt"), &word).map_err(|e| e.to_string())?;
    let mut command = claude::command(
        program,
        &office.path,
        &office.files,
        &with,
        std::slice::from_ref(model),
    )?;
    command.args(claude::output_args()).args([
        "--model",
        &model.name,
        "--tools",
        "Read",
        "--allowedTools",
        "Read",
        "--setting-sources",
        "",
        "--strict-mcp-config",
        "--no-session-persistence",
    ]);
    let prompt = "Read the file word.txt in this folder with the Read tool. Answer with only the word in it.";
    let out = plain(command, &place, prompt.into(), TRY_FOR, None);
    let _ = std::fs::remove_dir_all(&place);
    let out = out?;
    match out.problem {
        Some(problem) => Err(format!("{} did not work: {}", model.name, line(&problem))),
        None if out.text.contains(&word) => Ok(()),
        None => Err(format!(
            "{} answered, but could not use a tool, so it cannot work as an agent",
            model.name
        )),
    }
}

/// This program, for the small process that Claude starts.
pub fn own_program() -> Result<std::path::PathBuf, String> {
    env::current_exe().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_does_not_stop_is_made_to() {
        let bit = Duration::from_millis(1);
        assert_eq!(harder(STOPPING), None);
        assert_eq!(harder(STOPPING + bit), Some(Signal::SIGTERM));
        assert_eq!(harder(STOPPING * 2), Some(Signal::SIGTERM));
        assert_eq!(harder(STOPPING * 2 + bit), Some(Signal::SIGKILL));
    }

    fn say(script: &str, seconds: u64, most: Option<u64>) -> Plain {
        let mut command = Command::new("bash");
        let text = r#"text() { echo '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"'"$1"'"}}}'; }
            stop() { echo '{"type":"stream_event","event":{"type":"content_block_stop"}}'; }
            end() { echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0.5,"usage":{}}'; }"#;
        command.args(["-c", &format!("{text}\n{script}")]);
        let place = crate::testing::temp_dir();
        plain(
            command,
            &place,
            String::new(),
            Duration::from_secs(seconds),
            most,
        )
        .unwrap()
    }

    #[test]
    fn a_plain_answer_is_put_together_and_kept_short() {
        let out = say("stop; text One; stop; text Two; stop; end", 20, None);
        assert_eq!((out.text.as_str(), out.cost), ("One\n\nTwo", 0.5));
        assert_eq!(out.problem, None);
        let out = say("echo broken >&2; exit 1", 20, None);
        assert_eq!(out.problem.as_deref(), Some("broken"));
        let out = say("exec sleep 15", 1, None);
        assert!(out.problem.unwrap().contains("longer than 1 seconds"));
        // Eight letters are two tokens
        let wait = "trap 'text no; end; exit' INT; text 12345678; for i in {1..20}; do sleep 0.1; done; text yes; end";
        assert_eq!(say(wait, 20, Some(2)).text, "12345678yes");
        assert_eq!(say(wait, 20, Some(1)).text, "12345678no");
    }

    #[test]
    fn the_time_limit_is_in_minutes() {
        assert!(!is_over(119, 2));
        assert!(is_over(120, 2));
    }
}
