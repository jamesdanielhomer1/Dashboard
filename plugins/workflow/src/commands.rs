//! The commands that agents and people type. Every answer is JSON, and a refusal says what to
//! try. An agent's changes are marked on the cards, and only a person can start what it changed.

use std::collections::BTreeMap;

use plugin_kit::Caller;
use serde_json::{Map, Value, json};

use crate::{
    advice::{look, new_card},
    cards::{CONTROLS, DIRECTIONS, Kind, TYPES, card_type},
    files::File,
    order::Order,
    place::{self, Area},
    requests::{AgentChange, No, Plugin, Reply, apply_fix},
    rewrite::rewrite,
    run::{Run, StepState},
    workflow::{CARD_KEYS, Card, Workflow, from_json, parse},
};

const MOST_UNDO: usize = 50;

struct Input<'a> {
    plugin: &'a Plugin,
    caller: &'a Caller,
    words: Vec<String>,
    named: BTreeMap<String, String>,
    /// The lines below the command.
    body: &'a str,
    /// The workflow that is open on the page.
    open: Option<&'a str>,
}

struct Command {
    name: &'static str,
    usage: &'static str,
    does: &'static str,
    changes: bool,
    run: fn(&mut Input) -> Reply,
}

const fn command(
    name: &'static str,
    usage: &'static str,
    does: &'static str,
    run: fn(&mut Input) -> Reply,
) -> Command {
    Command {
        name,
        usage,
        does,
        changes: false,
        run,
    }
}

impl Command {
    const fn changes(mut self) -> Self {
        self.changes = true;
        self
    }
}

static COMMANDS: [Command; 26] = [
    command("help", "help", "List every command, or help add for one", help),
    command("state", "state", "The open workflow, its run and what needs attention", state),
    command("workflows", "workflows", "List the workflows", workflows),
    command("open", "open \"Nightly clean-up\"", "Work on another workflow, and show it to the person", open),
    command("card-types", "card-types", "Card types, their settings, and controls you can use", card_types),
    command("cards", "cards find=log", "List cards in the order they run, optionally by part of the name", cards),
    command("get", "get \"Find the cause\"", "Everything about one card", get),
    command("select", "select \"Find the cause\"", "Show a card to the person", select),
    command("check", "check", "Suggestions, loose ends, good patterns, and what stops it from running", check),
    command("yaml", "yaml", "The workflow as YAML, the same text the person can edit", yaml),
    command("status", "status", "How the newest run is going", status),
    command("log", "log", "Lines from the newest run", log),
    command("result", "result \"Find the cause\"", "What a step gave in the newest run", result),
    command("add", "add logs name=\"Read the log\" after=\"Every night\" output=log runs_on=web",
        "Add a card. after connects it from another card, output adds a data card for its result. Takes everything that set takes", add).changes(),
    command("set", "set \"Find the cause\" model=\"Opus 5.6\" controls=\"Token budget,Time limit\" minutes=5",
        "Change a card: its name, description, who, direction, controls, model, runs_on and settings. Use none to clear one", set).changes(),
    command("connect", "connect \"Read the log\" to=\"Find the cause\"", "Draw a line from one card to another", connect).changes(),
    command("disconnect", "disconnect \"Read the log\" to=\"Find the cause\"", "Remove a line", disconnect).changes(),
    command("delete", "delete \"Find the cause\"", "Delete a card and its lines. undo brings it back", delete).changes(),
    command("fix", "fix budget", "Apply one suggestion, by the name that check gives", fix).changes(),
    command("tidy", "tidy", "Line up the cards", tidy).changes(),
    command("apply", "apply, then the YAML on the next lines",
        "Replace the workflow with this YAML. Cards that keep their id keep their place", apply).changes(),
    command("new", "new \"Nightly clean-up\"", "Make an empty workflow and open it", new).changes(),
    command("build", "build, then the YAML on the next lines",
        "Save the YAML as a new workflow. Leave out at to have the cards lined up", build).changes(),
    command("undo", "undo", "Undo the last change, if an agent made it", undo).changes(),
    command("run", "run", "Start the workflow. It stops at steps that need a person", start).changes(),
    command("stop", "stop", "Stop the run", stop).changes(),
];

const PERSON_ONLY: [&str; 5] = [
    "answer, approve or decline a step",
    "start a workflow that changes the server, or that has cards an agent changed",
    "turn on a schedule or alert",
    "delete a workflow",
    "undo a change that a person made",
];

/// Splits a line into words and name=value pairs. Quotes keep spaces together.
fn split(line: &str) -> Result<(Vec<String>, BTreeMap<String, String>), No> {
    let mut words = Vec::new();
    let mut named = BTreeMap::new();
    let mut letters = line.trim().chars().peekable();
    while letters.peek().is_some() {
        let mut word = String::new();
        let mut name = None;
        let mut quoted = false;
        while let Some(c) = letters.next() {
            match c {
                '"' => quoted = !quoted,
                '\\' if quoted => word.push(match letters.next() {
                    Some('n') => '\n',
                    Some(other) => other,
                    None => '\\',
                }),
                c if c.is_whitespace() && !quoted => break,
                '=' if !quoted && name.is_none() && is_word(&word) => {
                    name = Some(std::mem::take(&mut word).to_lowercase());
                }
                c => word.push(c),
            }
        }
        if quoted {
            return Err(No::new(
                "A quote is not closed",
                "Write \\\" for a quote inside quotes",
            ));
        }
        match name {
            Some(name) => drop(named.insert(name, word)),
            None => words.push(word),
        }
        while letters.next_if(|c| c.is_whitespace()).is_some() {}
    }
    Ok((words, named))
}

fn is_word(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
}

/// Which commands a request may run. The action log must never miss a change, or name another
/// command than the one that ran.
#[derive(Clone, Copy)]
pub enum Allowed<'a> {
    Reading,
    Only(&'a str),
}

pub fn run(
    plugin: &Plugin,
    caller: &Caller,
    text: &str,
    open: Option<&str>,
    allowed: Allowed,
) -> Reply {
    let text = text.trim();
    let (line, body) = text.split_once('\n').unwrap_or((text, ""));
    let (mut words, mut named) = split(line)?;
    let name = if words.is_empty() {
        String::new()
    } else {
        words.remove(0).to_lowercase()
    };
    let name = name.trim_end_matches(',');
    // The name of an agent comes from its key, so what it says about itself does not count
    named.remove("as");
    if matches!(name, "approve" | "decline" | "answer" | "allow") {
        let hint = "Tell the person which step waits. status names it";
        return Err(No::new("Only a person can answer a step", hint));
    }
    let Some(command) = COMMANDS.iter().find(|command| command.name == name) else {
        return Err(No::new(
            format!("Unknown command {name}"),
            "Send help for the list",
        ));
    };
    match allowed {
        Allowed::Reading if command.changes => {
            let hint =
                format!("Send it as {{\"do\": \"command\", \"id\": \"{name}\", \"text\": …}}.");
            return Err(No::new(format!("{name} changes something"), &hint));
        }
        Allowed::Only(only) if only != name => {
            return Err(No::new(
                "The id is not the name of the command",
                &format!("Use {name}."),
            ));
        }
        _ => {}
    }
    // A name without quotes is still one name
    if let [_, second, ..] = &words[..] {
        if matches!(name, "add" | "fix") {
            return Err(No::new(
                format!("{second} does not belong here"),
                &format!("Send: {}", command.usage),
            ));
        }
        words = vec![words.join(" ")];
    }
    let mut input = Input {
        plugin,
        caller,
        words,
        named,
        body,
        open,
    };
    let reply = (command.run)(&mut input)?;
    match input.named.keys().next() {
        // Commands take out what they use before they change anything
        Some(left) if !command.changes => Err(No::new(
            format!("{name} does not take {left}"),
            &format!("Send: {}", command.usage),
        )),
        _ => Ok(reply),
    }
}

impl Input<'_> {
    fn first(&self) -> &str {
        self.words.first().map_or("", String::as_str)
    }

    fn take(&mut self, name: &str) -> Option<String> {
        self.named.remove(name)
    }

    /// Refuses what a command does not know, before it changes anything.
    fn nothing_else(&self) -> Result<(), No> {
        match self.named.keys().next() {
            Some(name) => Err(No::new(
                format!("{name} does not belong here"),
                "Send help for the commands",
            )),
            None => Ok(()),
        }
    }

    /// The workflow to work on: `in=`, the open one, or the only one.
    fn file(&mut self) -> Result<File, No> {
        let files = &self.plugin.files;
        if let Some(name) = self.named.remove("in") {
            return Ok(files.find(&name)?);
        }
        let last = self
            .plugin
            .open
            .lock()
            .unwrap()
            .get(&self.caller.by.name)
            .cloned();
        if let Some(id) = self.open.map(String::from).or(last)
            && let Ok(file) = files.read(&id)
        {
            return Ok(file);
        }
        match &files.ids()?[..] {
            [] => Err(No::new(
                "There is no workflow yet",
                "Send build and the YAML on the next lines",
            )),
            [only] => Ok(files.read(only)?),
            _ => Err(No::new(
                "Say which workflow",
                "Send workflows, then open \"Name\", or add in=\"Name\"",
            )),
        }
    }

    fn remember(&self, id: &str) {
        let mut open = self.plugin.open.lock().unwrap();
        open.insert(self.caller.by.name.clone(), id.into());
    }

    /// Changes the workflow and saves it. If `how` fails, nothing is saved.
    fn change<T>(
        &mut self,
        how: impl FnOnce(&mut Self, &mut Workflow) -> Result<T, No>,
    ) -> Result<(T, File), No> {
        let file = self.file()?;
        let before = file.workflow.clone()?;
        let mut made = before.clone();
        place::fill(&mut made);
        let result = how(self, &mut made)?;
        self.nothing_else()?;
        // The same check as for a file, so a command can never save what a file cannot hold
        let mut made = from_json(&json!(made))?;
        self.mark(&before, &mut made);
        let text = rewrite(Some(&file.text), &made)?;
        Ok((result, self.save(&file, &text)?))
    }

    /// Writes on each card that is new or different which agent did that.
    fn mark(&self, before: &Workflow, made: &mut Workflow) {
        let same = |card: &Card| {
            let old = before.card(&card.id);
            // A new place alone changes nothing that runs
            old.is_some_and(|old| {
                Card {
                    at: None,
                    size: None,
                    ..old.clone()
                } == Card {
                    at: None,
                    size: None,
                    ..card.clone()
                }
            })
        };
        let name = if !self.caller.is_person() {
            self.caller.by.name.as_str()
        } else {
            ""
        };
        for card in &mut made.cards {
            if !same(card) {
                card.edited_by = name.chars().filter(|c| !c.is_control()).take(60).collect();
            }
        }
    }

    fn save(&self, file: &File, text: &str) -> Result<File, No> {
        let saved = self.plugin.files.save(&file.id, &file.version, text)?;
        if !self.caller.is_person() && saved.version != file.version {
            let mut undo = self.plugin.undo.lock().unwrap();
            undo.push(AgentChange {
                file: file.id.clone(),
                before: file.text.clone(),
                after: saved.version.clone(),
            });
            let extra = undo.len().saturating_sub(MOST_UNDO);
            undo.drain(..extra);
        }
        self.remember(&file.id);
        self.plugin.changed(&saved);
        Ok(saved)
    }

    fn newest_run(&mut self) -> Result<Run, No> {
        let file = self.file()?;
        let runs = self.plugin.engine.latest(&file.id)?;
        let newest = runs
            .first()
            .ok_or_else(|| No::new("It has not run yet", "Send run"))?;
        self.plugin.find_run(newest.id)
    }
}

/// Finds a card by its id, or by its name if only one card has it.
fn find<'a>(workflow: &'a Workflow, name: &str) -> Result<&'a Card, No> {
    if name.is_empty() {
        return Err(No::new("Name a card", "Send cards to list them"));
    }
    if let Some(card) = workflow.card(name) {
        return Ok(card);
    }
    let same: Vec<&Card> = workflow
        .cards
        .iter()
        .filter(|card| card.title().eq_ignore_ascii_case(name))
        .collect();
    match same[..] {
        [card] => Ok(card),
        [] => Err(No::new(
            format!("There is no card called {name}"),
            "Send cards to list them",
        )),
        _ => {
            let ids: Vec<_> = same.iter().map(|card| card.id.as_str()).collect();
            let hint = format!("Use an id: {}", ids.join(", "));
            Err(No::new(
                format!("{} cards are called {name}", same.len()),
                &hint,
            ))
        }
    }
}

fn brief(card: &Card) -> Value {
    json!({ "id": card.id, "type": card.kind, "name": card.title() })
}

fn full(workflow: &Workflow, id: &str) -> Value {
    let Some(card) = workflow.card(id) else {
        return Value::Null;
    };
    let mut value = json!(card);
    if let Some(map) = value.as_object_mut() {
        map.remove("to");
        map.insert("inputs".into(), workflow.before(id).map(brief).collect());
        map.insert("outputs".into(), workflow.after(card).map(brief).collect());
    }
    value
}

fn count(file: &File) -> Value {
    let cards = file
        .workflow
        .as_ref()
        .map_or(0, |workflow| workflow.cards.len());
    json!({ "workflow": file.name(), "file": file.id, "version": file.version, "cards": cards })
}

fn usage(command: &Command) -> Value {
    json!({ "use": command.usage, "does": command.does, "changes": command.changes })
}

fn help(input: &mut Input) -> Reply {
    if !input.first().is_empty() {
        let found = COMMANDS
            .iter()
            .find(|command| command.name == input.first());
        let unknown = || {
            No::new(
                format!("Unknown command {}", input.first()),
                "Send help for the list",
            )
        };
        return found.map(usage).ok_or_else(unknown);
    }
    Ok(json!({
        "commands": COMMANDS.iter().map(usage).collect::<Vec<_>>(),
        "person_only": PERSON_ONLY,
        "notes": "Name a card by its name or id. Quote text that has spaces. YAML goes on the next \
            lines. Add in=\"Name\" to work on a workflow that is not open. Your changes are saved \
            at once and marked with your name.",
    }))
}

fn state(input: &mut Input) -> Reply {
    let names = input.plugin.names()?;
    if names.is_empty() {
        return Ok(json!({ "workflow": null, "workflows": [], "run": "not running" }));
    }
    let file = input.file()?;
    let mut value = count(&file);
    value["workflows"] = names.iter().map(|one| one["name"].clone()).collect();
    value["turned_on"] = input.plugin.engine.turned_on(&file.id)?.is_some().into();
    match &file.workflow {
        Ok(workflow) => {
            value["description"] = workflow.description.clone().into();
            value["suggestions"] = look(workflow).suggestions.len().into();
            value["obstacles"] = input.plugin.engine.obstacles(workflow).len().into();
        }
        Err(mistake) => value["mistake"] = mistake.to_string().into(),
    }
    let newest = input.plugin.engine.latest(&file.id)?.into_iter().next();
    value["run"] = newest.map_or(json!("not running"), |run| json!(run.state));
    Ok(value)
}

fn workflows(input: &mut Input) -> Reply {
    Ok(json!({ "workflows": input.plugin.names()? }))
}

fn open(input: &mut Input) -> Reply {
    let file = input.plugin.files.find(input.first())?;
    input.remember(&file.id);
    input.plugin.events.push("show", json!({ "file": file.id }));
    Ok(count(&file))
}

fn card_types(input: &mut Input) -> Reply {
    let missing = input.plugin.engine.missing();
    let types: Vec<Value> = (TYPES.iter())
        .map(|card| {
            let names: Vec<_> = card.settings.iter().map(|setting| setting.name).collect();
            json!({ "type": card.name, "kind": card.kind, "does": card.about, "settings": names,
                "changes_server": card.changes, "missing": missing(card) })
        })
        .collect();
    let works = CONTROLS.iter().filter(|control| control.works);
    let controls: Vec<Value> = works
        .map(|c| json!({ "name": c.name, "does": c.about, "setting": c.setting.map(|s| s.name) }))
        .collect();
    Ok(json!({ "types": types, "controls": controls, "directions": DIRECTIONS }))
}

fn cards(input: &mut Input) -> Reply {
    let part = input.take("find").unwrap_or_default().to_lowercase();
    let workflow = input.file()?.workflow?;
    let order = Order::new(&workflow);
    let areas = workflow.cards.iter().filter(|card| card.is(Kind::Area));
    let all = order
        .ids
        .iter()
        .filter_map(|id| workflow.card(id))
        .chain(areas);
    let fits = |card: &&Card| {
        format!("{} {}", card.title(), card.card_type().label)
            .to_lowercase()
            .contains(&part)
    };
    let list = all.filter(fits).map(|card| {
        let mut value = brief(card);
        value["to"] = json!(card.to);
        value
    });
    Ok(json!({ "cards": list.collect::<Vec<_>>() }))
}

fn get(input: &mut Input) -> Reply {
    let workflow = input.file()?.workflow?;
    let id = &find(&workflow, input.first())?.id;
    Ok(json!({ "card": full(&workflow, id) }))
}

fn select(input: &mut Input) -> Reply {
    let file = input.file()?;
    let workflow = file.workflow?;
    let card = find(&workflow, input.first())?;
    input
        .plugin
        .events
        .push("show", json!({ "file": file.id, "card": card.id }));
    Ok(json!({ "selected": card.title() }))
}

fn check(input: &mut Input) -> Reply {
    let workflow = input.file()?.workflow?;
    let mut value = json!(look(&workflow));
    value["obstacles"] = json!(input.plugin.engine.obstacles(&workflow));
    Ok(value)
}

fn yaml(input: &mut Input) -> Reply {
    let file = input.file()?;
    let mut value = count(&file);
    value["yaml"] = file.text.into();
    Ok(value)
}

fn describe(run: &Run) -> Value {
    let (done, steps) = run.progress();
    let names = |state: StepState| -> Vec<&str> {
        let cards = run.workflow.cards.iter();
        let same = cards.filter(|card| run.steps.get(&card.id).is_some_and(|s| s.state == state));
        same.map(|card| card.title()).collect()
    };
    let failed = run
        .steps
        .iter()
        .filter(|(_, step)| step.state == StepState::Failed);
    let failed: Map<String, Value> = failed
        .map(|(id, step)| (id.clone(), step.problem.clone().into()))
        .collect();
    json!({
        "run": run.id, "state": run.state, "started_by": run.by, "done": done, "steps": steps,
        "running": names(StepState::Running), "failed": failed,
        "waiting_on": run.waits_for().map(|card| json!({ "card": card.title(), "person": card.who })),
    })
}

fn status(input: &mut Input) -> Reply {
    Ok(describe(&input.newest_run()?))
}

fn log(input: &mut Input) -> Reply {
    let run = input.newest_run()?;
    Ok(json!({ "run": run.id, "log": run.log }))
}

fn result(input: &mut Input) -> Reply {
    let run = input.newest_run()?;
    let card = find(&run.workflow, input.first())?;
    let step = run.steps.get(&card.id);
    let step =
        step.ok_or_else(|| No::new("This card gives nothing", "Name a step or a data card"))?;
    Ok(
        json!({ "card": card.title(), "state": step.state, "result": step.result, "problem": step.problem }),
    )
}

/// Puts the named values into a card. The names are those of the YAML, and of its settings.
fn put(input: &mut Input, card: &mut Card) -> Result<(), No> {
    let mut values = json!(card);
    let Some(map) = values.as_object_mut() else {
        return Ok(());
    };
    for (name, value) in std::mem::take(&mut input.named) {
        let clear = value == "none";
        let list = || {
            let parts = value
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty());
            json!(parts.collect::<Vec<_>>())
        };
        match name.as_str() {
            "id" | "type" | "to" | "at" | "size" | "settings" | "edited_by" | "text" => {
                let hint = "Set name, description, who, direction, controls, model, runs_on, or a setting that card-types lists";
                return Err(No::new(format!("{name} cannot be set"), hint));
            }
            name if CARD_KEYS.contains(&name) && clear => drop(map.remove(name)),
            "controls" => drop(map.insert(name, list())),
            _ if CARD_KEYS.contains(&name.as_str()) => drop(map.insert(name, value.into())),
            _ => {
                let settings = map.entry("settings").or_insert(json!({}));
                let is_list = matches!(name.as_str(), "options" | "days");
                settings[name.as_str()] = match clear {
                    true => Value::Null,
                    false if is_list => list(),
                    false => value.into(),
                };
            }
        }
    }
    // The check of the whole workflow comes later. This one names what is wrong with the card
    let alone = json!({ "name": "x", "cards": [Value::Object(map.clone())] });
    let mut alone = alone;
    let to = alone["cards"][0]
        .as_object_mut()
        .and_then(|card| card.remove("to"));
    let mut made = from_json(&alone)?.cards.remove(0);
    made.to = to
        .and_then(|to| serde_json::from_value(to).ok())
        .unwrap_or_default();
    *card = made;
    Ok(())
}

fn add(input: &mut Input) -> Reply {
    let kind = input.first().to_string();
    if card_type(&kind).is_none() {
        return Err(No::new(
            format!("There is no card type {kind}"),
            "Send card-types to see them",
        ));
    }
    let (after, output) = (input.take("after"), input.take("output"));
    let target = input.take("in");
    let ((id, data), file) = {
        input.named.extend(target.map(|name| ("in".into(), name)));
        input.change(|input, made| {
            let from = after.map(|name| find(made, &name).cloned()).transpose()?;
            let mut card = new_card(made, &kind);
            let title = card.name.clone();
            put(input, &mut card)?;
            if card.name != title {
                let taken = made.cards.iter().map(|card| card.id.clone()).collect();
                card.id = crate::workflow::new_id(&card.name, &taken);
            }
            if output.is_some() && !card.is_step() {
                return Err(No::new("Only steps have an output", "Leave output out"));
            }
            let [w, h] = place::size(made, &card);
            let places = made
                .cards
                .iter()
                .filter_map(|card| Some((card.at?, place::size(made, card))));
            let beside = match &from {
                Some(from) => from.at.map(|at| (at, place::size(made, from))),
                None => places.max_by_key(|([x, _], _)| *x),
            };
            let ([x, y], [width, _]) = beside.unwrap_or(([-70, 0], [0, 0]));
            // Room for the data card below it
            let h = if output.is_some() { h + 110 } else { h };
            card.at = Some(place::free(
                made,
                Area {
                    x: x + width + 70,
                    y,
                    w,
                    h,
                },
            ));
            let id = card.id.clone();
            made.cards.push(card);
            if let Some(from) = from.and_then(|from| made.card_mut(&from.id)) {
                from.to.push(id.clone());
            }
            let mut data = None;
            if let Some(output) = &output {
                if card_type(output).is_none_or(|card| card.kind != Kind::Data) {
                    let hint = "Use a data type, such as text, log or report";
                    return Err(No::new(format!("output cannot be {output}"), hint));
                }
                let card = new_card(made, output);
                data = Some(card.id.clone());
                if let Some(step) = made.card_mut(&id) {
                    step.to.push(card.id.clone());
                }
                made.cards.push(card);
                place::fill(made);
            }
            Ok((id, data))
        })?
    };
    let workflow = file.workflow?;
    Ok(json!({ "added": full(&workflow, &id), "output": data, "version": file.version }))
}

fn set(input: &mut Input) -> Reply {
    let name = input.first().to_string();
    let target = input.take("in");
    if input.named.is_empty() {
        let hint = "For example: set \"Find the cause\" model=\"Opus 5.6\"";
        return Err(No::new("Nothing to change", hint));
    }
    input.named.extend(target.map(|name| ("in".into(), name)));
    let (id, file) = input.change(|input, made| {
        let mut card = find(made, &name)?.clone();
        put(input, &mut card)?;
        let id = card.id.clone();
        if let Some(old) = made.card_mut(&id) {
            *old = card;
        }
        Ok(id)
    })?;
    Ok(json!({ "card": full(&file.workflow?, &id), "version": file.version }))
}

/// The two cards of `connect` and `disconnect`.
fn ends(input: &mut Input, made: &Workflow) -> Result<(String, String), No> {
    let to = input.take("to").unwrap_or_default();
    Ok((
        find(made, input.first())?.id.clone(),
        find(made, &to)?.id.clone(),
    ))
}

fn connect(input: &mut Input) -> Reply {
    let ((from, to), file) = input.change(|input, made| {
        let (from, to) = ends(input, made)?;
        match made.card_mut(&from) {
            Some(card) if !card.to.contains(&to) => card.to.push(to.clone()),
            _ => {
                return Err(No::new(
                    "Those two are already connected",
                    "Send get to see its lines",
                ));
            }
        }
        Ok((from, to))
    })?;
    Ok(json!({ "from": from, "to": to, "version": file.version }))
}

fn disconnect(input: &mut Input) -> Reply {
    let ((from, to), file) = input.change(|input, made| {
        let (from, to) = ends(input, made)?;
        let card = made.card_mut(&from).filter(|card| card.to.contains(&to));
        let card = card.ok_or_else(|| {
            No::new(
                "There is no line between those two",
                "Send get to see its lines",
            )
        })?;
        card.to.retain(|other| *other != to);
        Ok((from, to))
    })?;
    Ok(json!({ "removed": [from, to], "version": file.version }))
}

fn delete(input: &mut Input) -> Reply {
    let (name, file) = input.change(|input, made| {
        let card = find(made, input.first())?.clone();
        made.cards.retain(|other| other.id != card.id);
        for other in &mut made.cards {
            other.to.retain(|to| *to != card.id);
        }
        Ok(card.name)
    })?;
    let mut value = count(&file);
    value["deleted"] = name.into();
    Ok(value)
}

fn fix(input: &mut Input) -> Reply {
    let (ids, file) = input.change(|input, made| apply_fix(made, input.first()))?;
    let workflow = file.workflow?;
    let cards: Vec<_> = ids
        .iter()
        .filter_map(|id| workflow.card(id))
        .map(brief)
        .collect();
    let left = look(&workflow).suggestions.len();
    Ok(json!({ "changed": cards, "suggestions_left": left, "version": file.version }))
}

fn tidy(input: &mut Input) -> Reply {
    let ((), file) = input.change(|_, made| {
        place::tidy(made);
        Ok(())
    })?;
    Ok(count(&file))
}

fn body<'a>(input: &Input<'a>) -> Result<&'a str, No> {
    match input.body.trim().is_empty() {
        true => Err(No::new(
            "The YAML goes on the lines after the command",
            "Send yaml to see the form",
        )),
        false => Ok(input.body),
    }
}

fn with_checks(input: &mut Input, file: &File) -> Reply {
    let mut value = count(file);
    if let Ok(workflow) = &file.workflow {
        value["suggestions"] = json!(look(workflow).suggestions);
        value["obstacles"] = json!(input.plugin.engine.obstacles(workflow));
    }
    Ok(value)
}

fn apply(input: &mut Input) -> Reply {
    let text = body(input)?;
    let file = input.file()?;
    input.nothing_else()?;
    let mut made = parse(text)?;
    // A file with a mistake can be replaced too
    let before = file.workflow.clone().unwrap_or_default();
    for card in &mut made.cards {
        if let Some(old) = before.card(&card.id) {
            card.at = card.at.or(old.at);
            // Nobody can take off a mark by leaving it out
            card.edited_by = old.edited_by.clone();
        }
    }
    input.mark(&before, &mut made);
    let saved = input.save(&file, &rewrite(Some(text), &made)?)?;
    with_checks(input, &saved)
}

fn build(input: &mut Input) -> Reply {
    let text = body(input)?;
    input.nothing_else()?;
    let mut made = parse(text)?;
    input.mark(&Workflow::default(), &mut made);
    let file = input.plugin.files.create(&rewrite(Some(text), &made)?)?;
    input.remember(&file.id);
    input.plugin.changed(&file);
    with_checks(input, &file)
}

fn new(input: &mut Input) -> Reply {
    let name = input.first().trim().to_string();
    input.nothing_else()?;
    if name.is_empty() {
        let hint = "For example: new \"Nightly clean-up\"";
        return Err(No::new("Give it a name", hint));
    }
    let made = Workflow {
        name,
        ..Workflow::default()
    };
    let file = input.plugin.files.create(&rewrite(None, &made)?)?;
    input.remember(&file.id);
    input.plugin.changed(&file);
    Ok(count(&file))
}

fn undo(input: &mut Input) -> Reply {
    let file = input.file()?;
    input.nothing_else()?;
    let mut undo = input.plugin.undo.lock().unwrap();
    let last = undo.iter().rposition(|change| change.file == file.id);
    let last = last.filter(|&at| undo[at].after == file.version);
    let Some(at) = last else {
        return Err(No::new(
            "The last change was not made by an agent",
            "Ask the person to undo it",
        ));
    };
    let saved = input
        .plugin
        .files
        .save(&file.id, &file.version, &undo[at].before)?;
    undo.remove(at);
    drop(undo);
    input.plugin.changed(&saved);
    Ok(count(&saved))
}

fn start(input: &mut Input) -> Reply {
    let file = input.file()?;
    input.nothing_else()?;
    let workflow = file.workflow?;
    if !input.caller.is_person() {
        let changes = workflow.cards.iter().find(|card| card.changes_server());
        let edited = workflow
            .cards
            .iter()
            .find(|card| !card.edited_by.is_empty());
        let why = match (changes, edited) {
            (Some(card), _) => format!("{} changes the server", card.title()),
            (_, Some(card)) => format!("{} was changed by {}", card.title(), card.edited_by),
            _ => String::new(),
        };
        if !why.is_empty() {
            let hint = format!("Ask {} to look at it and press Run", input.caller.user);
            return Err(No::new(
                format!("{why}, so a person has to start it"),
                &hint,
            ));
        }
    }
    let run = input
        .plugin
        .engine
        .start(&file.id, workflow, &input.caller.by.name)?;
    Ok(describe(&input.plugin.find_run(run)?))
}

fn stop(input: &mut Input) -> Reply {
    let run = input.newest_run()?.id;
    input.nothing_else()?;
    input.plugin.engine.stop(run, &input.caller.by.name)?;
    Ok(describe(&input.plugin.find_run(run)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::requests::tests::{Bench, bench, caller};
    use plugin_kit::{Kind as Who, Program, to_json};

    fn send(b: &Bench, who: Who, text: &str) -> Value {
        let name = if who == Who::Agent { "Ops" } else { "alex" };
        let word = text.split([' ', ',', '\n']).next().unwrap();
        let changes = COMMANDS
            .iter()
            .any(|command| command.name == word && command.changes);
        let request = match changes {
            true => json!({ "do": "command", "id": word, "text": text }),
            false => json!({ "command": { "text": text } }),
        };
        to_json(b.plugin.answer(&caller(who, name), request))
    }

    /// An agent's command that works.
    fn ok(b: &Bench, text: &str) -> Value {
        let answer = send(b, Who::Agent, text);
        assert_eq!(answer["ok"], true, "{text}: {answer}");
        answer
    }

    /// An agent's command that is refused, as the words of the refusal.
    fn no(b: &Bench, text: &str) -> String {
        let answer = send(b, Who::Agent, text);
        assert_eq!(answer["ok"], false, "{text}: {answer}");
        answer["error"].as_str().unwrap().into()
    }

    const READS: &str = "name: Look\ncards:\n  - {id: a, type: ask, name: Ask}\n";

    fn ready() -> Bench {
        let b = bench();
        assert_eq!(b.ask(json!({ "do": "create", "text": READS }))["ok"], true);
        b
    }

    #[test]
    fn words_and_quotes() {
        let (words, named) = split(r#"set "Find it" name="a \"b\"\nc" x=1 a=b=c 5=6 "#).unwrap();
        assert_eq!(words, ["set", "Find it", "5=6"]);
        let named: Vec<_> = named
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(named, [("a", "b=c"), ("name", "a \"b\"\nc"), ("x", "1")]);
        assert!(split("a \"b").is_err());
        assert_eq!(split("  ").unwrap().0.len(), 0);
    }

    #[test]
    fn a_backslash_only_means_something_in_quotes() {
        assert_eq!(split(r"a C:\temp").unwrap().0, ["a", r"C:\temp"]);
    }

    #[test]
    fn moving_a_card_is_not_editing_it() {
        let b = ready();
        ok(&b, "tidy");
        assert_eq!(ok(&b, "get Ask")["card"]["edited_by"], json!(null));
        let group = |size: u64| {
            format!(
                "name: Look\ncards:\n  - {{id: g, type: group, name: G, at: [9, 9], size: [{size}, 300]}}\n"
            )
        };
        send(&b, Who::Person, &format!("apply in=Look\n{}", group(400)));
        ok(&b, &format!("apply\n{}", group(500)));
        assert!(ok(&b, "yaml")["yaml"].as_str().unwrap().contains("500"));
        assert_eq!(ok(&b, "get G")["card"]["edited_by"], json!(null));
    }

    #[test]
    fn several_controls_and_words_are_kept_apart() {
        let b = ready();
        let set = ok(&b, "set Ask controls=\"Time limit, Keep a record\"");
        assert_eq!(
            set["card"]["controls"],
            json!(["Time limit", "Keep a record"])
        );
        assert!(no(&b, "add ask twice").contains("Twice"));
    }

    #[test]
    fn a_failed_step_says_why() {
        let b = ready();
        ok(&b, "add check name=Look address=\"http://localhost\"");
        let run = send(&b, Who::Person, "run in=Look")["run"].clone();
        b.wait(&run, "needs_you");
        let mut status = json!(null);
        for _ in 0..400 {
            status = ok(&b, "status");
            if status["running"] == json!([]) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(status["failed"], json!({ "look": "no answer" }));
        assert_eq!(status["running"], json!([]));
    }

    #[test]
    fn help_lists_every_command() {
        let b = bench();
        let help = ok(&b, "help");
        assert_eq!(help["commands"].as_array().unwrap().len(), COMMANDS.len());
        assert_eq!(ok(&b, "help add")["changes"], true);
        assert!(no(&b, "help fly").contains("fly") && no(&b, "fly").contains("fly"));
        assert_eq!(no(&b, "approve Ask"), "Only a person can answer a step.");
        assert_eq!(ok(&b, "state")["workflow"], json!(null));
        assert!(no(&b, "cards").contains("no workflow yet"));
    }

    #[test]
    fn the_action_log_gets_every_change() {
        let b = ready();
        let agent = caller(Who::Agent, "Ops");
        let quiet = b
            .plugin
            .answer(&agent, json!({ "command": { "text": "tidy" } }));
        assert_eq!(quiet.unwrap_err().error, "Tidy changes something.");
        let lie = json!({ "do": "command", "id": "help", "text": "tidy" });
        assert_eq!(
            b.plugin.answer(&agent, lie).unwrap_err().hint.unwrap(),
            "Use tidy."
        );
    }

    #[test]
    fn an_agent_builds_a_workflow() {
        let b = ready();
        let added = ok(
            &b,
            "add logs name=\"Read the log\" after=Ask output=log runs_on=web lines=50",
        );
        assert_eq!(added["added"]["id"], "read-the-log");
        assert_eq!(added["added"]["settings"]["lines"], 50);
        assert_eq!(added["added"]["inputs"][0]["id"], "a");
        assert_eq!(added["output"], "log-lines");
        assert_eq!(added["added"]["edited_by"], "Ops");
        ok(&b, "add choose options=\"one, two\"");
        let set = ok(
            &b,
            "set Pick an option who=sam controls=\"Time limit\" minutes=5",
        );
        assert_eq!(
            set["card"]["settings"],
            json!({ "minutes": 5, "options": ["one", "two"] })
        );
        assert_eq!(
            ok(&b, "set pick-an-option who=none")["card"]["who"],
            json!(null)
        );
        assert_eq!(
            ok(&b, "set pick-an-option minutes=none")["card"]["settings"]["minutes"],
            json!(null)
        );
        ok(&b, "connect \"Log lines\" to=\"Pick an option\"");
        assert!(no(&b, "connect \"Log lines\" to=\"Pick an option\"").contains("already"));
        let list = ok(&b, "cards");
        let names: Vec<_> = list["cards"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].clone())
            .collect();
        assert_eq!(names, ["a", "read-the-log", "log-lines", "pick-an-option"]);
        assert_eq!(
            ok(&b, "cards find=pick")["cards"].as_array().unwrap().len(),
            1
        );
        ok(&b, "disconnect \"Log lines\" to=pick-an-option");
        assert!(no(&b, "disconnect \"Log lines\" to=pick-an-option").contains("no line"));
        assert_eq!(ok(&b, "delete \"Pick an option\"")["cards"], 3);
        assert_eq!(ok(&b, "undo")["cards"], 4);
        ok(&b, "tidy");
        assert_eq!(
            ok(&b, "get Ask")["card"]["edited_by"],
            "Ops",
            "it got a new line"
        );
        assert!(
            ok(&b, "yaml")["yaml"]
                .as_str()
                .unwrap()
                .contains("edited_by: Ops")
        );
        assert!(ok(&b, "check")["loose_ends"].is_array());
        assert_eq!(ok(&b, "state")["workflow"], "Look");
        assert!(ok(&b, "card-types")["types"].as_array().unwrap().len() > 30);
    }

    #[test]
    fn mistakes_change_nothing() {
        let b = ready();
        let before = b.plugin.files.read("look").unwrap();
        for (text, says) in [
            ("add magic", "no card type magic"),
            ("add logs colour=red", "\"colour\" is not a setting here"),
            ("add logs lines=many", "whole number"),
            ("add logs after=Nothing", "no card called Nothing"),
            ("add logs output=approve", "Output cannot be approve"),
            ("add text output=text", "Only steps have an output"),
            ("set Ask", "Nothing to change"),
            ("set Ask id=b", "Id cannot be set"),
            ("set Ask model=X", "Only AI steps"),
            ("set who=x", "Name a card"),
            ("connect Ask to=Ask", "connect to itself"),
            ("connect Ask", "Name a card"),
            ("delete Ask now=yes", "Now does not belong here"),
            ("fix budget", "no suggestion called budget"),
            ("cards colour=red", "Cards does not take colour"),
            ("apply", "on the lines after the command"),
            ("apply\nname: A\ncards: 5", "Line 2"),
            ("undo", "not made by an agent"),
            ("status", "has not run yet"),
            ("yaml in=Other", "no such workflow"),
        ] {
            let error = no(&b, text);
            assert!(error.contains(says), "{text}: {error}");
        }
        assert_eq!(b.plugin.files.read("look").unwrap(), before);
    }

    #[test]
    fn whole_files_and_several_of_them() {
        let b = ready();
        let two = ok(
            &b,
            "build\nname: Two\ncards:\n  - {type: summary, name: Sum}\n",
        );
        assert_eq!((&two["file"], &two["cards"]), (&json!("two"), &json!(1)));
        assert_eq!(two["suggestions"][0]["fix"], "budget");
        assert_eq!(
            ok(&b, "fix budget")["changed"][0]["id"],
            "sum",
            "the new one is open now"
        );
        assert_eq!(ok(&b, "get Ask in=Look")["card"]["name"], "Ask");
        assert!(
            send(&b, Who::Person, "cards")["error"]
                .as_str()
                .unwrap()
                .contains("Say which")
        );
        assert_eq!(
            ok(&b, "workflows")["workflows"].as_array().unwrap().len(),
            2
        );
        ok(&b, "open Look");
        let show = b.events().pop().unwrap();
        assert_eq!(
            (show.kind.as_str(), &show.data),
            ("show", &json!({ "file": "look" }))
        );
        assert_eq!(ok(&b, "select Ask")["selected"], "Ask");
        assert_eq!(ok(&b, "new Third one")["file"], "third-one");
        assert_eq!(no(&b, "new"), "Give it a name.");
        ok(&b, "open Look");
        // Only what is different gets a mark, and leaving out a mark does not take it off
        ok(
            &b,
            "apply\nname: Look\ncards:\n  - {id: a, type: ask, name: Ask}\n  - {id: b, type: ask, name: B}\n",
        );
        assert_eq!(ok(&b, "get a")["card"]["edited_by"], json!(null));
        assert_eq!(ok(&b, "get b")["card"]["edited_by"], "Ops");
        ok(
            &b,
            "apply\nname: Look\ncards:\n  - {id: b, type: ask, name: B}\n",
        );
        assert_eq!(ok(&b, "get b")["card"]["edited_by"], "Ops");
        // The page says which one is open there
        let asked = json!({ "command": { "text": "cards", "open": "two" } });
        let answer = b.plugin.answer(&caller(Who::Agent, "Ops"), asked).unwrap();
        assert_eq!(answer["cards"][0]["name"], "Sum");
    }

    #[test]
    fn only_a_person_starts_what_an_agent_changed() {
        let b = ready();
        let run = ok(&b, "run")["run"].clone();
        b.wait(&run, "needs_you");
        let status = ok(&b, "status");
        assert_eq!(
            (&status["started_by"], &status["waiting_on"]["card"]),
            (&json!("Ops"), &json!("Ask"))
        );
        assert_eq!(ok(&b, "stop")["state"], "stopped");
        assert!(ok(&b, "log")["log"].as_array().unwrap().len() >= 3);
        assert_eq!(ok(&b, "result Ask")["state"], "stopped");

        ok(&b, "set Ask description=x");
        assert_eq!(
            no(&b, "run"),
            "Ask was changed by Ops, so a person has to start it."
        );
        let started = send(&b, Who::Person, "run");
        assert_eq!(started["started_by"], "alex");
        send(&b, Who::Person, "stop");
        // A person's own change takes the mark off
        send(&b, Who::Person, "set Ask description=y");
        ok(&b, "run");
        ok(&b, "stop");
        assert!(no(&b, "undo").contains("not made by an agent"));
        send(&b, Who::Person, "add command command=ls");
        assert!(no(&b, "run").contains("changes the server"));
    }
}
