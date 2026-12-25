//! Commands that do something to the server. A person does it right away. An agent mostly asks
//! first, and its request waits until a person allows it.

use rules::agents::{Verdict, may_act};

use super::{
    super::{
        actions::{Wanted, check, offers, parse_thing, perform},
        desk::{Request, Stage},
    },
    *,
};
use crate::{
    actions::{Kind, OPS},
    sessions::random_hex,
};

pub async fn actions(app: &App, caller: &Caller, line: &Line) -> Answer {
    if line.words.is_empty() {
        let all: Vec<_> = OPS
            .iter()
            .map(|op| json!({ "op": op.name, "label": op.label, "disruptive": op.disruptive }))
            .collect();
        return Ok(json!({ "actions": all }));
    }
    let of = line.words.join(":");
    let Some((kind, name)) = parse_thing(&of) else {
        return Err(wrong("There is no such thing.").hint(
            "Use actions server, or actions and container, service, vm, timer, pool or drive with a NAME.",
        ));
    };
    let offers = offers(app, caller.asker.uid, kind, name).await?;
    Ok(json!({ "actions": offers }))
}

pub async fn act(app: &Arc<App>, caller: &Caller, line: &Line) -> Answer {
    let why = line.setting("why").unwrap_or_default();
    if why.chars().count() > 300 || why.chars().any(char::is_control) {
        return Err(wrong("why must be one line of at most 300 letters.").field("why"));
    }
    let wanted = Wanted {
        id: random_hex(16),
        op: line.word(0).into(),
        target: line.word(1).into(),
        confirm: caller.agent.is_some() || line.setting("confirm") == Some("yes"),
        password: None,
    };
    let op = check(app, &wanted)?;
    let Some(agent) = &caller.agent else {
        // The page does not wait for ever. The action goes on, and nothing runs twice.
        let answer = perform(app, &caller.asker, wanted).await;
        return answer
            .map(|mut answer| {
                if answer["done"] == false {
                    answer["text"] =
                        "This takes long and goes on. The action log shows how it ends.".into();
                }
                answer
            })
            .map_err(|mut error| match error.body["needs"].as_str() {
                Some("confirm") => error.hint("Add confirm=yes if you are sure."),
                Some("password") => {
                    error.body["hint"] =
                        "Use the button of this action, which can ask for it.".into();
                    error
                }
                _ => error,
            });
    };
    let listed = agent.may.iter().any(|name| name == op.name);
    if may_act(agent.rights.level(), listed, op.is_grave()) == Verdict::Go {
        match finish(app, caller, wanted.clone()).await {
            // Only a person can enter it, so this becomes a request after all.
            Err(error) if error.body["needs"] == "password" => {}
            other => return other,
        }
    }
    if why.trim().is_empty() {
        return Err(wrong("Say why, so that a person can decide.")
            .field("why")
            .hint("Add why=\"…\"."));
    }
    let request = app.desk.ask(Request {
        id: String::new(),
        uid: caller.asker.uid,
        agent: agent.name.clone(),
        op: op.name,
        target: wanted.target.clone(),
        why: why.into(),
        warning: actions::warning(app, op, &wanted.target),
        at: now(),
        state: Stage::Waiting,
        result: None,
    })?;
    let what = match op.kind {
        Kind::Server => op.name.to_string(),
        _ => format!("{} {}", op.name, wanted.target),
    };
    sign_in::log_as(app, &caller.asker, "ask for an action", &what).await;
    Ok(json!({ "request": request,
        "hint": format!("Nothing has happened yet. A person has to allow it. Ask again with: request {}", request.id) }))
}

/// Runs it to its end, which can take longer than one answer waits.
async fn finish(app: &Arc<App>, caller: &Caller, wanted: Wanted) -> Answer {
    loop {
        let answer = perform(app, &caller.asker, wanted.clone()).await?;
        if answer["done"] == true {
            return Ok(answer);
        }
    }
}

pub fn requests(app: &App, caller: &Caller) -> Value {
    json!({ "requests": app.desk.requests(caller.asker.uid, caller.name()) })
}

pub fn request(app: &App, caller: &Caller, id: &str) -> Answer {
    let mut all = app
        .desk
        .requests(caller.asker.uid, caller.name())
        .into_iter();
    let found = all.find(|request| request.id == id);
    let found = found.ok_or_else(|| {
        ApiError::new(StatusCode::NOT_FOUND, "There is no such request.")
            .field("id")
            .hint("Send requests to see them. They are gone after the dashboard restarts.")
    })?;
    Ok(json!({ "request": found }))
}

pub fn cancel(app: &App, caller: &Caller, id: &str) -> Answer {
    let (uid, name) = (caller.asker.uid, caller.name());
    let request = app
        .desk
        .step(uid, name, id, Stage::Waiting, Stage::Cancelled, None)?;
    Ok(json!({ "request": request }))
}
