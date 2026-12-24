//! What is known about one agent, and the rules for changing it. Nothing here touches files,
//! programs or time by itself, so all of it can be tested alone.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::settings::{GO_ON, LOG_LINES, LONGEST_LINE, MOST_STEPS, RESTARTED};

/// Milliseconds since 1970.
pub type Time = u64;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Works on a message.
    Running,
    /// Waits for an answer or a permission.
    Blocked,
    /// A person stopped it. The queue waits too.
    Paused,
    /// Said what it had to say, with steps still open.
    Ready,
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    #[default]
    Queued,
    Running,
    Done,
    Skipped,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum From {
    Person,
    Agent,
}

/// What a message is sent with.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Choice {
    /// A name from the list of Claude's models, or `local:` and the name of a local one.
    pub model: String,
    pub effort: String,
    /// Only for local models.
    pub thinking: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct FileChange {
    pub path: String,
    pub plus: u32,
    pub minus: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Step {
    pub id: String,
    pub title: String,
    /// When it counts as done.
    pub goal: String,
    pub status: StepStatus,
    pub by: From,
    /// Percent, if the agent said.
    pub progress: Option<u8>,
    /// What the agent does in it, in plain words.
    pub about: String,
    /// What came of it.
    pub note: String,
    /// The commit before its first change, and the one with its last.
    pub start: Option<String>,
    pub end: Option<String>,
    pub files: Vec<FileChange>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Choices {
    pub label: String,
    #[serde(default, alias = "description")]
    pub about: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Question {
    pub text: String,
    pub header: String,
    pub options: Vec<Choices>,
    /// More than one option may be chosen.
    pub several: bool,
    pub answer: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Need {
    Questions(Vec<Question>),
    /// `title` says what it wants, `detail` is the exact command or change, `always` what
    /// "Allow for this agent" would allow.
    Permission {
        title: String,
        detail: String,
        always: String,
    },
}

/// Something only a person can answer.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Ask {
    pub id: String,
    pub t: Time,
    pub need: Need,
    pub tool: String,
    pub input: Value,
    /// Its run has ended, so the answer starts a new one.
    pub parked: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Queued {
    pub id: String,
    pub text: String,
    pub with: Choice,
    /// An answer to an earlier question. It cannot be taken back.
    #[serde(default)]
    pub answer: bool,
}

/// What it may do without asking. Without an input, every use of the tool.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Grant {
    pub tool: String,
    pub input: Option<String>,
    /// Used up by the first use.
    pub once: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct LogLine {
    pub t: Time,
    pub level: Level,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Info,
    Warn,
    Error,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Branch {
    pub name: String,
    /// The branch it came from and is merged into, and the commit it started at.
    pub base: String,
    pub from: String,
    /// The project's own folder with the Git repository in it.
    pub repo: String,
    /// The agent's own copy.
    pub tree: String,
    pub files: Vec<FileChange>,
    pub commits: u32,
    pub merged: Option<Time>,
    /// Files that stopped the last try to merge.
    pub conflicts: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Agent {
    pub id: String,
    pub title: String,
    pub task: String,
    /// The project folder a person chose.
    pub folder: String,
    pub branch: Option<Branch>,
    pub with: Choice,
    pub limit: f64,
    pub minutes: u32,

    pub status: Status,
    pub created: Time,
    /// When the record last changed, and when the agent last gave a sign.
    pub changed: Time,
    pub heard: Time,
    /// Milliseconds it has worked, without waiting for people.
    pub worked: u64,
    pub summary: String,
    pub steps: Vec<Step>,
    pub next_step: u32,
    /// What it does this moment, and since when.
    pub doing: String,
    pub doing_since: Time,
    pub asks: Vec<Ask>,
    pub queue: Vec<Queued>,
    pub grants: Vec<Grant>,
    pub log: Vec<LogLine>,
    pub tokens: Tokens,
    pub cost: f64,
    /// Something happened that the person has not looked at.
    pub news: bool,

    /// Claude's own name for the conversation, whether it exists yet, and what it has cost.
    pub session: String,
    pub begun: bool,
    pub session_cost: f64,
    /// The chat on screen.
    pub chat: String,
    /// The person changed the plan and the agent has not heard about it.
    pub plan_changed: bool,
    /// When it was last sent on by itself after a restart.
    pub revived: Time,
}

/// One line, not too long.
pub fn line(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(LONGEST_LINE) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

/// A title from the first words of a task.
pub fn title_of(task: &str) -> String {
    let first = task.lines().map(str::trim).find(|l| !l.is_empty());
    let first = first.unwrap_or_default().trim_end_matches(['.', ':']);
    if first.chars().count() <= 60 {
        return first.to_string();
    }
    let cut: String = first.chars().take(58).collect();
    let end = cut.rfind(' ').filter(|end| *end > 20).unwrap_or(cut.len());
    format!("{}…", &cut[..end])
}

impl Agent {
    pub fn log(&mut self, t: Time, level: Level, text: &str) {
        let text = line(text);
        self.log.push(LogLine { t, level, text });
        let over = self.log.len().saturating_sub(LOG_LINES);
        self.log.drain(..over);
    }

    pub fn now_doing(&mut self, t: Time, text: &str) {
        self.doing = line(text);
        self.doing_since = t;
    }

    fn step_at(&self, id: &str) -> Result<usize, String> {
        let at = self.steps.iter().position(|s| s.id == id);
        at.ok_or_else(|| format!("there is no step {id}"))
    }

    pub fn current_step(&self) -> Option<&Step> {
        self.steps.iter().find(|s| s.status == StepStatus::Running)
    }

    fn new_step(&mut self, title: &str, goal: &str, by: From) -> Step {
        self.next_step += 1;
        Step {
            id: format!("s{}", self.next_step),
            title: line(title),
            goal: line(goal),
            status: StepStatus::Queued,
            by,
            progress: None,
            about: String::new(),
            note: String::new(),
            start: None,
            end: None,
            files: Vec::new(),
        }
    }

    /// The agent's plan. What is done or under way stays, and so does what a person added or
    /// skipped; the agent's other open steps are replaced.
    pub fn set_plan(&mut self, new: &[(String, String)]) -> Result<(), String> {
        let new: Vec<_> = new.iter().filter(|(t, _)| !t.trim().is_empty()).collect();
        if new.is_empty() {
            return Err("give at least one step with a title".into());
        }
        let stays = |s: &Step| s.status != StepStatus::Queued || s.by == From::Person;
        if self.steps.iter().filter(|s| stays(s)).count() + new.len() > MOST_STEPS {
            return Err(format!("a plan has at most {MOST_STEPS} steps"));
        }
        self.steps.retain(stays);
        for (title, goal) in new {
            // A step that is finished already does not come back when a plan is sent again
            if self.steps.iter().any(|s| s.title == line(title)) {
                continue;
            }
            let step = self.new_step(title, goal, From::Agent);
            self.steps.push(step);
        }
        Ok(())
    }

    /// Adds a step at the end, or after another one.
    pub fn add_step(
        &mut self,
        title: &str,
        goal: &str,
        by: From,
        after: Option<&str>,
    ) -> Result<String, String> {
        if title.trim().is_empty() {
            return Err("a step needs a title".into());
        }
        if self.steps.len() >= MOST_STEPS {
            return Err(format!("a plan has at most {MOST_STEPS} steps"));
        }
        let at = match after {
            Some(id) => self.step_at(id)? + 1,
            None => self.steps.len(),
        };
        let step = self.new_step(title, goal, by);
        let id = step.id.clone();
        self.steps.insert(at, step);
        self.plan_changed |= by == From::Person;
        Ok(id)
    }

    /// Marks a step as the one being worked on. Any other goes back to waiting.
    pub fn begin_step(&mut self, id: &str, commit: Option<String>) -> Result<(), String> {
        let at = self.step_at(id)?;
        match self.steps[at].status {
            StepStatus::Running => return Ok(()),
            StepStatus::Skipped => return Err(format!("the person skipped {id}")),
            StepStatus::Queued | StepStatus::Done => {}
        }
        for step in &mut self.steps {
            if step.status == StepStatus::Running {
                step.status = StepStatus::Queued;
            }
        }
        let step = &mut self.steps[at];
        step.status = StepStatus::Running;
        if step.start.is_none() {
            step.start = commit;
        }
        Ok(())
    }

    pub fn finish_step(
        &mut self,
        id: &str,
        note: &str,
        commit: Option<String>,
    ) -> Result<(), String> {
        let at = self.step_at(id)?;
        let step = &mut self.steps[at];
        if step.status == StepStatus::Skipped {
            return Err(format!("the person skipped {id}"));
        }
        step.status = StepStatus::Done;
        step.progress = None;
        step.note = note.trim().to_string();
        step.end = commit;
        Ok(())
    }

    /// Moves a step that has not started one place among those that have not started either.
    pub fn move_step(&mut self, id: &str, up: bool) -> Result<(), String> {
        let at = self.step_at(id)?;
        let waits = |s: &Step| s.status == StepStatus::Queued;
        if !waits(&self.steps[at]) {
            return Err("only a step that has not started can move".into());
        }
        let other = match up {
            true => self.steps[..at].iter().rposition(waits),
            false => self.steps[at + 1..]
                .iter()
                .position(waits)
                .map(|n| at + 1 + n),
        };
        let other = other.ok_or("it cannot move further")?;
        self.steps.swap(at, other);
        self.plan_changed = true;
        Ok(())
    }

    pub fn skip_step(&mut self, id: &str, skip: bool) -> Result<(), String> {
        let at = self.step_at(id)?;
        let (from, to) = match skip {
            true => (StepStatus::Queued, StepStatus::Skipped),
            false => (StepStatus::Skipped, StepStatus::Queued),
        };
        if self.steps[at].status != from {
            return Err(match skip {
                true => "only a step that has not started can be skipped".into(),
                false => "that step is not skipped".into(),
            });
        }
        self.steps[at].status = to;
        self.plan_changed = true;
        Ok(())
    }

    fn plan_in_words(&self) -> String {
        let word = |s: &Step| match s.status {
            StepStatus::Queued => "not started",
            StepStatus::Running => "under way",
            StepStatus::Done => "done",
            StepStatus::Skipped => "skipped, do not do it",
        };
        let lines = self.steps.iter().map(|s| {
            let goal = match s.goal.is_empty() {
                true => String::new(),
                false => format!(" Done when: {}", s.goal),
            };
            format!("- {} ({}): {}.{goal}", s.id, word(s), s.title)
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    /// What the agent gets for a message: the text, and the plan if a person changed it.
    pub fn prompt(&mut self, text: &str) -> String {
        if !std::mem::take(&mut self.plan_changed) {
            return text.to_string();
        }
        format!(
            "The person changed your plan. It is now:\n{}\n\n{text}",
            self.plan_in_words()
        )
    }

    /// The message to work on next, if it may work now.
    pub fn take_next(&mut self) -> Option<Queued> {
        let waiting = self.asks.iter().any(|a| !a.parked);
        let held = matches!(self.status, Status::Paused | Status::Failed);
        if waiting || held || self.queue.is_empty() {
            return None;
        }
        Some(self.queue.remove(0))
    }

    /// How things stand when a run is over and nothing else is waiting.
    pub fn settle(&mut self) {
        let open = |s: &Step| matches!(s.status, StepStatus::Queued | StepStatus::Running);
        self.status = if !self.asks.is_empty() {
            Status::Blocked
        } else if self.steps.iter().any(open) {
            Status::Ready
        } else {
            Status::Done
        };
        self.doing.clear();
    }

    /// Whether the agent may do this without asking. A grant for once is used up.
    pub fn may(&mut self, tool: &str, input: &Value) -> bool {
        let exact = exact(tool, input);
        let fits = |g: &Grant| g.tool == tool && g.input.as_ref().is_none_or(|i| *i == exact);
        let Some(at) = self.grants.iter().position(fits) else {
            return false;
        };
        if self.grants[at].once {
            self.grants.remove(at);
        }
        true
    }

    /// Remembers a yes. For a command, "always" means exactly this command; for another tool,
    /// every use of it.
    pub fn grant(&mut self, tool: &str, input: &Value, once: bool) {
        let whole = !once && tool != "Bash";
        self.grants.push(Grant {
            tool: tool.to_string(),
            input: (!whole).then(|| exact(tool, input)),
            once,
        });
    }

    /// After this program started again: an agent that was working goes on by itself, unless
    /// that happened a moment ago too, so that a run that brings the server down stays down.
    pub fn revive(&mut self, now: Time) -> bool {
        for ask in &mut self.asks {
            ask.parked = true;
        }
        if self.status == Status::Blocked || self.status != Status::Running {
            return false;
        }
        if now.saturating_sub(self.revived) < 10 * 60 * 1000 {
            self.status = Status::Paused;
            self.log(
                now,
                Level::Warn,
                "Interrupted twice within 10 minutes, so it waits for you",
            );
            return false;
        }
        self.revived = now;
        self.log(now, Level::Warn, "Interrupted by a restart, and goes on");
        self.settle();
        let (text, with) = (RESTARTED.to_string(), self.with.clone());
        let id = format!("r{now}");
        self.queue.insert(
            0,
            Queued {
                id,
                text,
                with,
                answer: true,
            },
        );
        true
    }

    /// Lets a paused agent work again. With nothing in the queue it goes on where it was.
    pub fn go_on(&mut self, id: String) -> Result<(), String> {
        if self.status == Status::Running {
            return Err("it is working already".into());
        }
        if self.queue.is_empty() {
            let with = self.with.clone();
            self.queue.push(Queued {
                id,
                text: GO_ON.into(),
                with,
                answer: false,
            });
        }
        self.settle();
        Ok(())
    }
}

/// The part of a tool's input that a permission is about.
fn exact(tool: &str, input: &Value) -> String {
    match (tool, input["command"].as_str()) {
        ("Bash", Some(command)) => command.to_string(),
        _ => input.to_string(),
    }
}

/// The questions in the input of Claude's own tool for asking.
pub fn questions(input: &Value) -> Vec<Question> {
    let list = input["questions"].as_array().cloned().unwrap_or_default();
    let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_string();
    list.iter()
        .filter(|q| !text(&q["question"]).is_empty())
        .map(|q| Question {
            text: text(&q["question"]),
            header: text(&q["header"]),
            options: serde_json::from_value(q["options"].clone()).unwrap_or_default(),
            several: q["multiSelect"] == true,
            answer: None,
        })
        .collect()
}

/// Questions with their answers, for an agent whose run ended while it waited.
pub fn answers_in_words(questions: &[Question]) -> String {
    let lines = questions.iter().map(|q| {
        let answer = q.answer.as_deref().unwrap_or("(no answer)");
        format!("You asked: {}\nThe person answered: {answer}", q.text)
    });
    lines.collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn agent() -> Agent {
        Agent {
            id: "a1".into(),
            title: "Fix the login".into(),
            task: "Fix the login".into(),
            folder: "/home/alex/app".into(),
            branch: None,
            with: Choice {
                model: "claude-opus-5-6".into(),
                effort: "medium".into(),
                thinking: true,
            },
            limit: 5.0,
            minutes: 60,
            status: Status::Ready,
            created: 1,
            changed: 1,
            heard: 1,
            worked: 0,
            summary: String::new(),
            steps: Vec::new(),
            next_step: 0,
            doing: String::new(),
            doing_since: 0,
            asks: Vec::new(),
            queue: Vec::new(),
            grants: Vec::new(),
            log: Vec::new(),
            tokens: Tokens::default(),
            cost: 0.0,
            news: false,
            session: "11111111-1111-4111-8111-111111111111".into(),
            begun: false,
            session_cost: 0.0,
            chat: "c1".into(),
            plan_changed: false,
            revived: 0,
        }
    }

    fn plan(titles: &[&str]) -> Vec<(String, String)> {
        titles
            .iter()
            .map(|t| (t.to_string(), String::new()))
            .collect()
    }

    fn order(agent: &Agent) -> Vec<&str> {
        agent.steps.iter().map(|s| s.title.as_str()).collect()
    }

    fn message(id: &str) -> Queued {
        Queued {
            id: id.into(),
            text: id.into(),
            with: agent().with,
            answer: false,
        }
    }

    #[test]
    fn a_new_plan_keeps_what_is_done_and_what_a_person_added() {
        let mut a = agent();
        a.set_plan(&plan(&["Read", "Write", "Test"])).unwrap();
        a.begin_step("s1", None).unwrap();
        a.finish_step("s1", "Read it", None).unwrap();
        a.add_step("Tell Sam", "", From::Person, Some("s1"))
            .unwrap();
        a.set_plan(&plan(&["Read", "Rewrite", " "])).unwrap();
        assert_eq!(order(&a), ["Read", "Tell Sam", "Rewrite"]);
        assert_eq!(a.steps[2].id, "s5");
        assert!(a.set_plan(&plan(&["  "])).is_err());
        assert!(a.set_plan(&plan(&["x"; MOST_STEPS])).is_err());
        assert!(a.set_plan(&plan(&["x"; MOST_STEPS - 1])).is_err());
        assert!(a.add_step(" ", "", From::Person, None).is_err());
        assert!(a.add_step("x", "", From::Person, Some("s99")).is_err());
    }

    #[test]
    fn a_plan_can_be_as_long_as_the_limit() {
        let names: Vec<_> = (0..=MOST_STEPS).map(|n| format!("Step {n}")).collect();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let mut a = agent();
        assert!(a.set_plan(&plan(&names)).is_err());
        a.set_plan(&plan(&names[1..])).unwrap();
        assert_eq!(a.steps.len(), MOST_STEPS);
        assert!(a.add_step("One more", "", From::Person, None).is_err());
    }

    #[test]
    fn the_agent_is_told_only_what_a_person_changed() {
        let mut a = agent();
        a.set_plan(&plan(&["A", "B", "C", "D"])).unwrap();
        a.add_step("E", "", From::Agent, None).unwrap();
        assert!(!a.plan_changed);
        a.add_step("F", "", From::Person, None).unwrap();
        assert!(a.plan_changed);
        a.add_step("G", "", From::Agent, None).unwrap();
        assert!(a.plan_changed);
        // Over one that is under way
        a.begin_step("s3", None).unwrap();
        a.move_step("s2", false).unwrap();
        assert_eq!(order(&a), ["A", "D", "C", "B", "E", "F", "G"]);
        a.now_doing(7, "Reading\nit");
        assert_eq!((a.doing.as_str(), a.doing_since), ("Reading it", 7));
    }

    #[test]
    fn only_steps_that_have_not_started_move_or_are_skipped() {
        let mut a = agent();
        a.set_plan(&plan(&["A", "B", "C", "D"])).unwrap();
        a.begin_step("s2", Some("abc".into())).unwrap();
        a.move_step("s3", true).unwrap();
        assert_eq!(order(&a), ["C", "B", "A", "D"]);
        assert!(a.move_step("s3", true).is_err());
        assert!(a.move_step("s2", false).is_err());
        a.move_step("s1", false).unwrap();
        assert_eq!(order(&a), ["C", "B", "D", "A"]);
        assert!(a.move_step("s1", false).is_err());
        assert!(a.skip_step("s2", true).is_err());
        a.skip_step("s4", true).unwrap();
        assert!(a.begin_step("s4", None).is_err());
        assert!(a.finish_step("s4", "", None).is_err());
        let prompt = a.prompt("Go on");
        assert!(
            prompt.contains("- s4 (skipped, do not do it): D."),
            "{prompt}"
        );
        assert!(prompt.ends_with("\n\nGo on"));
        assert_eq!(a.prompt("Again"), "Again");
        a.skip_step("s4", false).unwrap();
        assert!(a.skip_step("s4", false).is_err());
        assert!(a.plan_changed);
    }

    #[test]
    fn one_step_runs_at_a_time_and_keeps_where_it_started() {
        let mut a = agent();
        a.set_plan(&plan(&["A", "B"])).unwrap();
        a.begin_step("s1", Some("one".into())).unwrap();
        a.begin_step("s2", Some("two".into())).unwrap();
        assert_eq!(a.steps[0].status, StepStatus::Queued);
        assert_eq!(a.current_step().unwrap().id, "s2");
        a.begin_step("s1", Some("three".into())).unwrap();
        assert_eq!(a.steps[0].start.as_deref(), Some("one"));
        a.finish_step("s1", " Works ", Some("four".into())).unwrap();
        assert_eq!(a.steps[0].note, "Works");
        assert_eq!(a.steps[0].end.as_deref(), Some("four"));
        assert!(a.current_step().is_none());
        assert!(a.begin_step("s9", None).is_err());
    }

    #[test]
    fn the_queue_waits_while_paused_or_asked() {
        let mut a = agent();
        assert!(a.take_next().is_none());
        a.queue = vec![message("m1"), message("m2")];
        a.status = Status::Paused;
        assert!(a.take_next().is_none());
        a.status = Status::Failed;
        assert!(a.take_next().is_none());
        a.go_on("x".into()).unwrap();
        assert_eq!(a.take_next().unwrap().id, "m1");
        a.asks.push(Ask {
            id: "q".into(),
            t: 0,
            need: Need::Questions(vec![]),
            tool: String::new(),
            input: Value::Null,
            parked: false,
        });
        assert!(a.take_next().is_none());
        a.settle();
        assert_eq!(a.status, Status::Blocked);
        a.asks[0].parked = true;
        assert_eq!(a.take_next().unwrap().id, "m2");
        a.asks.clear();
        a.go_on("x".into()).unwrap();
        assert_eq!(a.queue[0].text, GO_ON);
        a.status = Status::Running;
        assert!(a.go_on("y".into()).is_err());
    }

    #[test]
    fn it_is_done_when_no_step_is_open() {
        let mut a = agent();
        a.doing = "Reading".into();
        a.settle();
        assert_eq!((a.status, a.doing.as_str()), (Status::Done, ""));
        a.set_plan(&plan(&["A"])).unwrap();
        a.settle();
        assert_eq!(a.status, Status::Ready);
        a.skip_step("s1", true).unwrap();
        a.settle();
        assert_eq!(a.status, Status::Done);
    }

    #[test]
    fn a_yes_covers_only_what_was_shown() {
        let mut a = agent();
        let test = json!({ "command": "cargo test", "description": "Run the tests" });
        assert!(!a.may("Bash", &test));
        a.grant("Bash", &test, true);
        assert!(!a.may("Bash", &json!({ "command": "cargo test --all" })));
        assert!(a.may("Bash", &json!({ "command": "cargo test" })));
        assert!(!a.may("Bash", &test));
        a.grant("Bash", &test, false);
        assert!(a.may("Bash", &test) && a.may("Bash", &test));
        assert!(!a.may("Bash", &json!({ "command": "rm -rf /" })));
        a.grant("WebSearch", &json!({ "query": "x" }), false);
        assert!(a.may("WebSearch", &json!({ "query": "y" })));
        a.grant("Write", &json!({ "file_path": "/x" }), true);
        assert!(!a.may("Write", &json!({ "file_path": "/y" })));
    }

    #[test]
    fn after_a_restart_it_goes_on_once_by_itself() {
        let mut a = agent();
        assert!(!a.revive(1_000_000));
        a.status = Status::Running;
        a.queue = vec![message("m1")];
        assert!(a.revive(1_000_000));
        assert_eq!(a.take_next().unwrap().text, RESTARTED);
        assert_eq!(a.take_next().unwrap().id, "m1");
        a.status = Status::Running;
        assert!(!a.revive(1_000_000 + 599_999));
        assert_eq!(a.status, Status::Paused);
        a.status = Status::Running;
        assert!(a.revive(1_000_000 + 600_000));
    }

    #[test]
    fn questions_are_read_and_answers_told() {
        let input = json!({ "questions": [
            { "question": "Which?", "header": "H", "multiSelect": true,
              "options": [{ "label": "A", "description": "first" }] },
            { "question": " " },
            { "question": "And?" },
        ]});
        let mut list = questions(&input);
        assert_eq!(list.len(), 2);
        assert!(list[0].several && !list[1].several);
        assert_eq!(list[0].options[0].about, "first");
        list[0].answer = Some("A".into());
        let words = answers_in_words(&list);
        assert!(words.contains("You asked: Which?\nThe person answered: A"));
        assert!(words.contains("(no answer)"));
        assert!(questions(&json!({})).is_empty());
    }

    #[test]
    fn titles_and_lines_stay_short() {
        assert_eq!(title_of("\n Fix the login.\nMore"), "Fix the login");
        let long = title_of(&"word ".repeat(30));
        assert!(
            long.chars().count() <= 60 && long.ends_with("word…"),
            "{long}"
        );
        // A space too near the start is no place to cut
        let one = format!("{} {}", "a".repeat(20), "b".repeat(60));
        assert_eq!(
            title_of(&one),
            format!("{} {}…", "a".repeat(20), "b".repeat(37))
        );
        assert_eq!(line("a\n  b"), "a b");
        assert_eq!(
            line(&"é".repeat(LONGEST_LINE + 5)).chars().count(),
            LONGEST_LINE + 1
        );
        let mut a = agent();
        for n in 0..LOG_LINES + 3 {
            a.log(n as Time, Level::Info, "x");
        }
        assert_eq!((a.log.len(), a.log[0].t), (LOG_LINES, 3));
    }
}
