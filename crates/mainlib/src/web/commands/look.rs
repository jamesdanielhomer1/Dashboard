//! Commands that look at the server, and those that show something to the person.

use super::*;
use crate::{hub::Health, logs::Log, sources};

/// Sources whose details are a list of things, by the word that asks for them.
const LISTS: [(&str, &str, &str); 12] = [
    ("container", "containers", ""),
    ("service", "services", "services"),
    ("vm", "vms", ""),
    ("timer", "services", "timers"),
    ("pool", "pools", ""),
    ("drive", "drives", ""),
    ("filesystem", "filesystems", "list"),
    ("launcher", "launcher", "list"),
    ("update", "updates", "packages"),
    ("process", "processes", ""),
    ("share", "shares", ""),
    ("gpu", "gpus", "cards"),
];

/// All things of a kind, or why they are not known.
fn things(app: &App, kind: &str) -> Result<Vec<Value>, ApiError> {
    let single = match kind {
        "process" | "processes" => "process",
        kind => kind.trim_end_matches('s'),
    };
    let Some((_, source, part)) = LISTS.iter().find(|(name, _, _)| *name == single) else {
        let kinds = LISTS.map(|(name, _, _)| name).join(", ");
        return Err(wrong("There is no such kind.")
            .field("kind")
            .hint(&format!("Use one of: {kinds}.")));
    };
    let mut states = app.hub.states(now());
    let Some(state) = states.remove(source) else {
        return Err(wrong("This server does not have these."));
    };
    let unknown =
        |words: &str, hint: &str| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, words).hint(hint);
    match state.health {
        Health::Error { error } => Err(unknown("They are not known right now.", &error)),
        Health::Starting => Err(unknown(
            "The first look is on its way.",
            "Try again in a moment.",
        )),
        Health::Absent => Ok(Vec::new()),
        Health::Ok => {
            let list = if part.is_empty() {
                &state.details
            } else {
                &state.details[*part]
            };
            Ok(list.as_array().cloned().unwrap_or_default())
        }
    }
}

pub fn list(app: &App, line: &Line) -> Answer {
    let kind = line.word(0);
    let things = things(app, kind)?;
    Ok(json!({ "count": things.len(), "list": things }))
}

/// `films`, or `container:films` in one word.
fn kind_and_name(line: &Line) -> (&str, &str) {
    match line.word(0).split_once(':') {
        Some(both) if line.words.len() == 1 => both,
        _ => (line.word(0), line.word(1)),
    }
}

pub async fn get(app: &App, caller: &Caller, line: &Line) -> Answer {
    let (kind, name) = kind_and_name(line);
    let things = things(app, kind)?;
    let Some(thing) = things
        .into_iter()
        .find(|one| one["name"] == name || one["path"] == name)
    else {
        let words = format!("There is no {kind} called {name:?}.");
        return Err(ApiError::new(StatusCode::NOT_FOUND, &words)
            .field("name")
            .hint(&format!("Send: list {kind}")));
    };
    let mut answer = json!({ "thing": thing });
    if kind.trim_end_matches('s') == "update" {
        // The rest is known without them.
        match updates::notes(app, name).await {
            Ok(notes) => answer["changes"] = notes,
            Err(error) => {
                answer["changes"] = Value::Null;
                answer["changes_error"] = error.body["hint"].clone();
            }
        }
    }
    if let Some((kind, name)) = actions::parse_thing(&format!("{kind}:{name}")) {
        answer["actions"] = actions::offers(app, caller.asker.uid, kind, name).await?;
    }
    Ok(answer)
}

pub fn state(app: &App, caller: &Caller) -> Answer {
    let time = now();
    let line = app.hub.lines_after(time.saturating_sub(10_000)).pop();
    let readings: serde_json::Map<_, _> = sources::METRICS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let value = line.and_then(|line| line.values[i]);
            (
                name.to_string(),
                json!(value.map(|v| (v * 100.0).round() / 100.0)),
            )
        })
        .collect();
    let states = app.hub.states(time);
    let problems: Vec<_> = states
        .iter()
        .filter_map(|(name, state)| match &state.health {
            Health::Error { error } => Some(json!({ "source": name, "error": error })),
            _ => None,
        })
        .collect();
    let asker = &caller.asker;
    let updates = states.get("updates").map(|state| &state.details);
    let updates = updates.filter(|details| !details.is_null()).map(|details| {
        let packages = details["packages"].as_array().into_iter().flatten();
        json!({ "waiting": packages.clone().count(),
            "security": packages.filter(|one| one["security"] == true).count(),
            "restart": details["restart"], "install": details["install"] })
    });
    Ok(json!({
        "server": app.system.hostname, "system": app.system, "time": time,
        "you": { "user": asker.user, "agent": caller.name(),
            "rights": caller.agent.as_ref().map(|agent| agent.rights),
            "may": caller.agent.as_ref().map(|agent| &agent.may) },
        "readings": readings, "updates": updates, "problems": problems,
        "alerts": app.alerts.view(&asker.user)["alerts"], "notices": app.notices(),
        "waiting_requests": app.desk.requests(asker.uid, caller.name()).iter()
            .filter(|r| r.state == desk::Stage::Waiting).count(),
    }))
}

pub async fn logs(app: &App, caller: &Caller, line: &Line) -> Answer {
    let of = if line.words.len() > 1 {
        line.words.join(":")
    } else {
        line.word(0).to_string()
    };
    let Some(log) = Log::parse(&of) else {
        return Err(wrong("There is no such log.")
            .hint("Use logs all, logs kernel, logs service NAME or logs container NAME."));
    };
    let most = line.number("lines", 100, defaults::LOG_LINES as u64)?;
    let lines = logs::last_lines(app, &caller.asker.user, caller.asker.uid, log).await?;
    let from = lines.len().saturating_sub(most as usize);
    Ok(json!({ "lines": lines[from..] }))
}

pub async fn history(app: &App, line: &Line) -> Answer {
    const MOST_POINTS: usize = 240;
    let hours = line.number("hours", 1, 30 * 24)?;
    let to = now() + 1;
    let points = points(app, line.word(0), to - hours * 3_600_000, to).await?;
    // Fewer points say the same, and an agent reads them faster.
    let every = points.len().div_ceil(MOST_POINTS).max(1);
    let points: Vec<_> = points
        .chunks(every)
        .map(|part| {
            let known: Vec<f64> = part.iter().filter_map(|(_, value)| *value).collect();
            let mean = known.iter().sum::<f64>() / known.len() as f64;
            (
                part[0].0,
                (!known.is_empty()).then(|| (mean * 100.0).round() / 100.0),
            )
        })
        .collect();
    Ok(json!({ "metric": line.word(0), "points": points }))
}

pub async fn audit(app: &App, caller: &Caller, line: &Line) -> Answer {
    let count = line.number("lines", 50, 500)? as u32;
    let lines = app.store.log_for(&caller.asker.user, count).await;
    let lines = lines.map_err(|error| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "The action log could not be read.",
        )
        .hint(&error)
    })?;
    Ok(json!({ "lines": lines }))
}

/// Offers the person a link. A page cannot open another one by itself, so they press it.
pub async fn open(app: &App, caller: &Caller, name: &str) -> Answer {
    let word = name.to_lowercase();
    let known = |one: &&Value| {
        one["name"]
            .as_str()
            .is_some_and(|n| n.to_lowercase() == word)
    };
    if let Some(item) = things(app, "launcher")
        .unwrap_or_default()
        .iter()
        .find(known)
    {
        let pages = item["pages"].as_array().cloned().unwrap_or_default();
        if pages.is_empty() {
            let words = format!("{name} has no web page.");
            return Err(wrong(&words).hint("One can be written in /etc/mainlib/services.yaml."));
        }
        let title = item["name"].as_str().unwrap_or(name).to_string();
        let words = format!("Open {title}?");
        app.desk.note(
            caller.asker.uid,
            caller.asker.agent.clone(),
            &words,
            Some(title),
        );
        return Ok(json!({ "offered": item["name"], "pages": pages }));
    }
    let list = boards::list(app, caller).await?;
    let board = list.iter().find(|one| known(one) || one["id"] == *word);
    let Some(board) = board else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "There is no service or dashboard with this name.",
        )
        .hint("Send: list launcher, or: tabs"));
    };
    let (id, name) = (&board["id"], &board["name"]);
    let words = format!("Open the dashboard {}?", name.as_str().unwrap_or_default());
    let open = format!("dashboard:{}", id.as_str().unwrap_or_default());
    app.desk.note(
        caller.asker.uid,
        caller.asker.agent.clone(),
        &words,
        Some(open),
    );
    Ok(json!({ "offered": name }))
}

/// Tells the person what an agent changed about their alerts.
fn tell(app: &App, caller: &Caller, text: &str) {
    if let Some(agent) = &caller.asker.agent {
        app.desk
            .note(caller.asker.uid, Some(agent.clone()), text, None);
    }
}

pub async fn acknowledge(app: &App, caller: &Caller, key: &str) -> Answer {
    let text = alerts::acknowledge(app, &caller.asker.user, key).await?;
    tell(app, caller, &format!("marked as seen: {text}"));
    Ok(json!({ "text": text }))
}

pub async fn alert_rule(app: &App, caller: &Caller, line: &Line) -> Answer {
    let on = match line.word(1) {
        "" => None,
        "on" => Some(true),
        "off" => Some(false),
        _ => return Err(wrong("Say on or off.").hint("For example: alert-rule cpu off")),
    };
    let above = match line.setting("above") {
        None => None,
        Some(text) => Some(
            text.parse()
                .map_err(|_| wrong("above must be a number.").field("above"))?,
        ),
    };
    let rule = alerts::set_rule(app, &caller.asker.user, line.word(0), on, above).await?;
    tell(app, caller, &format!("changed a rule for alerts. {rule}"));
    Ok(json!({ "rule": rule }))
}

pub async fn push(app: &App, caller: &Caller, line: &Line) -> Answer {
    let replace = match line.setting("replace") {
        None | Some("no") => false,
        Some("yes") => true,
        Some(_) => return Err(wrong("replace is yes or no.").field("replace")),
    };
    let (address, style) = (line.word(0), line.setting("style"));
    let body = line.body.as_bytes();
    live::push(app, &caller.asker.user, address, style, body, replace).await?;
    Ok(json!({ "tile": address }))
}

pub fn notify(app: &App, caller: &Caller, line: &Line) -> Answer {
    let text = line.words.join(" ");
    if text.chars().count() > 300 || text.chars().any(char::is_control) {
        return Err(wrong("Use one line of at most 300 letters."));
    }
    app.desk
        .note(caller.asker.uid, caller.asker.agent.clone(), &text, None);
    Ok(json!({}))
}
