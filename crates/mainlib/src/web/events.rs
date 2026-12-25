//! The live event stream. Each open page has one connection. It gets every reading, and the
//! state of the sources and notices whenever that changes.

use std::{collections::HashMap, sync::Arc, time::Duration};

use axum::{
    extract::{
        Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::HeaderMap,
    response::Response,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::broadcast::error::RecvError;

use super::{ApiError, App};
use crate::{defaults, hub::Line, now, sessions::Session, sources::METRICS};

#[derive(Deserialize)]
pub struct Wanted {
    /// Time of the last reading the page has, after a dropped connection.
    #[serde(default)]
    since: u64,
}

pub async fn connect(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(wanted): Query<Wanted>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let (token, session) = app.session(&headers, false)?;
    Ok(upgrade
        .max_message_size(1024)
        .on_upgrade(move |socket| async move {
            // An error means that the page went away.
            let _ = serve(&app, &token, &session, wanted.since, socket).await;
        }))
}

fn event(topic: &str, kind: &str, seq: u64, data: Value) -> Message {
    let text = json!({ "topic": topic, "type": kind, "seq": seq, "data": data });
    Message::text(text.to_string())
}

fn rounded(value: Option<f64>) -> Value {
    value.map_or(Value::Null, |v| json!((v * 100.0).round() / 100.0))
}

fn reading(line: &Line) -> Message {
    let values: Map<_, _> = METRICS
        .iter()
        .zip(line.values)
        .map(|(name, value)| (name.to_string(), rounded(value)))
        .collect();
    event("metrics", "reading", line.at, json!({ "values": values }))
}

/// Many readings at once, as one list for each metric. `again` tells the page to forget the
/// readings it has.
fn readings(lines: &[Line], again: bool) -> Message {
    let columns: HashMap<_, Vec<_>> = METRICS
        .iter()
        .enumerate()
        .map(|(i, name)| (*name, lines.iter().map(|l| rounded(l.values[i])).collect()))
        .collect();
    let at: Vec<_> = lines.iter().map(|l| l.at).collect();
    let last = at.last().copied().unwrap_or(0);
    event(
        "metrics",
        "readings",
        last,
        json!({ "at": at, "values": columns, "again": again }),
    )
}

async fn send(socket: &mut WebSocket, message: Message) -> Result<(), ()> {
    match tokio::time::timeout(defaults::SEND_TIMEOUT, socket.send(message)).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(()),
    }
}

/// The notices, and the sources that differ from what this page has. Nothing if all is the same.
fn changes(sent: &mut Map<String, Value>, mut new: Value) -> Option<Value> {
    let first = sent.is_empty();
    let mut differs = first || sent.get("") != Some(&new["notices"]);
    sent.insert(String::new(), new["notices"].clone());
    if let Some(sources) = new["sources"].as_object_mut() {
        sources.retain(|name, source| {
            let old = sent.insert(name.clone(), source.clone());
            old.as_ref() != Some(source)
        });
        differs |= !sources.is_empty();
    }
    differs.then_some(new)
}

async fn serve(
    app: &App,
    token: &str,
    session: &Session,
    since: u64,
    mut socket: WebSocket,
) -> Result<(), ()> {
    // Subscribe first, so nothing falls between the catch-up and the first live reading.
    let mut updates = app.hub.subscribe();
    let mut news = app.hub.news();
    let mut desk_news = app.desk.news();
    let mut desk = Value::Null;
    let mut alert_news = app.alerts.news();
    let mut alerts = Value::Null;
    let mut live_news = app.lives.news();
    let mut lives = super::live::Known::new();
    let (missed, again) = app.hub.catch_up(since);
    let mut last = missed.last().map_or(since, |line| line.at);
    let mut state = Map::new();
    send(&mut socket, readings(&missed, again)).await?;
    loop {
        let time = now();
        if app
            .sessions
            .check(token, time, &app.config.current(), false)
            .is_none()
        {
            send(&mut socket, event("session", "ended", time, Value::Null)).await?;
            return Err(());
        }
        let new = json!({ "sources": app.hub.states(time), "notices": app.notices() });
        if let Some(news) = changes(&mut state, new) {
            send(&mut socket, event("metrics", "state", time, news)).await?;
        }
        let new = app.desk.view(session.uid);
        if new != desk {
            send(&mut socket, event("desk", "all", time, new.clone())).await?;
            desk = new;
        }
        let new = app.alerts.view(&session.user);
        if new != alerts {
            send(&mut socket, event("alerts", "all", time, new.clone())).await?;
            alerts = new;
        }
        if let Some(changed) = app.lives.changes(&session.user, &mut lives) {
            send(&mut socket, event("live", "some", time, changed)).await?;
        }
        tokio::select! {
            update = updates.recv() => match update {
                Ok(line) if line.at > last => {
                    last = line.at;
                    send(&mut socket, reading(&line)).await?;
                }
                // Already sent, or the clock was set back, or this page missed some.
                Ok(_) | Err(RecvError::Lagged(_)) => {
                    let (missed, again) = app.hub.catch_up(last);
                    if let Some(newest) = missed.last() {
                        last = newest.at;
                        send(&mut socket, readings(&missed, again)).await?;
                    }
                }
                Err(RecvError::Closed) => return Err(()),
            },
            // The next round sends it. The hub lives as long as this program.
            _ = news.changed() => {}
            _ = desk_news.changed() => {}
            _ = alert_news.changed() => {}
            _ = live_news.changed() => {}
            // The page only sends closing and keep-alive messages.
            message = socket.recv() => match message {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return Err(()),
                Some(Ok(_)) => tokio::time::sleep(Duration::from_millis(100)).await,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::Values;

    fn text(message: Message) -> Value {
        serde_json::from_str(message.to_text().unwrap()).unwrap()
    }

    #[test]
    fn only_sources_that_changed_are_sent() {
        let state = |a: u64, b: u64, notices: Value| json!({ "sources": { "a": a, "b": b }, "notices": notices });
        let mut sent = Map::new();
        let first = state(1, 1, json!([]));
        assert_eq!(changes(&mut sent, first.clone()), Some(first.clone()));
        assert_eq!(changes(&mut sent, first), None);
        let news = changes(&mut sent, state(1, 2, json!([])));
        assert_eq!(news, Some(json!({ "sources": { "b": 2 }, "notices": [] })));
        let news = changes(&mut sent, state(1, 2, json!(["x"])));
        assert_eq!(news, Some(json!({ "sources": {}, "notices": ["x"] })));
    }

    #[test]
    fn events_have_a_topic_type_and_number() {
        let mut values = Values::default();
        values[0] = Some(12.3456);
        let line = Line { at: 7, values };
        let one = text(reading(&line));
        assert_eq!(one["topic"], "metrics");
        assert_eq!(one["type"], "reading");
        assert_eq!(one["seq"], 7);
        assert_eq!(one["data"]["values"]["cpu"], 12.35);
        assert_eq!(one["data"]["values"]["temp"], Value::Null);

        let many = text(readings(&[line, Line { at: 9, values }], true));
        assert_eq!(many["seq"], 9);
        assert_eq!(many["data"]["at"], json!([7, 9]));
        assert_eq!(many["data"]["values"]["cpu"], json!([12.35, 12.35]));
        assert_eq!(text(readings(&[], false))["seq"], 0);
        assert_eq!(many["data"]["again"], true);
    }
}
