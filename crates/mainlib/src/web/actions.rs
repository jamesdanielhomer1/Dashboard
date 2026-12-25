//! Doing things to the server. Buttons, commands and agents all come through `perform`: it
//! checks, writes the attempt down, runs it once, and gives the state it left behind.

use tokio::sync::watch;

use super::*;
use crate::{
    act::{self, Rights},
    actions::{self, Kind, OPS, Op},
};

/// Who asks for something.
#[derive(Clone)]
pub struct Asker {
    pub user: String,
    pub uid: u32,
    pub address: String,
    /// The name of the agent, if it is not a person.
    pub agent: Option<String>,
    /// Whether an agent asks, and no person allowed it.
    pub alone: bool,
}

impl Asker {
    pub fn person(session: &Session, address: &IpAddr) -> Self {
        Self {
            user: session.user.clone(),
            uid: session.uid,
            address: address.to_string(),
            agent: None,
            alone: false,
        }
    }

    /// For the action log.
    pub fn via(&self) -> String {
        match &self.agent {
            None => "person".into(),
            Some(name) if self.alone => format!("agent {name}"),
            Some(name) => format!("agent {name}, allowed"),
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    /// Made up by whoever asks, a new one for each click. The same one never runs twice.
    pub id: String,
    pub op: String,
    #[serde(default)]
    pub target: String,
    /// Whether the person saw what will stop, and wants it anyway.
    #[serde(default)]
    pub confirm: bool,
    #[serde(default)]
    pub password: Option<String>,
}

/// How an attempt ended.
#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Done { state: Option<String> },
    NeedsPassword,
    WrongPassword,
    Failed(String),
}

struct Attempt {
    op: &'static Op,
    target: String,
    at: u64,
    /// Its line in the action log.
    line: i64,
    /// Nothing while it runs.
    outcome: watch::Sender<Option<Outcome>>,
}

/// What was done lately, by the user number and the id of the request.
#[derive(Default)]
pub struct Attempts(Mutex<HashMap<(u32, String), Arc<Attempt>>>);

/// What a thing is called in a sentence.
fn called(op: &Op, target: &str) -> String {
    match op.kind {
        Kind::Server => "The server".into(),
        Kind::Setting => "The setting".into(),
        _ => target.into(),
    }
}

/// The source that knows about a kind of thing.
fn source_of(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Container => Some("containers"),
        Kind::Service | Kind::Timer => Some("services"),
        Kind::Process => Some("processes"),
        Kind::Vm => Some("vms"),
        Kind::Pool => Some("pools"),
        Kind::Drive => Some("drives"),
        Kind::Server | Kind::Plugin | Kind::Person | Kind::Setting => None,
    }
}

/// A container, service, virtual machine, timer, pool, drive or process as its source last saw it.
pub fn thing(app: &App, kind: Kind, name: &str) -> Option<Value> {
    let source = source_of(kind)?;
    let details = app.hub.states(now()).remove(source)?.details;
    let list = match kind {
        Kind::Service => &details["services"],
        Kind::Timer => &details["timers"],
        _ => &details,
    };
    let mut list = list.as_array()?.iter();
    list.find(|one| one["name"] == name).cloned()
}

/// Why this cannot be done now, whoever asks.
fn hindrance(app: &App, op: &Op, target: &str) -> Option<ApiError> {
    match op.kind {
        Kind::Server | Kind::Person | Kind::Setting => return None,
        Kind::Plugin if op.name == "plugin.add" || app.plugins.has(target) => return None,
        _ => {}
    }
    let Some(thing) = thing(app, op.kind, target) else {
        let words = format!("There is no {} called {target:?}.", word(op.kind));
        return Some(
            ApiError::new(StatusCode::NOT_FOUND, &words)
                .field("target")
                .hint("Look at the list again. It may have gone, or be hidden by an error."),
        );
    };
    let text = |name: &str| thing[name].as_str().unwrap_or_default().to_string();
    if matches!(op.kind, Kind::Pool | Kind::Drive) {
        let mut can = thing["can"].as_array().into_iter().flatten();
        let words = "This makes no sense for it now.";
        return (!can.any(|verb| verb == op.verb()))
            .then(|| ApiError::new(StatusCode::CONFLICT, words).field("op"));
    }
    let why = op.pointless(target, &text("state"), &text("boot"))?;
    Some(ApiError::new(StatusCode::CONFLICT, &why).field("op"))
}

fn word(kind: Kind) -> &'static str {
    match kind {
        Kind::Container => "container",
        Kind::Service => "service",
        Kind::Timer => "timer",
        Kind::Vm => "virtual machine",
        Kind::Pool => "pool",
        Kind::Drive => "drive",
        Kind::Server => "server",
        Kind::Process => "process",
        Kind::Plugin => "plugin",
        Kind::Person => "person",
        Kind::Setting => "setting",
    }
}

pub async fn rights(app: &App, uid: u32) -> Result<Rights, ApiError> {
    match app.act.ask(uid, &act::Request::Rights {}).await {
        Ok(act::Answer::Rights(rights)) => Ok(rights),
        Ok(_) => Err(unreachable("it answered something else")),
        Err(error) => Err(unreachable(&error)),
    }
}

fn unreachable(error: &str) -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "Nothing can be done as you right now.",
    )
    .hint(&format!("{error}. Signing in again may help."))
}

/// What a person is told before it runs. Before the server stops, also what runs on it.
pub fn warning(app: &App, op: &Op, target: &str) -> Option<String> {
    let mut words = op.warning(target)?;
    if op.kind == Kind::Server {
        let states = app.hub.states(now());
        let running = |source: &str| {
            let list = states.get(source)?.details.as_array()?;
            let on = |one: &&Value| {
                ["running", "unhealthy"]
                    .iter()
                    .any(|state| one["state"] == *state)
            };
            Some(list.iter().filter(on).count()).filter(|count| *count > 0)
        };
        let counted =
            [("containers", "container"), ("vms", "virtual machine")].map(|(source, name)| {
                running(source)
                    .map(|count| format!("{count} {name}{}", if count == 1 { "" } else { "s" }))
            });
        let counted: Vec<_> = counted.into_iter().flatten().collect();
        if !counted.is_empty() {
            words.push_str(&format!(" Running now: {}.", counted.join(" and ")));
        }
    }
    Some(words)
}

/// Everything that can be done to one thing, and whether this person may. `ready` is yes, sudo
/// (which may ask for a password), no (they may not), or later (it makes no sense now).
pub async fn offers(app: &App, uid: u32, kind: Kind, target: &str) -> Result<Value, ApiError> {
    let rights = rights(app, uid).await;
    let own = kind == Kind::Process
        && thing(app, kind, target).is_some_and(|process| process["uid"] == uid);
    // Adding a plugin is about a folder, and the others are about a plugin that is here.
    let fits = |op: &&Op| op.kind == kind && (op.name != "plugin.add" || op.takes(target));
    let offers = OPS.iter().filter(fits).map(|op| {
        let direct = rights.as_ref().is_ok_and(|r| own || r.are_enough(kind));
        let no_rights = match &rights {
            Err(error) => error.body["hint"].as_str().map(str::to_string),
            Ok(rights) if direct || rights.no_sudo.is_none() => None,
            Ok(rights) => rights.no_sudo.clone(),
        };
        let not_now = hindrance(app, op, target)
            .and_then(|error| error.body["error"].as_str().map(str::to_string));
        let ready = match (&not_now, &no_rights) {
            (Some(_), _) => "later",
            (None, Some(_)) => "no",
            (None, None) if direct => "yes",
            (None, None) => "sudo",
        };
        let why = not_now.or(no_rights);
        json!({ "op": op.name, "label": op.label, "ready": ready, "why": why,
            "warning": warning(app, op, target) })
    });
    Ok(offers.collect())
}

/// Checks a request without running it.
pub fn check(app: &App, wanted: &Wanted) -> Result<&'static Op, ApiError> {
    let Some(op) = actions::find(&wanted.op) else {
        let names: Vec<_> = OPS.iter().map(|op| op.name).collect();
        return Err(
            ApiError::new(StatusCode::NOT_FOUND, "There is no such action.")
                .field("op")
                .hint(&format!("Use one of: {}.", names.join(", "))),
        );
    };
    if !op.takes(&wanted.target) {
        let words = match op.kind {
            Kind::Server => "This action takes no name.".to_string(),
            kind => format!("Say which {}.", word(kind)),
        };
        return Err(ApiError::new(StatusCode::BAD_REQUEST, &words).field("target"));
    }
    match hindrance(app, op, &wanted.target) {
        Some(error) => Err(error),
        None => Ok(op),
    }
}

/// Runs an action once and says how it ended. A repeat with the same id gets the same answer.
pub async fn perform(app: &Arc<App>, asker: &Asker, wanted: Wanted) -> Result<Value, ApiError> {
    if !(8..=100).contains(&wanted.id.len()) {
        let words = "Every action needs an id of 8 to 100 letters.";
        return Err(ApiError::new(StatusCode::BAD_REQUEST, words).field("id"));
    }
    let key = (asker.uid, wanted.id.clone());
    let earlier = app.attempts.0.lock().unwrap().get(&key).cloned();
    if let Some(attempt) = &earlier {
        if attempt.op.name != wanted.op || attempt.target != wanted.target {
            let words = "This id was used for something else.";
            return Err(ApiError::new(StatusCode::CONFLICT, words).field("id"));
        }
        let ended = attempt.outcome.borrow().clone();
        let waits = matches!(ended, Some(Outcome::NeedsPassword | Outcome::WrongPassword));
        if !waits || wanted.password.is_none() {
            return wait_for(attempt).await;
        }
    }
    let op = check(app, &wanted)?;
    if let Some(warning) = warning(app, op, &wanted.target).filter(|_| !wanted.confirm) {
        let mut error = ApiError::new(StatusCode::CONFLICT, &warning)
            .hint("Send it again with confirm if you are sure.");
        error.body["needs"] = "confirm".into();
        return Err(error);
    }
    let guess = wanted
        .password
        .is_some()
        .then(|| format!("sudo {}", asker.uid));
    if let Some(guess) = &guess {
        let mut limits = app.by_name.lock().unwrap();
        limits.start_try(guess, now()).map_err(sign_in::locked)?;
    }
    // All of it goes on when the browser goes away, or a thing could stay busy for ever.
    let (app, asker) = (app.clone(), asker.clone());
    let started = tokio::spawn(async move {
        let begun = begin(&app, &asker, key, op, &wanted, earlier).await;
        let forget = |guess: &str| app.by_name.lock().unwrap().undo_try(guess);
        let attempt = match begun {
            Ok(attempt) => attempt,
            Err(error) => {
                guess.iter().for_each(|guess| forget(guess));
                return Err(error);
            }
        };
        let running = attempt.clone();
        tokio::spawn(async move {
            let (outcome, password) = run(&app, &asker, &running, wanted.password).await;
            if let Some(guess) = &guess {
                let mut limits = app.by_name.lock().unwrap();
                match password {
                    Password::Right => limits.succeeded(guess),
                    Password::NotChecked => limits.undo_try(guess),
                    Password::Doubtful => {}
                }
            }
            if !op.in_dashboards() {
                // The answer comes when the page can already see what changed.
                app.config.refresh();
                app.plugins.refresh();
            }
            let words = match &outcome {
                Outcome::Done { state: Some(state) } => format!("ok, now {state}"),
                Outcome::Done { state: None } => "ok".into(),
                Outcome::NeedsPassword => "not done: it needs a password".into(),
                Outcome::WrongPassword => "not done: wrong password".into(),
                Outcome::Failed(error) => format!("failed: {error}"),
            };
            let _ = app.store.log_finish(running.line, &words).await;
            running.outcome.send_replace(Some(outcome));
        });
        Ok(attempt)
    });
    let attempt = started.await.map_err(|_| {
        let words = "This stopped halfway.";
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, words)
    })??;
    wait_for(&attempt).await
}

/// Writes the attempt down, and takes the place that keeps others from doing the same.
async fn begin(
    app: &App,
    asker: &Asker,
    key: (u32, String),
    op: &'static Op,
    wanted: &Wanted,
    earlier: Option<Arc<Attempt>>,
) -> Result<Arc<Attempt>, ApiError> {
    // The place comes first, so that of two clicks at the same moment only one goes on.
    let place = |line: i64| {
        Arc::new(Attempt {
            op,
            target: wanted.target.clone(),
            at: now(),
            line,
            outcome: watch::channel(None).0,
        })
    };
    let line = earlier.map(|attempt| attempt.line);
    let holding = place(line.unwrap_or(0));
    {
        let mut attempts = app.attempts.0.lock().unwrap();
        attempts.retain(|_, one| {
            one.outcome.borrow().is_none() || now() < one.at + defaults::ACTIONS_KEPT_MS
        });
        let busy = attempts.values().find(|one| {
            let same = one.op.kind == op.kind && one.target == wanted.target;
            same && one.outcome.borrow().is_none()
        });
        if let Some(busy) = busy {
            let name = called(op, &wanted.target);
            let words = format!("{name} is just being {}.", busy.op.doing);
            return Err(
                ApiError::new(StatusCode::CONFLICT, &words).hint("Wait until that is done.")
            );
        }
        attempts.insert(key.clone(), holding.clone());
    }
    if line.is_some() {
        return Ok(holding);
    }
    let logged = app
        .store
        .log_start(
            &asker.user,
            &asker.via(),
            &asker.address,
            op.name,
            &wanted.target,
        )
        .await;
    let mut attempts = app.attempts.0.lock().unwrap();
    match logged {
        Ok(line) => {
            let attempt = place(line);
            attempts.insert(key, attempt.clone());
            Ok(attempt)
        }
        Err(error) => {
            attempts.remove(&key);
            Err(ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "Nothing was done, because it could not be written to the action log.",
            )
            .hint(&error))
        }
    }
}

/// What is known about a password that came along, for the limit on guessing.
enum Password {
    Right,
    NotChecked,
    Doubtful,
}

async fn run(
    app: &App,
    asker: &Asker,
    attempt: &Attempt,
    password: Option<String>,
) -> (Outcome, Password) {
    let (op, target) = (attempt.op, &attempt.target);
    // A timer only starts something else, which has a name of its own.
    let command_target = match op.kind {
        Kind::Timer => thing(app, Kind::Timer, target)
            .and_then(|timer| timer["starts"].as_str().map(str::to_string))
            .unwrap_or_else(|| target.clone()),
        Kind::Process => match thing(app, Kind::Process, target) {
            Some(process) => format!(
                "{}:{}",
                process["pid"],
                process["started"].as_str().unwrap_or_default()
            ),
            // It ended while the person was reading the question.
            None => return (Outcome::Done { state: None }, Password::NotChecked),
        },
        Kind::Plugin if op.name == "plugin.add" => match app.agreed.take(asker.uid, target) {
            Some(agreed) => format!("{} {agreed} {target}", asker.user),
            None => {
                let words = "nobody read what it asks for; use Add a plugin in the panel Plugins";
                return (Outcome::Failed(words.into()), Password::NotChecked);
            }
        },
        _ => target.clone(),
    };
    let request = act::Request::Do {
        op: op.name.into(),
        target: command_target,
        password,
        alone: asker.alone,
    };
    let answer = app.act.ask(asker.uid, &request).await;
    let doubtful = |outcome| (outcome, Password::Doubtful);
    let checked = match answer {
        Ok(act::Answer::Done { password_was_right }) if password_was_right => Password::Right,
        Ok(act::Answer::Done { .. }) => Password::NotChecked,
        Ok(act::Answer::NeedsPassword {}) => return (Outcome::NeedsPassword, Password::NotChecked),
        Ok(act::Answer::WrongPassword {}) => return doubtful(Outcome::WrongPassword),
        // Perhaps sudo did not take the password and says so in its own way.
        Ok(act::Answer::Failed { error }) => return doubtful(Outcome::Failed(error)),
        Ok(act::Answer::Rights(_) | act::Answer::Ran(_) | act::Answer::Plugin { .. }) => {
            return doubtful(Outcome::Failed("it answered something else".into()));
        }
        Err(error) => return doubtful(Outcome::Failed(error)),
    };
    // What counts is how the thing is now, not that the command went well.
    let state = match source_of(op.kind).filter(|_| op.kind != Kind::Timer) {
        Some(source) if app.hub.look_now(source).await && op.done(target).is_none() => {
            thing(app, op.kind, target).and_then(|thing| {
                let name = if op.name.ends_with("able") {
                    "boot"
                } else {
                    "state"
                };
                thing[name].as_str().map(str::to_string)
            })
        }
        _ => None,
    };
    (Outcome::Done { state }, checked)
}

/// Waits a while for the end. If it takes longer, the page asks again with the same id.
async fn wait_for(attempt: &Attempt) -> Result<Value, ApiError> {
    let mut outcome = attempt.outcome.subscribe();
    let ended = tokio::time::timeout(
        defaults::ACTION_ANSWER_TIME,
        outcome.wait_for(Option::is_some),
    );
    let Ok(Ok(ended)) = ended.await.map(|ended| ended.map(|e| e.clone())) else {
        return Ok(json!({ "ok": true, "done": false }));
    };
    let name = called(attempt.op, &attempt.target);
    match ended.unwrap_or(Outcome::NeedsPassword) {
        Outcome::Done { state } => {
            let words = match (&state, attempt.op.kind) {
                (Some(state), _) if attempt.op.name.ends_with("able") => {
                    format!("{name}: {state} at the start of the server.")
                }
                (Some(state), _) => format!("{name} is {state}."),
                (None, Kind::Server) => format!("{name} is being {}.", attempt.op.doing),
                (None, _) => attempt
                    .op
                    .done(&attempt.target)
                    .unwrap_or_else(|| format!("{name} was {}.", attempt.op.doing)),
            };
            Ok(json!({ "ok": true, "done": true, "state": state, "text": words }))
        }
        Outcome::NeedsPassword => Err(password(
            "This needs your password for sudo.",
            "It goes straight to sudo and is not kept.",
        )),
        Outcome::WrongPassword => Err(password("Wrong password.", "Try again.")),
        Outcome::Failed(error) => Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            &format!("{name} was not {}.", attempt.op.doing),
        )
        .hint(&error)),
    }
}

fn password(words: &str, hint: &str) -> ApiError {
    let mut error = ApiError::new(StatusCode::FORBIDDEN, words).hint(hint);
    error.body["needs"] = "password".into();
    error
}

/// Splits `container:films` into a kind and a name. `server` has no name.
pub fn parse_thing(of: &str) -> Option<(Kind, &str)> {
    if of == "server" {
        return Some((Kind::Server, ""));
    }
    let (kind, name) = of.split_once(':')?;
    let kind = match kind {
        "container" => Kind::Container,
        "service" => Kind::Service,
        "vm" => Kind::Vm,
        "timer" => Kind::Timer,
        "pool" => Kind::Pool,
        "drive" => Kind::Drive,
        "process" => Kind::Process,
        "plugin" => Kind::Plugin,
        "person" => Kind::Person,
        "setting" => Kind::Setting,
        _ => return None,
    };
    Some((kind, name))
}

#[derive(Deserialize)]
pub struct Of {
    of: String,
}

pub async fn list(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(Of { of }): Query<Of>,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, false)?;
    let Some((kind, name)) = parse_thing(&of) else {
        return Err(
            ApiError::new(StatusCode::BAD_REQUEST, "There is no such thing.")
                .field("of")
                .hint(
                    "Use container:NAME, service:NAME, timer:NAME, pool:NAME, drive:NAME, process:COMMAND:PID or server.",
                ),
        );
    };
    let offers = offers(&app, session.uid, kind, name).await?;
    Ok(Json(json!({ "ok": true, "actions": offers })))
}

pub async fn act(
    State(app): State<Arc<App>>,
    connection: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(wanted): Json<Wanted>,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, true)?;
    let asker = Asker::person(&session, &address_of(connection));
    perform(&app, &asker, wanted).await.map(Json)
}
