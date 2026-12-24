//! What needs attention now. Everyone has rules of their own, and says themselves what they have
//! seen. The looking goes on while nobody has the page open.

use std::collections::BTreeMap;

use serde::Serialize;
use tokio::sync::watch;

use super::*;
use crate::{
    actions,
    hub::{Health, SourceState, Values, averages},
};

pub struct Rule {
    pub id: &'static str,
    pub name: &'static str,
    /// For a rule about a number: its unit, and the usual limit.
    pub limit: Option<(&'static str, f64)>,
}

const fn rule(id: &'static str, name: &'static str) -> Rule {
    Rule {
        id,
        name,
        limit: None,
    }
}

const fn above(id: &'static str, name: &'static str, unit: &'static str, usual: f64) -> Rule {
    Rule {
        id,
        name,
        limit: Some((unit, usual)),
    }
}

pub const RULES: [Rule; 7] = [
    above("cpu", "CPU above", "%", 90.0),
    above("temp", "CPU temperature above", "°C", 78.0),
    above("disk", "Storage used above", "%", 85.0),
    rule("containers", "Container exits with an error"),
    rule("services", "Service fails"),
    rule("storage", "Pool or drive problem"),
    rule("ups", "UPS on battery"),
];

/// What a person chose for a rule.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Choice {
    pub on: bool,
    pub above: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Alert {
    rule: String,
    text: String,
    /// critical or warning
    level: String,
    since: u64,
    acknowledged: bool,
    /// What it is about, such as `container:films`.
    thing: Option<String>,
    /// It was last found restarting, so it does not end at the first good moment.
    #[serde(skip)]
    restarting: bool,
    /// Since when it is no longer found.
    #[serde(skip)]
    fine: Option<u64>,
}

/// One person's rules and open alerts, by names that stay the same while an alert lasts.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Person {
    choices: BTreeMap<String, Choice>,
    open: BTreeMap<String, Alert>,
}

/// Something that began or ended, for the charts.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Event {
    pub at: u64,
    pub text: String,
    /// critical, warning, ok or info
    pub level: String,
}

struct Found {
    key: String,
    text: String,
    level: &'static str,
    since: Option<u64>,
    thing: Option<String>,
    restarting: bool,
}

/// What was looked at: how the names of its alerts begin, and what was found. Nothing if that
/// cannot be known now: then all of these stay as they were.
type Looked = (&'static str, Option<Vec<Found>>);

/// The server as it is now, looked at once for everyone.
struct Seen {
    /// Averages of the last half minute, so that one busy moment is no alert.
    values: Values,
    states: BTreeMap<&'static str, SourceState>,
}

impl Seen {
    fn number(&self, metric: &str) -> Option<f64> {
        self.values[METRICS.iter().position(|name| *name == metric)?]
    }

    /// Nothing while it is not known. What is not there has no things.
    fn things(&self, source: &str, list: &str) -> Option<Vec<Value>> {
        let source = self.states.get(source)?;
        match source.health {
            Health::Ok => source.details.pointer(list)?.as_array().cloned(),
            Health::Absent => Some(Vec::new()),
            Health::Starting | Health::Error { .. } => None,
        }
    }
}

/// "films ended with error 3", from "it ended with error 3".
fn sentence(name: &str, why: Option<&str>, otherwise: &str) -> String {
    match why {
        Some(why) => match why.strip_prefix("it ") {
            Some(rest) => format!("{name} {rest}"),
            None => format!("{name}: {why}"),
        },
        None => format!("{name} {otherwise}"),
    }
}

/// The things of one kind in one of these states.
fn in_state(
    seen: &Seen,
    (source, list, kind): (&str, &str, &str),
    bad: &[(&str, &'static str)],
) -> Option<Vec<Found>> {
    let things = seen.things(source, list)?;
    let found = things.iter().filter_map(|thing| {
        let (name, state) = (thing["name"].as_str()?, thing["state"].as_str()?);
        let (_, level) = bad.iter().find(|(one, _)| *one == state)?;
        let otherwise = match state {
            "errors" => "has errors".to_string(),
            "failed" => "failed".to_string(),
            state => format!("is {state}"),
        };
        Some(Found {
            key: format!("{kind}:{name}"),
            text: sentence(name, thing["why"].as_str(), &otherwise),
            level,
            since: thing["since"].as_u64(),
            thing: Some(format!("{kind}:{name}")),
            restarting: state == "restarting",
        })
    });
    Some(found.collect())
}

/// What one rule finds. Pools and drives are apart, because one can be known without the other.
fn look(rule: &Rule, limit: f64, seen: &Seen) -> Vec<Looked> {
    let number = |level, words: &dyn Fn(f64) -> String| {
        let value = seen.number(rule.id)?;
        let found = (value >= limit).then(|| Found {
            key: rule.id.into(),
            text: words(value),
            level,
            since: None,
            thing: None,
            restarting: false,
        });
        Some(found.into_iter().collect())
    };
    let found = match rule.id {
        "cpu" => number("critical", &|value| format!("CPU at {value:.0}%")),
        "temp" => number("critical", &|value| format!("CPU temperature {value:.0}°C")),
        "disk" => number("warning", &|value| format!("Storage {value:.0}% full")),
        "containers" => in_state(
            seen,
            ("containers", "", "container"),
            &[("failed", "critical"), ("restarting", "critical")],
        ),
        "services" => in_state(
            seen,
            ("services", "/services", "service"),
            &[("failed", "critical")],
        ),
        "storage" => {
            let pools = in_state(
                seen,
                ("pools", "", "pool"),
                &[
                    ("degraded", "critical"),
                    ("failed", "critical"),
                    ("errors", "critical"),
                ],
            );
            let named = |mut pool: Found| {
                pool.text = format!("Pool {}", pool.text);
                pool
            };
            let pools = pools.map(|pools| pools.into_iter().map(named).collect());
            let drives = in_state(
                seen,
                ("drives", "", "drive"),
                &[("warning", "warning"), ("failing", "critical")],
            );
            return vec![("pool:", pools), ("drive:", drives)];
        }
        "ups" => on_battery(seen),
        _ => None,
    };
    vec![("", found)]
}

fn on_battery(seen: &Seen) -> Option<Vec<Found>> {
    let ups = seen.states.get("ups")?;
    match ups.health {
        Health::Ok => {}
        Health::Absent => return Some(Vec::new()),
        _ => return None,
    }
    let on = ["on battery", "battery low"].contains(&ups.details["state"].as_str()?);
    let left = ups.details["battery"].as_f64();
    Some(Vec::from_iter(on.then(|| Found {
        key: "ups".into(),
        text: match left {
            Some(left) => format!("On battery, {left:.0}% left"),
            None => "On battery".into(),
        },
        level: "critical",
        since: None,
        thing: None,
        restarting: false,
    })))
}

impl Alert {
    /// Whether it goes on although it is not found now.
    fn goes_on(&mut self, now: u64) -> bool {
        let fine = *self.fine.get_or_insert(now);
        self.restarting && now < fine + defaults::ALERT_SETTLES_MS
    }
}

impl Person {
    fn choice(&self, rule: &Rule) -> Choice {
        let usual = rule.limit.map(|(_, usual)| usual);
        match self.choices.get(rule.id) {
            Some(choice) => Choice {
                on: choice.on,
                above: usual.map(|usual| choice.above.unwrap_or(usual)),
            },
            None => Choice {
                on: true,
                above: usual,
            },
        }
    }

    /// Looks at everything, and says what began and what ended.
    fn check(&mut self, seen: &Seen, now: u64) -> Vec<Event> {
        let mut events = Vec::new();
        for rule in &RULES {
            let choice = self.choice(rule);
            if !choice.on {
                self.open.retain(|_, alert| alert.rule != rule.id);
                continue;
            }
            // What is open ends a little lower, or it would come and go all the time.
            let limit = choice.above.unwrap_or_default();
            let limit = if self.open.contains_key(rule.id) {
                limit - defaults::ALERT_ENDS_BELOW.min(limit / 10.0)
            } else {
                limit
            };
            for (names, found) in look(rule, limit, seen) {
                if let Some(found) = found {
                    self.compare(rule, names, found, now, &mut events);
                }
            }
        }
        events
    }

    /// Ends what is no longer found, among the alerts whose names begin like this, and begins
    /// what is new.
    fn compare(
        &mut self,
        rule: &Rule,
        names: &str,
        found: Vec<Found>,
        now: u64,
        events: &mut Vec<Event>,
    ) {
        self.open.retain(|key, alert| {
            let stays = alert.rule != rule.id
                || !key.starts_with(names)
                || found.iter().any(|one| one.key == *key)
                || alert.goes_on(now);
            if !stays {
                events.push(Event {
                    at: now,
                    text: format!("Resolved: {}", alert.text),
                    level: "ok".into(),
                });
            }
            stays
        });
        for one in found {
            if let Some(alert) = self.open.get_mut(&one.key) {
                alert.text = one.text;
                alert.level = one.level.into();
                (alert.restarting, alert.fine) = (one.restarting, None);
                continue;
            }
            let since = one.since.unwrap_or(now);
            events.push(Event {
                at: since,
                text: one.text.clone(),
                level: one.level.into(),
            });
            let alert = Alert {
                rule: rule.id.into(),
                text: one.text,
                level: one.level.into(),
                since,
                acknowledged: false,
                thing: one.thing,
                restarting: one.restarting,
                fine: None,
            };
            self.open.insert(one.key, alert);
        }
    }

    /// For the page and for agents: what nobody has seen first, and the newest first.
    fn view(&self) -> Value {
        let mut alerts: Vec<_> = self.open.iter().collect();
        alerts.sort_by_key(|(_, alert)| (alert.acknowledged, std::cmp::Reverse(alert.since)));
        let alerts = alerts.into_iter().map(|(key, alert)| {
            let mut one = json!(alert);
            one["key"] = key.as_str().into();
            one
        });
        let rules = RULES.iter().map(|rule| {
            let Choice { on, above } = self.choice(rule);
            json!({ "id": rule.id, "name": rule.name, "on": on, "above": above,
                "unit": rule.limit.map(|(unit, _)| unit) })
        });
        json!({ "alerts": alerts.collect::<Vec<_>>(), "rules": rules.collect::<Vec<_>>() })
    }

    /// What is worth keeping when the program ends. The words change all the time.
    fn shape(&self) -> (BTreeMap<String, Choice>, Vec<(String, bool)>) {
        let open = self.open.iter();
        let open = open.map(|(key, alert)| (key.clone(), alert.acknowledged));
        (self.choices.clone(), open.collect())
    }
}

/// Everyone who ever signed in and still may, by name.
pub struct Alerts {
    people: Mutex<BTreeMap<String, Person>>,
    news: watch::Sender<()>,
}

impl Default for Alerts {
    fn default() -> Self {
        Self {
            people: Mutex::default(),
            news: watch::channel(()).0,
        }
    }
}

impl Alerts {
    pub fn news(&self) -> watch::Receiver<()> {
        self.news.subscribe()
    }

    pub fn view(&self, user: &str) -> Value {
        let people = self.people.lock().unwrap();
        people.get(user).cloned().unwrap_or_default().view()
    }

    /// Changes what one person has, and gives it back for saving.
    fn change<T>(
        &self,
        user: &str,
        change: impl FnOnce(&mut Person) -> Result<T, ApiError>,
    ) -> Result<(T, Person), ApiError> {
        let mut people = self.people.lock().unwrap();
        let person = people.entry(user.into()).or_default();
        let answer = change(person)?;
        let person = person.clone();
        drop(people);
        self.news.send_replace(());
        Ok((answer, person))
    }
}

async fn save(app: &App, user: &str, person: &Person, events: Vec<Event>) -> Result<(), String> {
    let person = serde_json::to_string(person).map_err(|e| e.to_string())?;
    app.store.save_alerts(user, person, events).await
}

/// Looks at everything once, for everyone.
pub async fn check(app: &App) {
    let time = now();
    let lines = app
        .hub
        .lines_after(time.saturating_sub(defaults::ALERTS_OVER_MS));
    let seen = Seen {
        values: averages(&lines),
        states: app.hub.states(time),
    };
    let allowed = app.config.current().allowed_users.clone();
    let mut changed = Vec::new();
    let mut news = false;
    {
        let mut people = app.alerts.people.lock().unwrap();
        // Who is new is saved at once, so that the looking goes on after a restart.
        let mut fresh = Vec::new();
        for user in app.sessions.users() {
            if !people.contains_key(&user) {
                people.insert(user.clone(), Person::default());
                fresh.push(user);
            }
        }
        people.retain(|user, _| rules::may_sign_in(&allowed, user));
        for (user, person) in people.iter_mut() {
            let before = person.clone();
            let events = person.check(&seen, time);
            news |= *person != before;
            if fresh.contains(user) || person.shape() != before.shape() {
                changed.push((user.clone(), person.clone(), events));
            }
        }
    }
    if news {
        app.alerts.news.send_replace(());
    }
    for (user, person, events) in changed {
        // Without the database the alerts still work, and the page says that nothing is saved.
        let _ = save(app, &user, &person, events).await;
    }
}

/// Keeps looking, for as long as the program runs.
pub async fn keep(app: Arc<App>) {
    let known = loop {
        match app.store.alerts().await {
            Ok(known) => break known,
            Err(_) => tokio::time::sleep(Duration::from_secs(60)).await,
        }
    };
    let known = known
        .into_iter()
        .filter_map(|(user, text)| Some((user, serde_json::from_str(&text).ok()?)));
    app.alerts.people.lock().unwrap().extend(known);
    loop {
        tokio::time::sleep(defaults::ALERTS_EVERY).await;
        check(&app).await;
    }
}

/// Says that a person has seen an alert. It stays in the list until it is over.
pub async fn acknowledge(app: &App, user: &str, key: &str) -> Result<String, ApiError> {
    let (text, person) = app.alerts.change(user, |person| {
        let alert = person.open.get_mut(key).ok_or_else(|| {
            ApiError::new(StatusCode::NOT_FOUND, "There is no such alert any more.").field("key")
        })?;
        alert.acknowledged = true;
        Ok(alert.text.clone())
    })?;
    save(app, user, &person, Vec::new())
        .await
        .map_err(not_saved)?;
    Ok(text)
}

fn not_saved(error: String) -> ApiError {
    let words = "It could not be saved, so it is only kept until the program ends.";
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, words).hint(&error)
}

/// Switches a rule on or off, or moves its limit. Gives the rule in words.
pub async fn set_rule(
    app: &App,
    user: &str,
    id: &str,
    on: Option<bool>,
    above: Option<f64>,
) -> Result<String, ApiError> {
    let rule = RULES.iter().find(|rule| rule.id == id).ok_or_else(|| {
        let ids = RULES.map(|rule| rule.id).join(", ");
        ApiError::new(StatusCode::NOT_FOUND, "There is no such rule.")
            .field("id")
            .hint(&format!("Use one of: {ids}."))
    })?;
    if above.is_some_and(|above| rule.limit.is_none() || !(1.0..=150.0).contains(&above)) {
        let hint = match rule.limit {
            Some(_) => "Use a number from 1 to 150.",
            None => "This rule has no limit. Switch it on or off.",
        };
        let wrong = ApiError::new(StatusCode::BAD_REQUEST, "This limit cannot be used.");
        return Err(wrong.field("above").hint(hint));
    }
    let (choice, person) = app.alerts.change(user, |person| {
        let old = person.choice(rule);
        let choice = Choice {
            on: on.unwrap_or(old.on),
            above: above.or(old.above),
        };
        person.choices.insert(id.into(), choice.clone());
        Ok(choice)
    })?;
    save(app, user, &person, Vec::new())
        .await
        .map_err(not_saved)?;
    let limit = match (choice.above, rule.limit) {
        (Some(above), Some((unit, _))) => format!(" {above}{unit}"),
        _ => String::new(),
    };
    let on = if choice.on { "on" } else { "off" };
    Ok(format!("{}{limit}: {on}", rule.name))
}

#[derive(Deserialize)]
pub struct Seeing {
    key: String,
}

pub async fn acknowledge_button(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(wanted): Json<Seeing>,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, true)?;
    acknowledge(&app, &session.user, &wanted.key).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct Setting {
    id: String,
    on: Option<bool>,
    above: Option<f64>,
}

pub async fn change_rule(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(wanted): Json<Setting>,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, true)?;
    let Setting { id, on, above } = wanted;
    set_rule(&app, &session.user, &id, on, above).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct From {
    from: u64,
}

/// What to mark in charts: alerts that began or ended, and what people did to the server.
pub async fn happened(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(query): Query<From>,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, false)?;
    let store = &app.store;
    let events = store.alert_events(&session.user, query.from).await;
    let mut events = events.map_err(no_history)?;
    let done = store.done_since(query.from).await.map_err(no_history)?;
    events.extend(done.into_iter().filter_map(|(at, action, target)| {
        Some(Event {
            at,
            text: actions::find(&action)?.happened(&target)?,
            level: "info".into(),
        })
    }));
    events.sort_by_key(|event| event.at);
    // The newest, if there are very many.
    let events = events.split_off(events.len().saturating_sub(defaults::MOST_EVENTS));
    Ok(Json(json!({ "ok": true, "events": events })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(cpu: Option<f64>, states: &[(&'static str, Health, Value)]) -> Seen {
        let mut values = Values::default();
        values[0] = cpu;
        let state = |(name, health, details): &(&'static str, Health, Value)| {
            let state = SourceState {
                health: health.clone(),
                metrics: &[],
                details: details.clone(),
            };
            (*name, state)
        };
        Seen {
            values,
            states: states.iter().map(state).collect(),
        }
    }

    fn texts(person: &Person) -> Vec<String> {
        let alerts = person.view()["alerts"].as_array().unwrap().clone();
        let text = |alert: &Value| alert["text"].as_str().unwrap().to_string();
        alerts.iter().map(text).collect()
    }

    #[test]
    fn a_number_that_is_too_high_begins_and_ends_once() {
        let mut person = Person::default();
        let at = |person: &mut Person, cpu| person.check(&seen(cpu, &[]), 7);
        assert!(at(&mut person, Some(89.9)).is_empty());
        let events = at(&mut person, Some(93.4));
        assert_eq!(events.len(), 1);
        assert_eq!((&*events[0].text, events[0].at), ("CPU at 93%", 7));
        // Just below the limit, or not known: it goes on.
        assert!(at(&mut person, Some(88.0)).is_empty());
        assert_eq!(texts(&person), ["CPU at 88%"]);
        assert!(at(&mut person, None).is_empty());
        assert_eq!(texts(&person), ["CPU at 88%"]);
        let events = at(&mut person, Some(80.0));
        assert_eq!(events[0].text, "Resolved: CPU at 88%");
        assert_eq!(events[0].level, "ok");
        assert!(texts(&person).is_empty());

        let higher = Choice {
            on: true,
            above: Some(95.0),
        };
        person.choices.insert("cpu".into(), higher);
        assert!(at(&mut person, Some(94.0)).is_empty());
        assert_eq!(at(&mut person, Some(95.0)).len(), 1);
        let off = Choice {
            on: false,
            above: None,
        };
        person.choices.insert("cpu".into(), off);
        assert!(at(&mut person, Some(99.0)).is_empty(), "off says nothing");
        assert!(texts(&person).is_empty());
        assert_eq!(person.view()["rules"][0]["above"], 90.0);
    }

    #[test]
    fn an_alert_with_a_low_limit_ends_too() {
        let mut person = Person::default();
        let low = Choice {
            on: true,
            above: Some(2.0),
        };
        person.choices.insert("cpu".into(), low);
        let at = |person: &mut Person, cpu| person.check(&seen(Some(cpu), &[]), 7).len();
        assert_eq!(at(&mut person, 2.0), 1);
        assert_eq!(at(&mut person, 1.9), 0);
        assert_eq!(texts(&person), ["CPU at 2%"]);
        assert_eq!(at(&mut person, 1.7), 1);
        assert!(texts(&person).is_empty());
    }

    #[test]
    fn what_starts_over_and_over_is_one_alert() {
        let mut person = Person::default();
        let mut at = |state: &str, time| {
            let game = json!([{ "name": "game", "state": state }]);
            let seen = seen(None, &[("containers", Health::Ok, game)]);
            let events = person.check(&seen, time);
            events
                .into_iter()
                .map(|event| event.text)
                .collect::<Vec<_>>()
        };
        assert_eq!(at("restarting", 1000), ["game is restarting"]);
        assert!(at("running", 2000).is_empty());
        assert!(at("restarting", 61_000).is_empty());
        assert!(at("running", 62_000).is_empty());
        assert!(at("running", 121_999).is_empty());
        assert_eq!(at("running", 122_000), ["Resolved: game is restarting"]);
        // One that failed and was started again is fine at once.
        assert_eq!(at("failed", 130_000), ["game failed"]);
        assert_eq!(at("running", 131_000), ["Resolved: game failed"]);
    }

    #[test]
    fn drives_are_looked_at_when_pools_cannot_be() {
        let broken = Health::Error { error: "x".into() };
        let tank = json!([{ "name": "tank", "state": "degraded" }]);
        let sda = json!([{ "name": "sda", "state": "failing" }]);
        let mut person = Person::default();
        person.check(&seen(None, &[("pools", Health::Ok, tank.clone())]), 1);
        let drives = |state, list| {
            let pools = ("pools", broken.clone(), Value::Null);
            seen(None, &[pools, ("drives", state, list)])
        };
        person.check(&drives(Health::Ok, sda), 2);
        assert_eq!(texts(&person), ["sda is failing", "Pool tank is degraded"]);
        person.check(&drives(Health::Ok, json!([])), 3);
        assert_eq!(texts(&person), ["Pool tank is degraded"]);
    }

    #[test]
    fn things_that_fail_are_named_with_their_reason() {
        let ok = Health::Ok;
        let now = seen(
            None,
            &[
                (
                    "containers",
                    ok.clone(),
                    json!([
                        { "name": "films", "state": "running" },
                        { "name": "game", "state": "failed", "why": "it ended with error 3", "since": 5 },
                    ]),
                ),
                (
                    "services",
                    ok.clone(),
                    json!({ "services": [
                        { "name": "backup", "state": "failed", "why": null, "since": 9 },
                    ] }),
                ),
                (
                    "pools",
                    ok.clone(),
                    json!([
                        { "name": "tank", "state": "degraded", "why": null },
                        { "name": "md0", "state": "healthy" },
                        { "name": "bt", "state": "errors", "why": "28 errors" },
                    ]),
                ),
                (
                    "drives",
                    ok.clone(),
                    json!([{ "name": "sda", "state": "warning", "why": "8 bad sectors" }]),
                ),
                (
                    "ups",
                    ok.clone(),
                    json!({ "state": "on battery", "battery": 79.6 }),
                ),
            ],
        );
        let mut person = Person::default();
        let events = person.check(&now, 100);
        assert_eq!(events.len(), 6);
        let mut found = texts(&person);
        assert_eq!(found[4..], ["backup failed", "game ended with error 3"]);
        found.sort();
        let expected = [
            "On battery, 80% left",
            "Pool bt: 28 errors",
            "Pool tank is degraded",
            "backup failed",
            "game ended with error 3",
            "sda: 8 bad sectors",
        ];
        assert_eq!(found, expected);
        assert_eq!(
            (&*person.open["drive:sda"].level, person.open["ups"].since),
            ("warning", 100)
        );
        assert_eq!(person.open["container:game"].level, "critical");

        // What was seen goes last. What cannot be looked at stays as it was.
        person.open.get_mut("ups").unwrap().acknowledged = true;
        let broken = Health::Error { error: "x".into() };
        let later = seen(
            None,
            &[
                ("containers", broken.clone(), Value::Null),
                ("services", Health::Absent, Value::Null),
                ("pools", broken, Value::Null),
                (
                    "ups",
                    ok,
                    json!({ "state": "battery low", "battery": null }),
                ),
            ],
        );
        let events = person.check(&later, 200);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].text, "Resolved: backup failed");
        assert_eq!(texts(&person).last().unwrap(), "On battery");
        assert_eq!(texts(&person).len(), 5);
        let online = json!({ "state": "online", "battery": 90 });
        person.check(&seen(None, &[("ups", Health::Ok, online)]), 300);
        assert!(!person.open.contains_key("ups"));
    }
}
