//! One run of a workflow, as plain data: which step may start, and what follows from a result.
//! Nothing here touches the server or the clock, so every rule can be tested alone.
//! `engine.rs` starts the steps and keeps the run in the database.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    advice::endless,
    cards::{
        CONTROLS, CardType, Kind, READ_ONLY, RETRY_LIMIT, TIME_LIMIT, TOKEN_BUDGET, settings_for,
    },
    order::Order,
    workflow::{Card, Workflow},
};

/// Longest result of one step that is kept.
const LONGEST_RESULT: usize = 256 * 1024;
const MOST_LOG_LINES: usize = 2000;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// Something before it is not finished.
    Waiting,
    Running,
    /// A person has to answer.
    NeedsYou,
    Done,
    Failed,
    Declined,
    /// It was changing something when the server stopped, so nobody knows whether it did.
    Unknown,
    Stopped,
    /// Something before it failed or was declined.
    NotRun,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Step {
    pub state: StepState,
    /// How often it was started. It only grows, so a late result is never taken for a new one.
    pub tries: u64,
    /// How often it failed since the run was started or went on.
    failed: u64,
    pub started: Option<u64>,
    pub ended: Option<u64>,
    /// When its time limit ends it.
    pub until: Option<u64>,
    pub result: String,
    /// Why it failed.
    pub problem: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Another run of the same workflow has to end first.
    Queued,
    Running,
    /// Only a person can move it on.
    NeedsYou,
    Done,
    Failed,
    /// Stopped or declined by a person.
    Stopped,
}

impl RunState {
    pub fn is_over(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Stopped)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct LogLine {
    pub at: u64,
    /// `info`, `ok`, `warning` or `critical`.
    pub level: String,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Run {
    pub id: i64,
    /// The name of the workflow's file.
    pub file: String,
    /// The workflow as it was at the start.
    pub workflow: Workflow,
    /// Who or what started it.
    pub by: String,
    pub state: RunState,
    pub started: u64,
    pub ended: Option<u64>,
    pub steps: BTreeMap<String, Step>,
    /// How often each loop went around, by the card it starts at.
    rounds: BTreeMap<String, u64>,
    /// Why a loop went around again, for the card it starts at.
    lessons: BTreeMap<String, String>,
    pub log: Vec<LogLine>,
    /// The notification cards whose note was shown.
    #[serde(default)]
    pub told: Vec<String>,
}

/// A step to start now.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub card: Card,
    pub attempt: u64,
    pub input: String,
}

/// What a person answered.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Approve,
    Decline,
    /// An option, or the text of an ask or edit step.
    Text(String),
    /// For a step nobody knows the end of: it worked, or start it again.
    ItWorked,
    Again,
}

/// A reason why a workflow cannot run.
#[derive(Debug, PartialEq, Serialize)]
pub struct Obstacle {
    pub card: String,
    pub problem: String,
}

/// Everything that stands in the way of a run. `missing` says what a card type needs that this
/// server does not have.
pub fn obstacles(
    workflow: &Workflow,
    missing: &dyn Fn(&CardType) -> Option<String>,
) -> Vec<Obstacle> {
    let mut found = Vec::new();
    let mut add = |card: &Card, problem: String| {
        found.push(Obstacle {
            card: card.id.clone(),
            problem: format!("{}: {problem}", card.title()),
        });
    };
    for card in workflow.cards.iter().filter(|card| !card.is(Kind::Area)) {
        let kind = card.card_type();
        if let Some(why) = missing(kind) {
            add(card, why);
            continue;
        }
        for setting in settings_for(kind, &card.controls) {
            let empty = match card.settings.get(setting.name) {
                None | Some(Value::Null) => true,
                Some(Value::String(text)) => text.trim().is_empty(),
                Some(Value::Array(list)) => list.is_empty(),
                _ => false,
            };
            if setting.needed && empty {
                add(card, format!("fill in \"{}\"", setting.label));
            }
        }
        let names_target = matches!(kind.name, "logs" | "snapshot" | "update" | "restart");
        if names_target && card.runs_on.is_empty() {
            add(card, "say what it runs on".into());
        }
        for control in &CONTROLS {
            let why = match control.name {
                name if !card.has(name) => continue,
                name if !control.works => format!("\"{name}\" does not work yet"),
                TOKEN_BUDGET if !card.is(Kind::Ai) => "only AI steps have a token budget".into(),
                READ_ONLY if kind.changes && !card.is(Kind::Ai) => {
                    "a step that changes the server cannot be read-only".into()
                }
                _ => continue,
            };
            add(card, why);
        }
    }
    for card in endless(workflow, &Order::new(workflow)) {
        add(
            card,
            "it is in a loop with no end; give it a retry limit".into(),
        );
    }
    found
}

fn cut(mut text: String) -> String {
    if text.len() > LONGEST_RESULT {
        let end = (0..=LONGEST_RESULT)
            .rev()
            .find(|&at| text.is_char_boundary(at));
        text.truncate(end.unwrap_or(0));
        text.push_str("\n(cut off here)");
    }
    text
}

impl Run {
    pub fn new(id: i64, file: &str, workflow: Workflow, by: &str, now: u64) -> Self {
        let step = Step {
            state: StepState::Waiting,
            tries: 0,
            failed: 0,
            started: None,
            ended: None,
            until: None,
            result: String::new(),
            problem: String::new(),
        };
        let cards = workflow.cards.iter().filter(|card| !card.is(Kind::Area));
        let steps = cards.map(|card| (card.id.clone(), step.clone())).collect();
        let mut run = Self {
            id,
            file: file.into(),
            by: by.into(),
            state: RunState::Queued,
            started: now,
            ended: None,
            steps,
            rounds: BTreeMap::new(),
            lessons: BTreeMap::new(),
            log: Vec::new(),
            told: Vec::new(),
            workflow,
        };
        let text = format!("{} started by {by}", run.workflow.name);
        run.say(now, "info", text);
        run
    }

    pub fn say(&mut self, at: u64, level: &str, text: String) {
        if self.log.len() < MOST_LOG_LINES {
            self.log.push(LogLine {
                at,
                level: level.into(),
                text,
            });
        }
    }

    fn name(&self, id: &str) -> String {
        self.workflow
            .card(id)
            .map_or(id.into(), |card| card.title().into())
    }

    fn is(&self, id: &str, state: StepState) -> bool {
        self.steps.get(id).is_some_and(|step| step.state == state)
    }

    /// What the cards before this one give it.
    fn input(&self, order: &Order, id: &str) -> String {
        let mut parts: Vec<(String, &str)> = order
            .before(id)
            .filter_map(|card| {
                Some((
                    card.title().to_string(),
                    self.steps.get(&card.id)?.result.as_str(),
                ))
            })
            .filter(|(_, result)| !result.is_empty())
            .collect();
        if let Some(lesson) = self.lessons.get(id) {
            parts.push(("What went wrong last time".into(), lesson));
        }
        match &parts[..] {
            [(_, only)] => only.to_string(),
            _ => {
                let parts = parts
                    .iter()
                    .map(|(name, text)| format!("## {name}\n{}", text.trim_end()));
                parts.collect::<Vec<_>>().join("\n\n")
            }
        }
    }

    /// Marks everything that can start now, and gives the steps that have to be started. Call
    /// it after every change.
    pub fn go_on(&mut self, now: u64) -> Vec<Start> {
        let mut starts = Vec::new();
        if self.state.is_over() {
            return starts;
        }
        let workflow = self.workflow.clone();
        let order = Order::new(&workflow);
        // In this order, a card is always looked at after everything before it
        for id in &order.ids {
            if !self.is(id, StepState::Waiting) {
                continue;
            }
            let states = order.before(id).map(|card| self.steps[&card.id].state);
            let states: Vec<_> = states.collect();
            let lost = |state: &StepState| {
                use StepState::{Declined, Failed, NotRun, Stopped};
                matches!(state, Failed | Declined | NotRun | Stopped)
            };
            let Some(card) = workflow.card(id) else {
                continue;
            };
            if states.iter().any(lost) {
                self.set(id, StepState::NotRun);
                continue;
            }
            if states.iter().any(|state| *state != StepState::Done) {
                continue;
            }
            let input = self.input(&order, id);
            self.begin(card, input, now, &mut starts);
        }
        self.settle(now);
        starts
    }

    fn set(&mut self, id: &str, state: StepState) {
        if let Some(step) = self.steps.get_mut(id) {
            step.state = state;
        }
    }

    fn begin(&mut self, card: &Card, input: String, now: u64, starts: &mut Vec<Start>) {
        let Some(step) = self.steps.get_mut(&card.id) else {
            return;
        };
        step.started = Some(now);
        step.ended = None;
        step.problem.clear();
        if !card.is_step() {
            step.state = StepState::Done;
            step.ended = Some(now);
            let own = card.is(Kind::Data) && input.is_empty();
            step.result = if own { card.description.clone() } else { input };
            return;
        }
        step.tries += 1;
        let limit = card.limit(TIME_LIMIT);
        step.until = limit.map(|minutes| now + minutes * 60_000);
        let attempt = step.tries;
        if card.is(Kind::Human) {
            step.state = StepState::NeedsYou;
            // What the person sees, and what an edit step starts from
            step.result = input;
            let who = if card.who.is_empty() {
                "you"
            } else {
                &card.who
            };
            self.say(
                now,
                "warning",
                format!("{}: waiting for {who}", card.title()),
            );
            return;
        }
        step.state = StepState::Running;
        step.result.clear();
        let on = match (card.runs_on.as_str(), card.model.as_str()) {
            ("", "") => String::new(),
            ("", model) => format!(" with {model}"),
            (target, _) => format!(" on {target}"),
        };
        let again = if step.failed > 0 {
            format!(", try {}", step.failed + 1)
        } else {
            String::new()
        };
        self.say(now, "info", format!("{}: started{on}{again}", card.title()));
        starts.push(Start {
            card: card.clone(),
            attempt,
            input,
        });
    }

    /// Takes the result of a step. A late one, of a step that was stopped or started again, is
    /// left out.
    pub fn finish(&mut self, id: &str, attempt: u64, result: Result<String, String>, now: u64) {
        let running = |step: &&mut Step| step.state == StepState::Running && step.tries == attempt;
        let Some(step) = self.steps.get_mut(id).filter(running) else {
            return;
        };
        step.ended = Some(now);
        step.until = None;
        match result {
            Ok(text) => {
                step.state = StepState::Done;
                step.result = cut(text);
                let text = format!("{}: done", self.name(id));
                self.say(now, "ok", text);
            }
            Err(problem) => self.fail(id, cut(problem), now),
        }
        self.settle(now);
    }

    /// A failed step tries again if it may. If it is the check at the end of a loop, the loop
    /// goes around again instead.
    fn fail(&mut self, id: &str, problem: String, now: u64) {
        let first_line = problem.lines().next().unwrap_or_default().to_string();
        let text = format!("{}: failed: {first_line}", self.name(id));
        self.say(now, "critical", text);
        let workflow = self.workflow.clone();
        let order = Order::new(&workflow);
        let ends_here = |from: &str| {
            let is_step = workflow.card(from).is_some_and(Card::is_step);
            from == id || (!is_step && order.steps_before(from).iter().any(|step| step.id == id))
        };
        let around = order.loops().into_iter().find(|part| ends_here(part.from));
        let limit = |ids: &[&str]| {
            let cards = ids.iter().filter_map(|id| workflow.card(id));
            cards.filter_map(|card| card.limit(RETRY_LIMIT)).max()
        };
        let Some(step) = self.steps.get_mut(id) else {
            return;
        };
        step.problem = problem.clone();
        step.failed += 1;
        if let Some(part) = around {
            let rounds = self.rounds.get(part.to).unwrap_or(&1) + 1;
            if rounds <= limit(&part.cards).unwrap_or(1) {
                self.rounds.insert(part.to.into(), rounds);
                let text = format!("Going back to {}, round {rounds}", self.name(part.to));
                self.lessons.insert(part.to.into(), problem);
                for id in part.cards {
                    self.set(id, StepState::Waiting);
                }
                self.say(now, "info", text);
                return;
            }
        } else if step.failed < limit(&[id]).unwrap_or(1) {
            step.state = StepState::Waiting;
            return;
        }
        self.set(id, StepState::Failed);
    }

    /// Steps whose time limit has passed.
    pub fn overdue(&self, now: u64) -> Vec<(String, u64)> {
        let late = |step: &Step| {
            let open = matches!(step.state, StepState::Running | StepState::NeedsYou);
            open && step.until.is_some_and(|until| now >= until)
        };
        let steps = self.steps.iter().filter(|(_, step)| late(step));
        steps.map(|(id, step)| (id.clone(), step.tries)).collect()
    }

    pub fn time_is_up(&mut self, id: &str, now: u64) {
        let Some(step) = self.steps.get_mut(id) else {
            return;
        };
        step.ended = Some(now);
        step.until = None;
        self.fail(id, "it took longer than its time limit".into(), now);
        self.settle(now);
    }

    /// Takes what a person answered.
    pub fn answer(&mut self, id: &str, answer: Answer, by: &str, now: u64) -> Result<(), String> {
        let name = self.name(id);
        let kind = self.workflow.card(id).map_or("", |card| card.kind.as_str());
        let options = self
            .workflow
            .card(id)
            .and_then(|card| card.settings.get("options"));
        let options = options
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let step = self.steps.get_mut(id).ok_or("there is no such step")?;
        let (state, result, says) = match (step.state, answer) {
            (StepState::NeedsYou, Answer::Decline) => (
                StepState::Declined,
                None,
                format!("declined by {by}. Nothing after it runs"),
            ),
            (StepState::NeedsYou, Answer::Approve) if kind == "approve" => {
                let result = format!("Approved by {by}");
                (StepState::Done, Some(result), format!("approved by {by}"))
            }
            (StepState::NeedsYou, Answer::Text(text)) if kind == "choose" => {
                if !options.iter().any(|option| *option == text) {
                    return Err("choose one of the options".into());
                }
                let says = format!("{by} chose {text}");
                (StepState::Done, Some(text), says)
            }
            (StepState::NeedsYou, Answer::Text(text)) if matches!(kind, "ask" | "edit") => (
                StepState::Done,
                Some(cut(text)),
                format!("answered by {by}"),
            ),
            (StepState::Unknown, Answer::ItWorked) => {
                (StepState::Done, None, format!("{by} says it worked"))
            }
            (StepState::Unknown, Answer::Again) => {
                (StepState::Waiting, None, format!("{by} starts it again"))
            }
            (StepState::Unknown, Answer::Decline) => {
                (StepState::Declined, None, format!("ended by {by}"))
            }
            (StepState::NeedsYou | StepState::Unknown, _) => {
                return Err("that is not an answer to this step".into());
            }
            _ => return Err("this step is not waiting for an answer".into()),
        };
        step.state = state;
        step.until = None;
        step.ended = Some(now);
        if let Some(result) = result {
            step.result = result;
        }
        let level = if state == StepState::Declined {
            "critical"
        } else {
            "ok"
        };
        self.say(now, level, format!("{name}: {says}"));
        self.settle(now);
        Ok(())
    }

    /// Starts nothing new. Gives the steps that are still going, so they can be ended.
    pub fn stop(&mut self, by: &str, now: u64) -> Vec<(String, u64)> {
        let mut running = Vec::new();
        for (id, step) in &mut self.steps {
            use StepState::{NeedsYou, Running, Unknown, Waiting};
            if step.state == Running {
                running.push((id.clone(), step.tries));
            }
            match step.state {
                Running | NeedsYou | Unknown => {
                    step.state = StepState::Stopped;
                    step.ended = Some(now);
                }
                Waiting => step.state = StepState::NotRun,
                _ => {}
            }
        }
        if !self.state.is_over() {
            self.state = RunState::Stopped;
            self.ended = Some(now);
            self.say(now, "critical", format!("Stopped by {by}"));
        }
        running
    }

    /// Goes on from where it failed or was stopped. What was done stays done.
    pub fn retry(&mut self, by: &str, now: u64) -> Result<(), String> {
        if !matches!(self.state, RunState::Failed | RunState::Stopped) {
            return Err("only a run that failed or was stopped can go on".into());
        }
        for step in self
            .steps
            .values_mut()
            .filter(|step| step.state != StepState::Done)
        {
            step.state = StepState::Waiting;
            step.failed = 0;
        }
        self.rounds.clear();
        self.state = RunState::Running;
        self.ended = None;
        self.say(
            now,
            "info",
            format!("Started again by {by}, from where it ended"),
        );
        Ok(())
    }

    /// After the program was started again: steps that only look start over, and AI steps are
    /// asked for once more, which gives the same answer. Whether a change was made is unknown.
    pub fn wake(&mut self, now: u64) -> Vec<Start> {
        let mut starts = Vec::new();
        let workflow = self.workflow.clone();
        let order = Order::new(&workflow);
        for card in &workflow.cards {
            if !self.is(&card.id, StepState::Running) {
                continue;
            }
            if card.is(Kind::Ai) {
                starts.push(Start {
                    card: card.clone(),
                    attempt: self.steps[&card.id].tries,
                    input: self.input(&order, &card.id),
                });
            } else if card.card_type().changes {
                self.unknown(&card.id, self.steps[&card.id].tries, now);
            } else {
                self.set(&card.id, StepState::Waiting);
            }
        }
        self.settle(now);
        starts
    }

    /// A step was cut off, and nobody knows what it did.
    pub fn unknown(&mut self, id: &str, attempt: u64, now: u64) {
        let running = |step: &Step| step.state == StepState::Running && step.tries == attempt;
        if !self.steps.get(id).is_some_and(running) {
            return;
        }
        self.set(id, StepState::Unknown);
        let text = format!("{}: it was cut off. Say whether it worked", self.name(id));
        self.say(now, "warning", text);
        self.settle(now);
    }

    /// Works out the state of the whole run from its steps.
    fn settle(&mut self, now: u64) {
        if self.state.is_over() {
            return;
        }
        let any = |state: StepState| self.steps.values().any(|step| step.state == state);
        self.state = if any(StepState::Running) {
            RunState::Running
        } else if any(StepState::NeedsYou) || any(StepState::Unknown) {
            RunState::NeedsYou
        } else if self
            .steps
            .values()
            .any(|step| step.state == StepState::Waiting)
        {
            // Something can go on, or can now be marked as not run
            RunState::Running
        } else if any(StepState::Failed) {
            RunState::Failed
        } else if any(StepState::Declined) {
            RunState::Stopped
        } else {
            RunState::Done
        };
        if self.state.is_over() {
            self.ended = Some(now);
            let (done, all) = self.progress();
            let (word, level) = match self.state {
                RunState::Done => ("Finished", "ok"),
                RunState::Failed => ("Failed", "critical"),
                _ => ("Ended", "warning"),
            };
            self.say(now, level, format!("{word}, {done} of {all} steps done"));
        }
    }

    /// Steps that are done, and all of them. Data cards and touchpoints do not count.
    pub fn progress(&self) -> (usize, usize) {
        let steps = || self.workflow.cards.iter().filter(|card| card.is_step());
        (
            steps()
                .filter(|card| self.is(&card.id, StepState::Done))
                .count(),
            steps().count(),
        )
    }

    /// The step a person has to answer first.
    pub fn waits_for(&self) -> Option<&Card> {
        let waits = |state| {
            self.workflow
                .cards
                .iter()
                .find(|card| self.is(&card.id, state))
        };
        waits(StepState::Unknown).or_else(|| waits(StepState::NeedsYou))
    }

    pub fn is_kept(&self) -> bool {
        self.workflow
            .cards
            .iter()
            .any(|card| card.has(crate::cards::KEEP_RECORD))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::flow;

    fn start(text: &str) -> Run {
        Run::new(1, "test", flow(text), "alex", 1000)
    }

    fn with(text: &str, how: impl Fn(&mut Workflow)) -> Run {
        let mut made = flow(text);
        how(&mut made);
        Run::new(1, "test", made, "alex", 1000)
    }

    fn names(starts: &[Start]) -> String {
        starts
            .iter()
            .map(|start| start.card.id.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The state of every step in one word each.
    fn states(run: &Run) -> String {
        let word = |state| {
            serde_json::to_value(state)
                .unwrap()
                .as_str()
                .unwrap()
                .to_string()
        };
        let steps = run
            .steps
            .iter()
            .map(|(id, step)| format!("{id}:{}", word(step.state)));
        steps.collect::<Vec<_>>().join(" ")
    }

    fn done(run: &mut Run, id: &str, text: &str) -> Vec<Start> {
        run.finish(id, run.steps[id].tries, Ok(text.into()), 2000);
        run.go_on(2000)
    }

    fn fails(run: &mut Run, id: &str) -> Vec<Start> {
        run.finish(id, run.steps[id].tries, Err("bad\nmore".into()), 2000);
        run.go_on(2000)
    }

    #[test]
    fn steps_start_when_everything_before_them_is_done() {
        let mut run = start("s:sched>a,b a:logs>x b:check>c x:log>c c:logs>n n:notify g:note");
        assert_eq!(run.state, RunState::Queued);
        let starts = run.go_on(1000);
        assert_eq!(names(&starts), "a b", "separate branches run side by side");
        assert_eq!(run.state, RunState::Running);
        assert_eq!(names(&done(&mut run, "a", "lines")), "");
        let starts = done(&mut run, "b", "fine");
        assert_eq!(names(&starts), "c");
        assert_eq!(starts[0].input, "## B\nfine\n\n## X\nlines");
        assert_eq!(run.progress(), (2, 3));
        assert_eq!(names(&done(&mut run, "c", "all good")), "");
        assert_eq!(run.state, RunState::Done);
        assert_eq!(run.ended, Some(2000));
        assert_eq!(run.steps["n"].result, "all good");
        assert_eq!(run.log.last().unwrap().text, "Finished, 3 of 3 steps done");
        assert!(run.go_on(3000).is_empty());
        assert!(run.log[0].text.contains("started by alex"));
    }

    #[test]
    fn a_failure_stops_only_what_follows_it() {
        let mut run = start("a:logs>b b:logs c:logs>d d:logs");
        run.go_on(1000);
        assert_eq!(names(&fails(&mut run, "a")), "");
        assert_eq!(states(&run), "a:failed b:not_run c:running d:waiting");
        assert_eq!(names(&done(&mut run, "c", "")), "d");
        done(&mut run, "d", "");
        assert_eq!(run.state, RunState::Failed);
        assert_eq!(run.steps["a"].problem, "bad\nmore");
        assert!(run.log.iter().any(|line| line.text == "A: failed: bad"));
        // Going on from there
        run.retry("sam", 3000).unwrap();
        assert_eq!((run.state, run.ended), (RunState::Running, None));
        let starts = run.go_on(3000);
        assert_eq!((names(&starts).as_str(), starts[0].attempt), ("a", 2));
        assert_eq!(states(&run), "a:running b:waiting c:done d:done");
        assert!(run.retry("sam", 3000).is_err());
    }

    #[test]
    fn a_person_answers() {
        let mut run = with("a:logs>p p:approve>c c:choose>e e:edit>q q:ask", |w| {
            w.cards[2]
                .settings
                .insert("options".into(), json!(["one", "two"]));
        });
        run.go_on(1000);
        assert!(
            run.answer("p", Answer::Approve, "alex", 1).is_err(),
            "not yet"
        );
        done(&mut run, "a", "the plan");
        assert_eq!(run.state, RunState::NeedsYou);
        assert_eq!(run.waits_for().unwrap().id, "p");
        assert_eq!(
            run.steps["p"].result, "the plan",
            "the person sees what they approve"
        );
        assert!(
            run.answer("p", Answer::Text("yes".into()), "alex", 1)
                .is_err()
        );
        assert!(run.answer("p", Answer::ItWorked, "alex", 1).is_err());
        assert!(run.answer("z", Answer::Approve, "alex", 1).is_err());
        run.answer("p", Answer::Approve, "alex", 1).unwrap();
        run.go_on(1);
        assert_eq!(run.steps["p"].result, "Approved by alex");
        assert!(
            run.answer("c", Answer::Text("three".into()), "alex", 1)
                .is_err()
        );
        assert!(run.answer("c", Answer::Approve, "alex", 1).is_err());
        run.answer("c", Answer::Text("two".into()), "alex", 1)
            .unwrap();
        run.go_on(1);
        assert_eq!(
            run.steps["e"].result, "two",
            "an edit starts from what it gets"
        );
        run.answer("e", Answer::Text("three".into()), "alex", 1)
            .unwrap();
        run.go_on(1);
        run.answer("q", Answer::Text("four".into()), "alex", 1)
            .unwrap();
        assert_eq!(run.state, RunState::Done);
        assert_eq!(run.waits_for(), None);
    }

    #[test]
    fn declining_stops_everything_after_that_step() {
        let mut run = start("p:approve>u u:update>n n:notify");
        assert!(run.go_on(1000).is_empty());
        run.answer("p", Answer::Decline, "alex", 1).unwrap();
        assert!(run.go_on(1).is_empty());
        assert_eq!(states(&run), "n:not_run p:declined u:not_run");
        assert_eq!(run.state, RunState::Stopped);
        assert_eq!(run.log.last().unwrap().text, "Ended, 0 of 2 steps done");
    }

    #[test]
    fn a_step_tries_again_up_to_its_limit() {
        let mut run = with("a:logs>b b:logs", |w| {
            w.cards[0].controls.push(RETRY_LIMIT.into());
            w.cards[0].settings.insert("tries".into(), json!(2));
        });
        run.go_on(1000);
        let starts = fails(&mut run, "a");
        assert_eq!((names(&starts).as_str(), starts[0].attempt), ("a", 2));
        assert_eq!(run.steps["a"].problem, "");
        run.finish("a", 1, Ok("late".into()), 2000);
        assert!(
            run.is("a", StepState::Running),
            "the first try no longer counts"
        );
        assert_eq!(names(&fails(&mut run, "a")), "");
        assert_eq!(run.state, RunState::Failed);
    }

    #[test]
    fn the_log_says_how_it_went() {
        let mut run = with("a:logs", |w| {
            w.cards[0].controls.push(RETRY_LIMIT.into());
            w.cards[0].settings.insert("tries".into(), json!(2));
            w.cards[0].runs_on = "web".into();
        });
        run.go_on(1000);
        fails(&mut run, "a");
        fails(&mut run, "a");
        let log: Vec<_> = (run.log.iter())
            .map(|line| (line.level.as_str(), line.text.as_str()))
            .collect();
        for line in [
            ("info", "A: started on web"),
            ("critical", "A: failed: bad"),
            ("info", "A: started on web, try 2"),
        ] {
            assert!(log.contains(&line), "{line:?} in {log:?}");
        }
        assert_eq!(
            log.last().unwrap(),
            &("critical", "Failed, 0 of 1 steps done")
        );
    }

    #[test]
    fn a_wrong_answer_is_told_apart_from_a_late_one() {
        let mut run = start("p:approve");
        run.go_on(1000);
        let mut answer = |answer| run.answer("p", answer, "alex", 1);
        assert_eq!(
            answer(Answer::Again).unwrap_err(),
            "that is not an answer to this step"
        );
        answer(Answer::Approve).unwrap();
        assert_eq!(
            answer(Answer::Approve).unwrap_err(),
            "this step is not waiting for an answer"
        );
        let level = |text: &str| {
            let found = run.log.iter().find(|line| line.text.contains(text));
            found.unwrap().level.clone()
        };
        assert_eq!(level("pproved"), "ok");
    }

    #[test]
    fn only_the_check_at_the_end_starts_a_loop_again() {
        let mut run = with("a:logs>m m:logs>d d:log>t t:test>r r:report>a", |w| {
            w.cards[0].controls.push(RETRY_LIMIT.into());
        });
        run.go_on(1000);
        done(&mut run, "a", "");
        assert_eq!(names(&fails(&mut run, "m")), "");
        assert_eq!(run.state, RunState::Failed);
    }

    #[test]
    fn a_loop_goes_around_until_its_check_passes() {
        let make = || {
            with(
                "a:logs>c c:code>d d:diff>t t:test>r r:report>c,n n:notify",
                |w| {
                    w.cards[1].controls.push(RETRY_LIMIT.into());
                },
            )
        };
        let mut run = make();
        run.go_on(1000);
        done(&mut run, "a", "log");
        assert_eq!(names(&done(&mut run, "c", "diff 1")), "t");
        let starts = fails(&mut run, "t");
        assert_eq!(names(&starts), "c", "back to the start of the loop");
        assert_eq!(
            starts[0].input,
            "## A\nlog\n\n## What went wrong last time\nbad\nmore"
        );
        assert!(
            run.is("a", StepState::Done),
            "what is outside the loop stays done"
        );
        done(&mut run, "c", "diff 2");
        assert_eq!(run.steps["d"].result, "diff 2");
        done(&mut run, "t", "passed");
        assert_eq!(run.state, RunState::Done);

        let mut run = make();
        run.go_on(1000);
        done(&mut run, "a", "log");
        for round in 1..=3 {
            assert_eq!(names(&done(&mut run, "c", "")), "t", "round {round}");
            fails(&mut run, "t");
        }
        assert_eq!(run.state, RunState::Failed);
        assert!(run.is("n", StepState::NotRun));
    }

    #[test]
    fn time_limits_end_steps() {
        let mut run = with("a:logs b:ask", |w| {
            for card in &mut w.cards {
                card.controls.push(TIME_LIMIT.into());
                card.settings.insert("minutes".into(), json!(2));
            }
        });
        run.go_on(1000);
        assert!(run.overdue(120_999).is_empty());
        assert_eq!(
            run.overdue(121_000),
            [("a".to_string(), 1), ("b".to_string(), 1)]
        );
        run.time_is_up("a", 121_000);
        run.time_is_up("b", 121_000);
        assert_eq!(run.state, RunState::Failed);
        assert!(run.steps["a"].problem.contains("time limit"));
        assert!(run.overdue(999_999).is_empty());
        let mut free = start("a:logs");
        free.go_on(1000);
        assert!(free.overdue(u64::MAX).is_empty());
    }

    #[test]
    fn stopping_ends_everything() {
        let mut run = start("a:logs>b b:logs c:ask d:logs");
        run.go_on(1000);
        done(&mut run, "d", "");
        assert_eq!(run.stop("alex", 5), [("a".to_string(), 1)]);
        assert_eq!(states(&run), "a:stopped b:not_run c:stopped d:done");
        assert_eq!((run.state, run.ended), (RunState::Stopped, Some(5)));
        run.finish("a", 1, Ok("late".into()), 6);
        assert_eq!(states(&run), "a:stopped b:not_run c:stopped d:done");
        let lines = run.log.len();
        assert!(run.stop("alex", 7).is_empty());
        assert_eq!(run.log.len(), lines);
    }

    #[test]
    fn a_run_carries_on_after_a_restart() {
        let mut run = start("a:logs>b b:logs c:summary u:update>v v:logs");
        run.go_on(1000);
        let saved = serde_json::to_string(&run).unwrap();
        let mut run: Run = serde_json::from_str(&saved).unwrap();
        let again = run.wake(3000);
        assert_eq!(
            (names(&again).as_str(), again[0].attempt),
            ("c", 1),
            "the same try"
        );
        assert_eq!(
            states(&run),
            "a:waiting b:waiting c:running u:unknown v:waiting"
        );
        assert_eq!(names(&run.go_on(3000)), "a", "looking again does no harm");
        assert_eq!(run.waits_for().unwrap().id, "u");
        assert!(run.answer("u", Answer::Approve, "alex", 1).is_err());
        let mut other = run.clone();
        run.answer("u", Answer::ItWorked, "alex", 1).unwrap();
        assert_eq!(names(&run.go_on(1)), "v");
        other.answer("u", Answer::Again, "alex", 1).unwrap();
        assert_eq!(names(&other.go_on(1)), "u");
        other.unknown("u", 1, 1);
        assert!(other.is("u", StepState::Running), "an earlier try");
        other.unknown("u", 2, 1);
        other.answer("u", Answer::Decline, "alex", 1).unwrap();
        other.go_on(1);
        assert!(other.is("v", StepState::NotRun));
    }

    #[test]
    fn data_cards_hold_text() {
        let mut run = with("t:text>l l:logs", |w| {
            w.cards[0].description = "hello".into()
        });
        assert_eq!(run.go_on(1)[0].input, "hello");
        done(&mut run, "l", &"é".repeat(LONGEST_RESULT));
        let result = &run.steps["l"].result;
        assert!(result.len() < LONGEST_RESULT + 20 && result.ends_with("(cut off here)"));
    }

    #[test]
    fn what_stands_in_the_way_is_listed() {
        let mut made = flow("c:choose l:logs r:render x:check>l n:note");
        made.cards[0].controls = vec![TOKEN_BUDGET.into(), "Dry run first".into()];
        made.cards[3].settings.insert("address".into(), json!(" "));
        let missing =
            |card: &CardType| (card.name == "render").then(|| "needs Blender".to_string());
        let found: Vec<_> = obstacles(&made, &missing)
            .into_iter()
            .map(|o| o.problem)
            .collect();
        assert_eq!(
            found,
            [
                "C: fill in \"Options\"",
                "C: only AI steps have a token budget",
                "C: \"Dry run first\" does not work yet",
                "L: say what it runs on",
                "R: needs Blender",
                "X: fill in \"Web address\"",
            ]
        );
        let mut made = flow("a:logs>b b:command>a");
        made.cards[0].runs_on = "web".into();
        made.cards[1].settings.insert("command".into(), json!("ls"));
        made.cards[1].controls.push(READ_ONLY.into());
        let found = obstacles(&made, &|_| None);
        assert_eq!(found.len(), 2);
        assert!(found[0].problem.contains("cannot be read-only"));
        assert_eq!(found[1].card, "a");
        made.cards[1].controls = vec![RETRY_LIMIT.into()];
        assert_eq!(obstacles(&made, &|_| None), []);
        // An AI step can look at files without changing them
        let mut made = flow("a:code");
        made.cards[0].controls.push(READ_ONLY.into());
        assert_eq!(
            obstacles(&made, &|_| None)[0].problem,
            "A: fill in \"Folder\""
        );
        made.cards[0]
            .settings
            .insert("folder".into(), json!("site"));
        assert_eq!(obstacles(&made, &|_| None), []);
        assert!(!start("a:ask").is_kept());
    }
}
