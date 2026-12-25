//! The web service: pages, the API, and the live event stream.

mod account;
mod actions;
pub mod alerts;
mod commands;
mod dashboards;
mod desk;
mod events;
mod keys;
pub mod live;
mod logs;
mod plugins;
pub mod scripts;
mod shares;
mod sign_in;
mod states;
mod terminal;
mod updates;

pub use commands::{Local, help_text, serve_local};

use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{ConnectInfo, DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{any, delete, get, post, put},
};
use rules::SignInLimiter;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{RwLock, Semaphore};

use crate::{
    act::ActClient,
    assets, cert,
    config::LiveConfig,
    defaults,
    helper::{self, HelperClient},
    hub::{Hub, averages},
    now,
    plugins::live::Plugins,
    session::SessionClient,
    sessions::{Session, Sessions},
    sources::METRICS,
    store::Store,
    system::System,
};

/// `__Host-` makes browsers insist on HTTPS and on this exact server.
const COOKIE: &str = "__Host-mainlib";

/// What the page may load: only its own files. Nothing inline, nothing from elsewhere.
const CONTENT_POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
     img-src 'self'; font-src 'self'; connect-src 'self'; frame-src 'self'; form-action 'self'; \
     base-uri 'none'; frame-ancestors 'none'";

/// How the web service reaches the parts that may do what it may not.
pub struct Ways {
    pub helper: HelperClient,
    pub files: SessionClient,
    /// Where the watcher listens, for the logs of containers.
    pub watcher: PathBuf,
    /// Which groups a person is in.
    pub groups_of: fn(&str) -> Vec<String>,
}

pub struct App {
    pub config: Arc<LiveConfig>,
    pub sessions: Sessions,
    pub store: Store,
    pub hub: Arc<Hub>,
    pub ways: Ways,
    /// Does things as a person. It listens beside their session process.
    pub act: ActClient,
    pub attempts: actions::Attempts,
    /// What the scripts in tiles said last.
    pub scripts: scripts::Scripts,
    pub desk: desk::Desk,
    pub alerts: alerts::Alerts,
    pub lives: live::Lives,
    pub keys: keys::Keys,
    /// Room for terminals.
    pub terminals: Arc<Semaphore>,
    /// What changes with packages that can be updated.
    pub notes: updates::Notes,
    /// Room for logs that are being followed.
    pub logs: Arc<Semaphore>,
    /// People whose session process may be running.
    pub started: Mutex<BTreeSet<u32>>,
    /// Held for reading during a sign-in, so that a process it just started is not ended.
    pub signing_in: RwLock<()>,
    pub system: System,
    pub by_name: Mutex<SignInLimiter>,
    pub by_address: Mutex<SignInLimiter>,
    pub sign_ins: Semaphore,
    /// Addresses from the settings that could not be opened.
    pub listen_problems: Mutex<Vec<String>>,
    /// The certificate in use, for the page.
    pub certificate: OnceLock<cert::About>,
    pub plugins: Plugins,
    pub agreed: plugins::Agreed,
    /// How many pages each person has open of each plugin.
    pub plugin_pages: Mutex<HashMap<(String, u32), Arc<Semaphore>>>,
}

impl App {
    pub fn new(
        config: impl Into<Arc<LiveConfig>>,
        store: Store,
        hub: Arc<Hub>,
        ways: Ways,
        system: System,
        plugins: Plugins,
    ) -> Arc<Self> {
        Arc::new(Self {
            config: config.into(),
            sessions: Sessions::default(),
            store,
            hub,
            act: ActClient {
                folder: ways.files.folder.clone(),
            },
            attempts: actions::Attempts::default(),
            scripts: scripts::Scripts::default(),
            desk: desk::Desk::default(),
            alerts: alerts::Alerts::default(),
            lives: live::Lives::default(),
            keys: keys::Keys::default(),
            terminals: Arc::new(Semaphore::new(defaults::TERMINALS_AT_ONCE)),
            ways,
            notes: updates::Notes::default(),
            logs: Arc::new(Semaphore::new(defaults::LOGS_AT_ONCE)),
            started: Mutex::default(),
            signing_in: RwLock::default(),
            system,
            by_name: Mutex::new(SignInLimiter::new(defaults::NAME_LIMITS)),
            by_address: Mutex::new(SignInLimiter::new(defaults::ADDRESS_LIMITS)),
            sign_ins: Semaphore::new(defaults::SIGN_INS_AT_ONCE),
            listen_problems: Mutex::default(),
            certificate: OnceLock::new(),
            plugins,
            agreed: plugins::Agreed::default(),
            plugin_pages: Mutex::default(),
        })
    }

    /// Things a signed-in person should know are not working as set up.
    pub fn notices(&self) -> Vec<Value> {
        let mut notices = Vec::new();
        if let Some(problem) = self.config.problem() {
            notices.push(json!({
                "text": "The settings file has a mistake. The last working settings stay in use.",
                "detail": problem,
            }));
        }
        if let Some(problem) = self.store.problem() {
            notices.push(json!({
                "text": "History and the action log are not being saved.",
                "detail": problem,
            }));
        }
        for problem in self.listen_problems.lock().unwrap().iter() {
            notices.push(json!({
                "text": "One of the addresses in the settings is not open.",
                "detail": problem,
            }));
        }
        for (id, problem) in self.plugins.problems() {
            notices.push(json!({
                "text": format!("The plugin {id} has a mistake in its files."),
                "detail": problem,
            }));
        }
        notices
    }

    fn session(&self, headers: &HeaderMap, active: bool) -> Result<(String, Session), ApiError> {
        token(headers)
            .and_then(|token| {
                let config = self.config.current();
                let session = self.sessions.check(token, now(), &config, active)?;
                Some((token.to_string(), session))
            })
            .ok_or_else(|| {
                ApiError::new(StatusCode::UNAUTHORIZED, "You are not signed in.")
                    .hint("Sign in and try again.")
            })
    }
}

/// Every error has the same shape: what went wrong, and what to try next.
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    body: Value,
}

impl ApiError {
    pub fn new(status: StatusCode, error: &str) -> Self {
        Self {
            status,
            body: json!({ "ok": false, "error": error }),
        }
    }

    pub fn field(mut self, field: &str) -> Self {
        self.body["field"] = field.into();
        self
    }

    pub fn hint(mut self, hint: &str) -> Self {
        self.body["hint"] = hint.into();
        self
    }

    pub fn wait(mut self, seconds: u64) -> Self {
        self.body["wait"] = seconds.into();
        self
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

/// Our cookie's value, if the browser sent one.
fn token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

fn header_text<'a>(headers: &'a HeaderMap, name: &header::HeaderName) -> &'a str {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
}

/// Runs before every request. Refuses names that are not ours, and changes or live
/// connections that another website started.
async fn guard(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = header_text(headers, &header::HOST);
    let config = app.config.current();
    let changes = !matches!(*request.method(), Method::GET | Method::HEAD);
    let live = headers.contains_key(header::UPGRADE);
    // An agent has no cookie that another website could use, and sends its key itself. So does
    // whatever fills a live tile.
    let path = request.uri().path();
    let with_key = (path == "/api/commands" || path.starts_with("/api/tiles/"))
        && keys::key_of(headers).is_some();
    let mut response = if !rules::host_is_ours(host, &app.system.hostname, &config.names) {
        ApiError::new(
            StatusCode::MISDIRECTED_REQUEST,
            "This name is not known here.",
        )
        .hint("Use the server's IP address, or add the name under names in config.yaml.")
        .into_response()
    } else if (changes || live)
        && !with_key
        && !rules::origin_matches(header_text(headers, &header::ORIGIN), host)
    {
        ApiError::new(
            StatusCode::FORBIDDEN,
            "This request came from another website.",
        )
        .hint("Open the dashboard itself and try again.")
        .into_response()
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    // Only pages of plugins and of live tiles bring their own policy. It lets our page, and no
    // other, show them.
    if !headers.contains_key(header::CONTENT_SECURITY_POLICY) {
        for (name, value) in [
            (header::CONTENT_SECURITY_POLICY, CONTENT_POLICY),
            (header::X_FRAME_OPTIONS, "DENY"),
        ] {
            headers.insert(name, HeaderValue::from_static(value));
        }
    }
    // Files are checked for a new version each time; answers are never kept.
    if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

async fn file(uri: Uri) -> Response {
    match assets::find(uri.path()) {
        Some((kind, content)) => (
            [
                (header::CONTENT_TYPE, kind),
                (header::CACHE_CONTROL, "no-cache"),
                // Pages of plugins use the look and the parts too, and count as another website.
                (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            ],
            content,
        )
            .into_response(),
        None => ApiError::new(StatusCode::NOT_FOUND, "There is nothing at this address.")
            .into_response(),
    }
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/api/login", post(sign_in::login))
        .route("/api/logout", post(sign_in::logout))
        .route("/api/logout-all", post(sign_in::logout_all))
        .route("/api/sessions", get(sign_in::sessions))
        .route("/api/sessions/{id}", delete(sign_in::end_session))
        .route("/api/active", post(active))
        .route("/api/capabilities", get(capabilities))
        .route("/api/metrics", get(metrics))
        .route("/api/days", get(days))
        .route("/api/states", get(states::list))
        .route("/api/happened", get(alerts::happened))
        .route("/api/alerts/acknowledge", post(alerts::acknowledge_button))
        .route("/api/alerts/rules", put(alerts::change_rule))
        .route("/api/shares/files", get(shares::files))
        .route("/api/scripts", post(scripts::run))
        .route("/api/scripts/approve", post(scripts::approve))
        .route("/api/log", get(log))
        .route("/api/account", get(account::account))
        .route("/api/events", any(events::connect))
        .route("/api/logs", any(logs::connect))
        .route("/api/updates/notes", get(updates::send_notes))
        .route("/api/actions", get(actions::list).post(actions::act))
        .route("/api/terminal", any(terminal::connect))
        .route("/api/requests/{id}", post(desk::decide))
        .route("/api/changes/{id}/undo", post(commands::undo_button))
        .route("/api/editing", put(desk::editing))
        .route(
            "/api/commands",
            post(commands::send).layer(DefaultBodyLimit::max(defaults::MAX_FILE_REQUEST)),
        )
        .merge(dashboards::router())
        .merge(plugins::router())
        .merge(live::router())
        .fallback(get(file))
        .layer(DefaultBodyLimit::max(defaults::MAX_REQUEST))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

/// Tells the server that the person is using the page, which keeps the session open.
async fn active(State(app): State<Arc<App>>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    app.session(&headers, true)?;
    Ok(Json(json!({ "ok": true })))
}

/// Who is signed in, and what this server has.
async fn capabilities(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, true)?;
    let container_logs = logs::may_read(&app, session.user.clone()).await;
    Ok(Json(json!({
        "ok": true,
        "user": session.user,
        "session": session.id,
        "timeout_minutes": app.config.current().session_timeout_minutes,
        "version": env!("CARGO_PKG_VERSION"),
        "system": app.system,
        "sources": app.hub.states(now()),
        "terminal": app.config.current().terminal,
        "container_logs": container_logs,
    })))
}

#[derive(Deserialize)]
struct MetricsQuery {
    name: String,
    from: u64,
    to: u64,
}

/// History of one metric as `[time, value]` pairs: every reading for the last hour, and
/// averages by the minute before that. For more than a day, averages by the quarter of an hour.
async fn metrics(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(query): Query<MetricsQuery>,
) -> Result<Json<Value>, ApiError> {
    app.session(&headers, false)?;
    let points = points(&app, &query.name, query.from, query.to).await?;
    Ok(Json(json!({ "ok": true, "points": points })))
}

fn metric_of(name: &str) -> Result<usize, ApiError> {
    METRICS.iter().position(|m| *m == name).ok_or_else(|| {
        ApiError::new(StatusCode::NOT_FOUND, "There is no metric with this name.")
            .field("name")
            .hint(&format!("Use one of: {}.", METRICS.join(", ")))
    })
}

fn no_history(error: String) -> ApiError {
    let words = "The history could not be read.";
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, words).hint(&error)
}

#[derive(Deserialize)]
struct DaysQuery {
    name: String,
    /// Milliseconds that the clock of the person is ahead of UTC.
    #[serde(default)]
    ahead: i64,
}

/// The average of one metric on each day of the last year, as `[day, value]` pairs. The day is
/// counted from 1970.
async fn days(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(query): Query<DaysQuery>,
) -> Result<Json<Value>, ApiError> {
    app.session(&headers, false)?;
    let name = METRICS[metric_of(&query.name)?];
    const DAY: i64 = 24 * 3_600_000;
    let ahead = query.ahead.clamp(-DAY, DAY);
    // Whole weeks before this one, whatever day it begins with.
    let from = now().saturating_sub(defaults::QUARTERS_KEPT_MS);
    let points = app.store.days(name, from, ahead).await;
    let points = points.map_err(no_history)?;
    Ok(Json(json!({ "ok": true, "points": points })))
}

/// The points of one metric between two times, oldest first.
async fn points(
    app: &App,
    name: &str,
    from: u64,
    to: u64,
) -> Result<Vec<(u64, Option<f64>)>, ApiError> {
    let index = metric_of(name)?;
    let fine: VecDeque<_> = app
        .hub
        .lines_after(from.saturating_sub(1))
        .into_iter()
        .filter(|line| line.at < to)
        .collect();
    let fine_from = fine.front().map_or(to, |line| line.at);
    let mut points: Vec<(u64, Option<f64>)> = Vec::new();
    if from < fine_from {
        // The minutes are kept for a day, and a page may ask for a little more than that.
        let stored = if to - from > defaults::HISTORY_KEPT_MS + defaults::QUARTER_MS {
            app.store
                .long_history(METRICS[index], from, fine_from)
                .await
        } else {
            app.store.history(METRICS[index], from, fine_from).await
        };
        let stored = stored.map_err(no_history)?;
        points.extend(stored.into_iter().map(|(at, value)| (at, Some(value))));
    }
    points.extend(fine.iter().map(|line| (line.at, line.values[index])));
    Ok(points)
}

#[derive(Deserialize)]
struct LogQuery {
    /// Only what this person did themselves. Without it, root sees what everyone did.
    #[serde(default)]
    mine: bool,
}

/// The newest action log lines this person may see.
async fn log(
    State(app): State<Arc<App>>,
    Query(query): Query<LogQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, false)?;
    let lines = if query.mine {
        app.store.own_log(&session.user, 100).await
    } else {
        app.store.log_for(&session.user, 100).await
    };
    let lines = lines.map_err(|error| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "The action log could not be read.",
        )
        .hint(&error)
    })?;
    Ok(Json(json!({ "ok": true, "lines": lines })))
}

/// Tells the root helper about settings that work, so that it falls back to the same ones as
/// this service after a mistake in the file.
pub async fn share_settings(app: Arc<App>) {
    let mut told = None;
    loop {
        let config = app.config.current();
        let new = !told.as_ref().is_some_and(|old| Arc::ptr_eq(old, &config));
        if new && app.config.problem().is_none() {
            match app.ways.helper.ask(&helper::Request::KeepSettings {}).await {
                Ok(helper::Answer::Kept) => told = Some(config),
                answer => {
                    eprintln!("the root helper did not keep the settings: {answer:?}");
                    tokio::time::sleep(Duration::from_secs(60)).await;
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Ends the session processes of people who are no longer signed in.
pub async fn end_sessions(app: Arc<App>) {
    // Nobody is signed in yet, so whatever runs is left over from before a restart.
    let mut left_over = true;
    let mut failed = false;
    loop {
        if let Ok(_gate) = app.signing_in.try_write() {
            let started = app.started.lock().unwrap().clone();
            let minutes = app.config.current().session_timeout_minutes;
            let gone = started
                .iter()
                .filter(|uid| !app.sessions.any_of(**uid) && !app.keys.any_of(**uid, minutes));
            let mut wanted: Vec<_> = gone.copied().map(Some).collect();
            if left_over && started.is_empty() {
                wanted.push(None);
            }
            let failed_before = std::mem::take(&mut failed);
            for uid in wanted {
                let answer = app
                    .ways
                    .helper
                    .ask(&helper::Request::EndSession { uid })
                    .await;
                if answer == Ok(helper::Answer::Ended) {
                    match uid {
                        Some(uid) => app.started.lock().unwrap().remove(&uid),
                        None => std::mem::take(&mut left_over),
                    };
                    continue;
                }
                failed = true;
                if !failed_before {
                    eprintln!("a session process still runs, trying again: {answer:?}");
                }
            }
        }
        let pause = if failed { 5 } else { 1 };
        tokio::time::sleep(Duration::from_secs(pause)).await;
    }
}

/// The start of the minute that `at` is in.
fn minute(at: u64) -> u64 {
    at - at % 60_000
}

/// Saves the averages of the minute that began at `saved_to`, once `time` is past it.
/// Returns the start of the next minute to save.
async fn save_minute(app: &App, saved_to: u64, time: u64) -> u64 {
    let this = minute(time);
    // Not "later than", so that saving goes on after the clock was set back.
    if this != saved_to {
        let mut lines = app.hub.lines_after(saved_to.saturating_sub(1));
        lines.retain(|line| line.at < saved_to + 60_000);
        let _ = app.store.add_minute(saved_to, averages(&lines)).await;
        let timeout = app.config.current().session_timeout_minutes;
        app.sessions.remove_old(time, timeout);
    }
    this
}

/// Takes a reading every two seconds, saves an average every minute, and notices changes to
/// the settings file. The two run apart, so a slow drive never delays a reading.
pub async fn keep_time(app: Arc<App>) {
    tokio::spawn(states::keep(app.clone()));
    tokio::spawn(alerts::keep(app.clone()));
    tokio::spawn(live::load(app.clone()));
    let saver = app.clone();
    tokio::spawn(async move {
        let mut saved_to = minute(now());
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            saver.config.refresh();
            saver.plugins.refresh();
            saved_to = save_minute(&saver, saved_to, now()).await;
        }
    });
    let mut tick = tokio::time::interval(defaults::READ_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        app.hub.collect(now());
    }
}

fn address_of(ConnectInfo(address): ConnectInfo<SocketAddr>) -> IpAddr {
    address.ip().to_canonical()
}

#[cfg(test)]
mod tests;
