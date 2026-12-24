//! Commands for dashboards. What an agent changes happens at once, is shown to the person, and
//! can be taken back.

use super::{
    super::desk::{Change, Choices},
    *,
};
use crate::{
    dashboards::{files::Kind, layout},
    session::Request,
};

const KIND: Kind = Kind::Dashboards;

async fn ask(app: &App, caller: &Caller, request: Request) -> Answer {
    dashboards::ask(app, caller.asker.uid, request)
        .await
        .map(|Json(answer)| answer)
}

/// The dashboards of the person, in the order of their tabs.
pub async fn list(app: &App, caller: &Caller) -> Result<Vec<Value>, ApiError> {
    let answer = ask(app, caller, Request::List {}).await?;
    Ok(answer["dashboards"].as_array().cloned().unwrap_or_default())
}

/// A dashboard by its file name, or by its name.
async fn find(app: &App, caller: &Caller, word: &str) -> Answer {
    let list = list(app, caller).await?;
    let same = |one: &&Value| one["id"] == *word || one["name"] == *word;
    let Some(found) = list.iter().find(same) else {
        return Err(
            ApiError::new(StatusCode::NOT_FOUND, "There is no such dashboard.")
                .field("dashboard")
                .hint("Send tabs to see them."),
        );
    };
    let id = text(found, "id");
    ask(app, caller, Request::Read { kind: KIND, id }).await
}

fn text(value: &Value, name: &str) -> String {
    value[name].as_str().unwrap_or_default().to_string()
}

/// The tiles in the order of the file.
fn tiles_of(layout: &Value) -> Vec<&Value> {
    match layout::LISTS
        .iter()
        .find_map(|name| layout[*name].as_array())
    {
        Some(parts) => parts.iter().flat_map(tiles_of).collect(),
        None if layout["type"].is_string() => vec![layout],
        None => Vec::new(),
    }
}

/// `open_tab` counts tabs, so it moves along when tab number `gone` is taken out.
fn keep_open(layout: &mut Value, gone: u64) {
    let Some(open) = layout["open_tab"].as_u64() else {
        return;
    };
    if open == gone {
        layout
            .as_object_mut()
            .map(|layout| layout.remove("open_tab"));
    } else if open > gone {
        layout["open_tab"] = (open - 1).into();
    }
}

/// Takes out tile number `at`, and lists that are then empty or hold a single part.
fn without(mut layout: Value, at: &mut usize) -> Option<Value> {
    let Some(name) = layout::LISTS.iter().find(|name| layout[**name].is_array()) else {
        *at = at.wrapping_sub(1);
        return (*at != usize::MAX).then_some(layout);
    };
    let parts = layout[*name].as_array().cloned().unwrap_or_default();
    let before = parts.len();
    let mut left = Vec::new();
    for (i, part) in parts.into_iter().enumerate() {
        match without(part, at) {
            Some(part) => left.push(part),
            None => keep_open(&mut layout, i as u64 + 1),
        }
    }
    if left.len() < before && left.len() < 2 {
        let mut one = left.pop()?;
        // It takes the whole place of its list.
        if let Some(settings) = one.as_object_mut() {
            settings.remove("size");
            settings.extend(
                layout
                    .get("size")
                    .map(|size| ("size".to_string(), size.clone())),
            );
        }
        return Some(one);
    }
    layout[*name] = left.into();
    Some(layout)
}

/// Puts a tile under everything else.
fn with(layout: Value, tile: Value) -> Value {
    match layout {
        Value::Null => tile,
        mut layout if layout["rows"].is_array() => {
            if let Some(rows) = layout["rows"].as_array_mut() {
                rows.push(tile);
            }
            layout
        }
        layout => json!({ "rows": [layout, tile] }),
    }
}

pub async fn answer(app: &App, caller: &Caller, line: &Line) -> Answer {
    match &*line.name {
        "tabs" => {
            let answer = ask(app, caller, Request::List {}).await?;
            Ok(
                json!({ "dashboards": answer["dashboards"], "themes": answer["themes"],
                "theme": answer["theme"]["id"] }),
            )
        }
        "tiles" => {
            let found = find(app, caller, line.word(0)).await?;
            let tiles = tiles_of(&found["layout"]).into_iter().enumerate();
            let tiles: Vec<_> = tiles
                .map(|(i, tile)| {
                    let mut tile = tile.clone();
                    tile.as_object_mut().map(|t| t.remove("from"));
                    json!({ "number": i + 1, "tile": tile })
                })
                .collect();
            Ok(json!({ "dashboard": found["id"], "tiles": tiles }))
        }
        "tile-types" => Ok(
            json!({ "types": layout::TILE_TYPES, "common": layout::COMMON,
            "metrics": crate::sources::METRICS }),
        ),
        "yaml" => {
            let found = find(app, caller, line.word(0)).await?;
            Ok(
                json!({ "dashboard": found["id"], "version": found["version"],
                "problem": found["problem"], "yaml": found["text"] }),
            )
        }
        "changes" => {
            let changes = app.desk.changes(caller.asker.uid);
            Ok(json!({ "changes": changes }))
        }
        _ => {
            if caller.agent.is_some() && app.desk.is_edited(caller.asker.uid) {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "A person is changing a dashboard right now.",
                )
                .hint("Try again in a few minutes."));
            }
            change(app, caller, line).await
        }
    }
}

async fn change(app: &App, caller: &Caller, line: &Line) -> Answer {
    let missing = |what: &str| wrong(&format!("Write {what} on the lines after.")).field("text");
    let body = &line.body;
    match &*line.name {
        "apply" => {
            if body.trim().is_empty() {
                return Err(missing("the dashboard as YAML"));
            }
            let old = find(app, caller, line.word(0)).await?;
            save(app, caller, &old, body.clone(), "changed").await
        }
        "add-tile" => {
            if body.trim().is_empty() {
                return Err(missing("the tile as YAML"));
            }
            let request = Request::Tile {
                tile: None,
                text: Some(body.clone()),
            };
            let tile = ask(app, caller, request).await?["tile"].take();
            let old = find(app, caller, line.word(0)).await?;
            let layout = with(old["layout"].clone(), tile);
            arrange(app, caller, &old, layout, "added a tile to").await
        }
        "remove-tile" => {
            let old = find(app, caller, line.word(0)).await?;
            let count = tiles_of(&old["layout"]).len();
            let number = line.word(1).parse::<usize>().ok();
            let Some(number) = number.filter(|n| (1..=count).contains(n)) else {
                let words = format!("Use a number from 1 to {count}.");
                return Err(wrong(&words)
                    .field("number")
                    .hint("Send tiles to see them."));
            };
            let layout = without(old["layout"].clone(), &mut (number - 1));
            let layout = layout.unwrap_or(Value::Null);
            arrange(app, caller, &old, layout, "removed a tile from").await
        }
        "new-dashboard" => {
            // The first look puts the usual overview there. Without it this would be the only one.
            list(app, caller).await?;
            let layout = if body.trim().is_empty() {
                Value::Null
            } else {
                // Only the layout is written, so it gets a name to be read as a dashboard.
                let indented: String = body.lines().map(|l| format!("  {l}\n")).collect();
                let text = format!("name: x\nlayout:\n{indented}");
                let request = Request::Check { kind: KIND, text };
                ask(app, caller, request).await?["layout"].take()
            };
            let request = Request::Arrange {
                text: None,
                name: line.word(0).into(),
                layout,
            };
            let text_of = ask(app, caller, request).await?;
            let request = Request::Create {
                kind: KIND,
                text: text(&text_of, "text"),
            };
            let made = ask(app, caller, request).await?;
            let after = Some(text(&made, "version"));
            tell(app, caller, &made, "made", None, after).await
        }
        "remove-dashboard" => {
            let old = find(app, caller, line.word(0)).await?;
            if list(app, caller).await?.len() < 2 {
                return Err(wrong("This is the only dashboard, so it stays."));
            }
            let id = text(&old, "id");
            ask(app, caller, Request::Delete { kind: KIND, id }).await?;
            let before = Some(text(&old, "text"));
            tell(app, caller, &old, "deleted", before, None).await
        }
        "move-tab" => {
            let moved = find(app, caller, line.word(0)).await?;
            let list = list(app, caller).await?;
            let mut ids: Vec<_> = list.iter().map(|one| text(one, "id")).collect();
            let place = line.word(1).parse::<usize>().ok();
            let Some(place) = place.filter(|n| (1..=ids.len()).contains(n)) else {
                let words = format!("Use a place from 1 to {}.", ids.len());
                return Err(wrong(&words).field("place"));
            };
            let id = text(&moved, "id");
            ids.retain(|one| *one != id);
            ids.insert(place - 1, id);
            let old = list.iter().map(|one| text(one, "id")).collect();
            let [before, after] = [old, ids.clone()].map(|tabs| Choices {
                tabs: Some(tabs),
                theme: None,
            });
            choose(app, caller.asker.uid, &after).await?;
            sign_in::log_as(app, &caller.asker, "move a tab", line.word(0)).await;
            let what = format!("moved the tab {}", text(&moved, "name"));
            let change = told(app, caller, what, [before, after]);
            Ok(json!({ "tabs": ids, "change": change }))
        }
        "theme" => {
            let new = line.words.first().cloned();
            let answer = ask(app, caller, Request::List {}).await?;
            let old = answer["theme"]["id"].as_str().map(str::to_string);
            let [before, after] = [old, new.clone()].map(|theme| Choices {
                tabs: None,
                theme: Some(theme),
            });
            choose(app, caller.asker.uid, &after).await?;
            let name = new.unwrap_or_default();
            sign_in::log_as(app, &caller.asker, "choose a theme", &name).await;
            let what = match &*name {
                "" => "chose the usual look".into(),
                name => format!("chose the theme {name}"),
            };
            let change = told(app, caller, what, [before, after]);
            Ok(json!({ "change": change }))
        }
        "undo" => undo(app, &caller.asker, line.word(0)).await,
        // A test goes through all commands, so this is never sent.
        _ => Err(wrong("This command is not built yet.")),
    }
}

async fn choose(app: &App, uid: u32, choices: &Choices) -> Answer {
    let Choices { tabs, theme } = choices.clone();
    let Json(answer) = dashboards::ask(app, uid, Request::Choose { tabs, theme }).await?;
    Ok(answer)
}

/// Shows the person what an agent chose for them, so that they can take it back.
fn told(app: &App, caller: &Caller, what: String, choices: [Choices; 2]) -> Option<String> {
    let agent = caller.name()?.into();
    Some(app.desk.changed(Change {
        id: String::new(),
        uid: caller.asker.uid,
        agent,
        dashboard: String::new(),
        name: String::new(),
        what,
        at: now(),
        undone: false,
        before: None,
        after: None,
        choices: Some(choices),
    }))
}

/// Puts a new layout into the file, and keeps its comments.
async fn arrange(app: &App, caller: &Caller, old: &Value, layout: Value, what: &str) -> Answer {
    let request = Request::Arrange {
        text: Some(text(old, "text")),
        name: text(old, "name"),
        layout,
    };
    let new = ask(app, caller, request).await?;
    save(app, caller, old, text(&new, "text"), what).await
}

async fn save(app: &App, caller: &Caller, old: &Value, new: String, what: &str) -> Answer {
    let request = Request::Save {
        kind: KIND,
        id: text(old, "id"),
        version: text(old, "version"),
        text: new,
    };
    let saved = ask(app, caller, request).await?;
    let before = Some(text(old, "text"));
    let after = Some(text(&saved, "version"));
    tell(app, caller, &saved, what, before, after).await
}

/// Writes the change to the log, and for an agent also where the person sees it.
async fn tell(
    app: &App,
    caller: &Caller,
    board: &Value,
    what: &str,
    before: Option<String>,
    after: Option<String>,
) -> Answer {
    let id = text(board, "id");
    let action = match (&before, &after) {
        (None, _) => "add a dashboard",
        (_, None) => "delete a dashboard",
        _ => "change a dashboard",
    };
    sign_in::log_as(app, &caller.asker, action, &id).await;
    let mut answer = json!({ "dashboard": id, "version": after });
    if let Some(agent) = caller.name() {
        let change = app.desk.changed(Change {
            id: String::new(),
            uid: caller.asker.uid,
            agent: agent.into(),
            dashboard: id,
            name: text(board, "name"),
            what: format!("{what} {}", text(board, "name")),
            at: now(),
            undone: false,
            before,
            after,
            choices: None,
        });
        answer["change"] = change.into();
    }
    Ok(answer)
}

/// Takes back what an agent did, unless someone changed the dashboard after that.
pub async fn undo(app: &App, asker: &Asker, id: &str) -> Answer {
    let missing = || {
        ApiError::new(StatusCode::NOT_FOUND, "There is no such change.")
            .field("id")
            .hint("Send changes to see them. They are gone after the dashboard restarts.")
    };
    let change = app.desk.change(asker.uid, id).ok_or_else(missing)?;
    if !rules::agents::may_undo(Some(&change.agent), asker.agent.as_deref()) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Another agent made this change.",
        ));
    }
    if change.undone {
        return Err(wrong("This was taken back already."));
    }
    let ask = |request| async { dashboards::ask(app, asker.uid, request).await };
    let later = |words| {
        ApiError::new(StatusCode::CONFLICT, words)
            .hint("Take back the later change first, or change it yourself.")
    };
    if let Some([before, after]) = &change.choices {
        let Json(current) = ask(Request::List {}).await?;
        let tabs = current["dashboards"].as_array().into_iter().flatten();
        let tabs = tabs.map(|one| text(one, "id")).collect();
        let current = Choices {
            tabs: after.tabs.is_some().then_some(tabs),
            theme: after
                .theme
                .is_some()
                .then(|| current["theme"]["id"].as_str().map(str::to_string)),
        };
        if current != *after {
            return Err(later("This was changed again after that."));
        }
        choose(app, asker.uid, before).await?;
        app.desk.undone(asker.uid, id);
        sign_in::log_as(app, asker, "take back a change", &change.what).await;
        return Ok(json!({ "ok": true }));
    }
    let board = change.dashboard.clone();
    match (change.before, change.after) {
        (Some(text), None) => {
            let _ = ask(Request::Create { kind: KIND, text }).await?;
        }
        (before, Some(after)) => {
            let read = Request::Read {
                kind: KIND,
                id: board.clone(),
            };
            let Json(current) = ask(read).await?;
            if current["version"] != *after {
                return Err(later("The dashboard was changed again after that."));
            }
            let request = match before {
                Some(text) => Request::Save {
                    kind: KIND,
                    id: board,
                    version: after,
                    text,
                },
                None => Request::Delete {
                    kind: KIND,
                    id: board,
                },
            };
            let _ = ask(request).await?;
        }
        (None, None) => return Err(missing()),
    }
    app.desk.undone(asker.uid, id);
    sign_in::log_as(app, asker, "take back a change", &change.dashboard).await;
    Ok(json!({ "ok": true }))
}

/// The Undo button beside a change of an agent.
pub async fn undo_button(
    State(app): State<Arc<App>>,
    connection: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, true)?;
    let asker = Asker::person(&session, &address_of(connection));
    undo(&app, &asker, &id).await.map(Json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_come_and_go() {
        let tile = |name: &str| json!({ "type": name });
        let one = with(Value::Null, tile("a"));
        assert_eq!(one, tile("a"));
        let two = with(one, tile("b"));
        assert_eq!(two, json!({ "rows": [tile("a"), tile("b")] }));
        let three = with(two, tile("c"));
        assert_eq!(three["rows"].as_array().unwrap().len(), 3);

        let layout = json!({ "rows": [
            { "columns": [tile("a"), { "tabs": [tile("b"), tile("c")], "size": 2 }], "size": 5 },
            { "type": "d", "size": 3 } ] });
        let names = |layout: &Value| -> Vec<String> {
            tiles_of(layout).iter().map(|t| text(t, "type")).collect()
        };
        assert_eq!(names(&layout), ["a", "b", "c", "d"]);
        let without = |at: usize| without(layout.clone(), &mut { at }).unwrap();
        assert_eq!(names(&without(0)), ["b", "c", "d"]);
        // What is left alone takes the place of its list, with the size of that place.
        assert_eq!(without(0)["rows"][0]["size"], 5);
        assert_eq!(without(0)["rows"][0]["tabs"].as_array().unwrap().len(), 2);
        assert_eq!(
            without(1)["rows"][0]["columns"][1],
            json!({ "type": "c", "size": 2 })
        );
        assert_eq!(names(&without(3)), ["a", "b", "c"]);
        assert!(without(3)["columns"].is_array());
        assert_eq!(super::without(tile("a"), &mut 0), None);

        let tabs = json!({ "tabs": [tile("a"), tile("b"), tile("c")], "open_tab": 2 });
        let open =
            |at: usize| super::without(tabs.clone(), &mut { at }).unwrap()["open_tab"].clone();
        assert_eq!(
            [open(0), open(1), open(2)],
            [json!(1), Value::Null, json!(2)]
        );
    }
}
