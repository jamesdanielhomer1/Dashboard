//! Live tiles: whatever can send a web request fills them, with the token of the tile. A tile
//! belongs to one person, and the same address on two of their dashboards shows the same. A tile
//! can also ask a web address or run a script, while someone looks at it.

mod kinds;

use axum::{body::Bytes, extract::rejection::BytesRejection};
use serde::Serialize;
use serde_json::Map;
use tokio::sync::watch;

pub use kinds::KINDS;
use kinds::{Kind, Wrong};

use super::*;
use crate::{agents, sessions::random_hex};

/// One tile of one person.
#[derive(Clone, Debug, Deserialize, Serialize)]
struct Live {
    kind: String,
    data: Map<String, Value>,
    token: String,
    /// When what it shows began and ended.
    began: u64,
    ended: Option<u64>,
    /// When the last update came. Nothing if none ever did.
    updated: Option<u64>,
    /// When the script or address was asked whose answer it has.
    #[serde(default)]
    asked: u64,
    /// Why the script or address gave nothing, in place of an update.
    #[serde(default)]
    problem: Option<String>,
    /// Grows with every change.
    version: u64,
    /// When the last updates came.
    #[serde(skip)]
    lately: VecDeque<u64>,
}

impl Live {
    fn new(kind: &Kind) -> Self {
        Self {
            kind: kind.name.into(),
            data: Map::new(),
            token: new_token(),
            began: now(),
            ended: None,
            updated: None,
            asked: 0,
            problem: None,
            version: 0,
            lately: VecDeque::new(),
        }
    }

    fn view(&self) -> Value {
        json!({
            "kind": self.kind, "data": self.data, "began": self.began, "ended": self.ended,
            "updated": self.updated, "problem": self.problem,
        })
    }

    /// Refuses more than the tile and the page can bear.
    fn count(&mut self, time: u64) -> Result<(), ApiError> {
        let from = time.saturating_sub(defaults::LIVE_UPDATES_IN_MS);
        // A time in the future is from before the clock was set back.
        self.lately.retain(|at| (from..=time).contains(at));
        if self.lately.len() >= defaults::LIVE_UPDATES {
            let seconds = defaults::LIVE_UPDATES_IN_MS / 1000;
            let words = format!(
                "Too many updates. The limit is {} in {seconds} seconds.",
                defaults::LIVE_UPDATES
            );
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, &words).wait(seconds));
        }
        self.lately.push_back(time);
        Ok(())
    }

    fn apply(
        &mut self,
        update: Map<String, Value>,
        replace: bool,
        time: u64,
    ) -> Result<(), ApiError> {
        let kind = kind_of(&self.kind)?;
        let mut data = self.data.clone();
        kind.apply(&mut data, update, replace, time)
            .map_err(|Wrong { field, words }| {
                ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, &words).field(&field)
            })?;
        if json!(data).to_string().len() > defaults::MAX_LIVE_TILE {
            let most = defaults::MAX_LIVE_TILE / 1024;
            let words = format!("The tile is full. It keeps at most {most} KB.");
            return Err(ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, &words)
                .hint("Remove items, or clear a field with null."));
        }
        if replace || self.updated.is_none() {
            self.began = time;
        }
        self.ended = kinds::is_over(&data).then(|| self.ended.filter(|_| !replace).unwrap_or(time));
        self.updated = Some(time);
        self.problem = None;
        self.data = data;
        Ok(())
    }
}

fn new_token() -> String {
    format!("dt_{}", random_hex(24))
}

type Tiles = HashMap<(String, String), Live>;

/// The live tiles of everyone, by person and address.
pub struct Lives {
    tiles: Mutex<Tiles>,
    news: watch::Sender<()>,
}

impl Default for Lives {
    fn default() -> Self {
        Self {
            tiles: Mutex::default(),
            news: watch::channel(()).0,
        }
    }
}

/// What one page has: the version of each tile, by address.
pub type Known = HashMap<String, u64>;

impl Lives {
    pub fn news(&self) -> watch::Receiver<()> {
        self.news.subscribe()
    }

    /// The tiles that differ from what a page has, by address. One that is gone is null.
    pub fn changes(&self, user: &str, known: &mut Known) -> Option<Value> {
        let tiles = self.tiles.lock().unwrap();
        let mut changed = Map::new();
        known.retain(|address, _| {
            let there = tiles.contains_key(&(user.to_string(), address.clone()));
            if !there {
                changed.insert(address.clone(), Value::Null);
            }
            there
        });
        for ((_, address), live) in tiles.iter().filter(|((one, _), _)| one == user) {
            if known.insert(address.clone(), live.version) != Some(live.version) {
                changed.insert(address.clone(), live.view());
            }
        }
        (!changed.is_empty()).then(|| changed.into())
    }

    /// One tile or all of them, as an agent reads them.
    pub fn read(&self, user: &str, address: &str) -> Result<Value, ApiError> {
        let tiles = self.tiles.lock().unwrap();
        if address.is_empty() {
            let mine = tiles.iter().filter(|((one, _), _)| one == user);
            let mut all: Vec<_> = mine
                .map(|((_, address), live)| json!({ "address": address, "style": live.kind, "updated": live.updated }))
                .collect();
            all.sort_by_key(|one| one["address"].to_string());
            return Ok(json!({ "tiles": all }));
        }
        let live = tiles.get(&(user.into(), address.into()));
        live.map(Live::view).ok_or_else(not_there)
    }

    /// Whose token this is, and for which address.
    fn owner(&self, token: &str) -> Option<(String, String)> {
        // Comparing hashes says nothing about how much of a guess was right.
        let hash = agents::hash(token);
        let tiles = self.tiles.lock().unwrap();
        let found = tiles
            .iter()
            .find(|(_, live)| agents::hash(&live.token) == hash);
        found.map(|(key, _)| key.clone())
    }
}

fn not_there() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "There is no live tile with this address.",
    )
}

fn kind_of(name: &str) -> Result<&'static Kind, ApiError> {
    kinds::find(name).ok_or_else(|| {
        ApiError::new(StatusCode::BAD_REQUEST, "There is no such style.")
            .field("style")
            .hint(&format!("Use one of: {}.", kinds::names()))
    })
}

/// Small letters, digits and dashes.
pub fn is_address(text: &str) -> bool {
    let good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    (1..=40).contains(&text.len()) && text.chars().all(good)
}

/// Changes a tile, tells the pages and saves it. `kind` makes a tile that is not there.
async fn change<T>(
    app: &App,
    user: &str,
    address: &str,
    kind: Option<&Kind>,
    change: impl FnOnce(&mut Live) -> Result<T, ApiError>,
) -> Result<(T, Live), ApiError> {
    let key = (user.to_string(), address.to_string());
    let (answer, live) = {
        let mut tiles = app.lives.tiles.lock().unwrap();
        let mut live = match (tiles.get(&key), kind) {
            (Some(live), _) => live.clone(),
            (None, None) => return Err(not_there()),
            (None, Some(_)) if !is_address(address) => {
                let words = "An address has small letters, digits and dashes, at most 40.";
                return Err(ApiError::new(StatusCode::BAD_REQUEST, words).field("address"));
            }
            (None, Some(kind)) => {
                let mine = tiles.keys().filter(|(one, _)| one == user).count();
                if mine >= defaults::MOST_LIVE_TILES {
                    let words =
                        format!("You already have {} live tiles.", defaults::MOST_LIVE_TILES);
                    return Err(ApiError::new(StatusCode::CONFLICT, &words)
                        .hint("The command forget ADDRESS removes one."));
                }
                Live::new(kind)
            }
        };
        let answer = change(&mut live);
        if let Err(error) = answer {
            // Refused updates count too.
            if let Some(old) = tiles.get_mut(&key) {
                old.lately = live.lately;
            }
            return Err(error);
        }
        live.version = now().max(live.version + 1);
        tiles.insert(key, live.clone());
        (answer?, live)
    };
    app.lives.news.send_replace(());
    // Without the database it still works, and the page says that nothing is saved.
    if let Ok(text) = serde_json::to_string(&live) {
        let _ = app.store.save_live(user, address, text, live.version).await;
    }
    Ok((answer, live))
}

/// Reads what was saved, once the program starts.
pub async fn load(app: Arc<App>) {
    let saved = loop {
        match app.store.lives().await {
            Ok(saved) => break saved,
            Err(_) => tokio::time::sleep(Duration::from_secs(60)).await,
        }
    };
    let mut tiles = app.lives.tiles.lock().unwrap();
    for (user, address, text) in saved {
        if let Ok(live) = serde_json::from_str(&text) {
            tiles.entry((user, address)).or_insert(live);
        }
    }
    drop(tiles);
    app.lives.news.send_replace(());
}

fn update_of(body: &[u8]) -> Result<Map<String, Value>, ApiError> {
    match serde_json::from_slice(body) {
        Ok(Value::Object(update)) => Ok(update),
        Ok(_) => Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "Send a JSON object.",
        )),
        Err(error) => Err(
            ApiError::new(StatusCode::BAD_REQUEST, "This is not valid JSON.")
                .hint(&error.to_string()),
        ),
    }
}

/// Puts an update into a tile. `kind` makes one that is not there yet.
pub async fn push(
    app: &App,
    user: &str,
    address: &str,
    kind: Option<&str>,
    body: &[u8],
    replace: bool,
) -> Result<(), ApiError> {
    let kind = kind.map(kind_of).transpose()?;
    if body.len() > defaults::MAX_LIVE_UPDATE {
        return Err(too_large());
    }
    let send = |live: &mut Live| {
        let time = now();
        live.count(time)?;
        if kind.is_some_and(|kind| kind.name != live.kind) {
            let words = format!("This tile has the style {}.", live.kind);
            return Err(ApiError::new(StatusCode::CONFLICT, &words)
                .hint("Forget it first, or leave the style out."));
        }
        live.apply(update_of(body)?, replace, time)
    };
    change(app, user, address, kind, send).await?;
    Ok(())
}

/// Throws away what a tile has, and its token.
pub async fn forget(app: &App, user: &str, address: &str) -> Result<(), ApiError> {
    let key = (user.to_string(), address.to_string());
    let gone = app.lives.tiles.lock().unwrap().remove(&key);
    gone.ok_or_else(not_there)?;
    app.lives.news.send_replace(());
    let _ = app.store.forget_live(user, address).await;
    Ok(())
}

fn too_large() -> ApiError {
    let most = defaults::MAX_LIVE_UPDATE / 1024;
    let words = format!("An update can be at most {most} KB.");
    ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, &words)
}

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route(
            "/api/tiles/{address}",
            get(look).patch(receive).put(receive),
        )
        .route("/api/live/{address}", post(open))
        .route("/api/live/{address}/token", post(replace_token))
        .route("/api/live/{address}/send", post(send).put(send))
        .route("/api/live/{address}/answer", post(answer))
        .route("/api/live/{address}/run", post(run))
        .route("/api/live/{address}/page", get(page))
        .layer(DefaultBodyLimit::max(defaults::MAX_LIVE_UPDATE))
}

type Answer = Result<Json<Value>, ApiError>;
type Body = Result<Bytes, BytesRejection>;

/// The person whose tile it is, if the request has the token of exactly this tile.
fn sender(app: &App, headers: &HeaderMap, address: &str) -> Result<String, ApiError> {
    let owner = keys::key_of(headers).and_then(|token| app.lives.owner(token));
    let allowed = &app.config.current().allowed_users;
    match owner {
        Some((user, own)) if own == address && rules::may_sign_in(allowed, &user) => Ok(user),
        Some((_, own)) if own != address => Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "This token is for another tile.",
        )),
        _ => Err(
            ApiError::new(StatusCode::UNAUTHORIZED, "This token does not work.").hint(
                "Send it as Authorization: Bearer TOKEN. The tile shows its token behind its address.",
            ),
        ),
    }
}

/// `PATCH` changes what is sent, `PUT` starts again.
async fn receive(
    State(app): State<Arc<App>>,
    Path(address): Path<String>,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Answer {
    let user = sender(&app, &headers, &address)?;
    let body = body.map_err(|_| too_large())?;
    push(&app, &user, &address, None, &body, method == Method::PUT).await?;
    Ok(Json(json!({ "ok": true })))
}

/// What a tile has now, such as the answers to its questions.
async fn look(
    State(app): State<Arc<App>>,
    Path(address): Path<String>,
    headers: HeaderMap,
) -> Answer {
    let user = sender(&app, &headers, &address)?;
    let mut view = app.lives.read(&user, &address)?;
    view["ok"] = true.into();
    Ok(Json(view))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Opening {
    style: String,
    /// Throws away what was sent for another style.
    #[serde(default)]
    again: bool,
}

/// What a person needs to send updates. Makes the tile if it is not there.
async fn open(
    State(app): State<Arc<App>>,
    Path(address): Path<String>,
    headers: HeaderMap,
    Json(wanted): Json<Opening>,
) -> Answer {
    let (_, session) = app.session(&headers, true)?;
    let kind = kind_of(&wanted.style)?;
    let known = {
        let key = (session.user.clone(), address.clone());
        let tiles = app.lives.tiles.lock().unwrap();
        tiles.get(&key).cloned()
    };
    let live = match known {
        // One that nothing was sent to takes any style.
        Some(live) if live.kind == kind.name || !(wanted.again || live.updated.is_none()) => live,
        _ => {
            let restyle = |live: &mut Live| {
                let token = std::mem::take(&mut live.token);
                *live = Live {
                    token,
                    version: live.version,
                    ..Live::new(kind)
                };
                Ok(())
            };
            change(&app, &session.user, &address, Some(kind), restyle)
                .await?
                .1
        }
    };
    let kind = kind_of(&live.kind)?;
    Ok(Json(json!({
        "ok": true, "token": live.token, "style": kind.name, "label": kind.label,
        "example": kind.example, "fields": kind.described(),
    })))
}

async fn write_down(
    app: &App,
    session: &Session,
    from: ConnectInfo<SocketAddr>,
    words: &str,
    about: &str,
) -> Result<(), ApiError> {
    let from = address_of(from).to_string();
    let line = app
        .store
        .log_start(&session.user, "person", &from, words, about)
        .await;
    let words = "The action log cannot be written, so nothing was done.";
    let line =
        line.map_err(|error| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, words).hint(&error))?;
    let _ = app.store.log_finish(line, "ok").await;
    Ok(())
}

async fn replace_token(
    State(app): State<Arc<App>>,
    connection: ConnectInfo<SocketAddr>,
    Path(address): Path<String>,
    headers: HeaderMap,
) -> Answer {
    let (_, session) = app.session(&headers, true)?;
    app.lives.read(&session.user, &address)?;
    write_down(
        &app,
        &session,
        connection,
        "replace the token of a tile",
        &address,
    )
    .await?;
    let (_, live) = change(&app, &session.user, &address, None, |live| {
        live.token = new_token();
        Ok(())
    })
    .await?;
    Ok(Json(json!({ "ok": true, "token": live.token })))
}

/// The same as `receive`, for the person on the page.
async fn send(
    State(app): State<Arc<App>>,
    Path(address): Path<String>,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Answer {
    let (_, session) = app.session(&headers, true)?;
    let body = body.map_err(|_| too_large())?;
    let replace = method == Method::PUT;
    push(&app, &session.user, &address, None, &body, replace).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chosen {
    question: String,
    /// The place of the answer among the options.
    option: usize,
}

/// A person answers a question. Whoever asked finds the answer when it looks.
async fn answer(
    State(app): State<Arc<App>>,
    connection: ConnectInfo<SocketAddr>,
    Path(address): Path<String>,
    headers: HeaderMap,
    Json(chosen): Json<Chosen>,
) -> Answer {
    let (_, session) = app.session(&headers, true)?;
    let user = session.user.clone();
    let choose = |live: &mut Live| {
        let questions = live.data.get_mut("questions").and_then(Value::as_array_mut);
        let question = questions
            .into_iter()
            .flatten()
            .find(|one| one["id"] == *chosen.question)
            .filter(|one| one["answer"].is_null())
            .ok_or_else(|| {
                ApiError::new(StatusCode::CONFLICT, "This question is no longer open.")
            })?;
        let option = question["options"].get(chosen.option).cloned();
        let option = option.ok_or_else(|| {
            ApiError::new(StatusCode::BAD_REQUEST, "There is no such answer.").field("option")
        })?;
        question["answer"] = option.clone();
        question["by"] = user.into();
        Ok(option)
    };
    let (option, _) = change(&app, &session.user, &address, None, choose).await?;
    let said = option
        .as_str()
        .map_or_else(|| option.to_string(), Into::into);
    let about = format!("{address}: {said}");
    // It is answered by now, so a full disk does not take that back.
    let _ = write_down(&app, &session, connection, "answer a question", &about).await;
    Ok(Json(json!({ "ok": true, "answer": option })))
}

/// Asks the web address or runs the script of a tile, and puts what it says into the tile.
async fn run(
    State(app): State<Arc<App>>,
    Path(address): Path<String>,
    headers: HeaderMap,
    Json(wanted): Json<Running>,
) -> Answer {
    let (_, session) = app.session(&headers, false)?;
    let kind = kind_of(&wanted.style)?;
    let Some(last) = scripts::answer(&app, &session, &wanted.what).await? else {
        return Ok(Json(json!({ "ok": true, "held": true })));
    };
    let said = match last.ended {
        Ok(ran) if ran.text.len() > defaults::MAX_LIVE_UPDATE => Err(format!(
            "It said more than {} KB.",
            defaults::MAX_LIVE_UPDATE / 1024
        )),
        Ok(ran) if ran.code == Some(0) => kinds::read(kind, &ran.text),
        Ok(ran) => Err(match ran.errors.trim() {
            "" => format!("It ended with error {}.", ran.code.unwrap_or(-1)),
            errors => errors.chars().take(300).collect(),
        }),
        Err(error) => Err(error),
    };
    let put = |live: &mut Live| {
        // One that nothing worked for yet takes any style.
        if live.updated.is_none() && live.kind != kind.name {
            (live.kind, live.asked) = (kind.name.into(), 0);
        }
        // Another page may have brought this answer already.
        if live.asked >= last.began || live.kind != kind.name {
            return Ok(());
        }
        live.asked = last.began;
        let sent = said.and_then(|update| {
            let words = |error: ApiError| error.body["error"].as_str().unwrap_or_default().into();
            live.apply(update, false, now()).map_err(words)
        });
        live.problem = sent.err();
        Ok(())
    };
    change(&app, &session.user, &address, Some(kind), put).await?;
    Ok(Json(json!({ "ok": true, "at": last.began })))
}

#[derive(Deserialize)]
struct Running {
    style: String,
    #[serde(flatten)]
    what: scripts::Wanted,
}

/// Its own HTML runs apart from everything: no cookies, no network, and no way to the page
/// around it.
const PAGE_POLICY: &str = "sandbox allow-scripts; default-src 'none'; \
     script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src 'self'; \
     form-action 'none'; base-uri 'none'; frame-ancestors 'self'";

/// The colours come after the # in the address, so that they need no check here.
const PAGE_START: &str = r#"<!doctype html><meta charset="utf-8"><style>
@font-face { font-family: "Hanken Grotesk"; src: url("/fonts/hanken-grotesk.woff2") format("woff2"); font-weight: 100 900; }
body { margin: 0; font: 14px/1.5 var(--font); color: var(--text); background: transparent; }
a { color: var(--link); } progress, input { accent-color: var(--text); }
</style><script>for (const [name, value] of new URLSearchParams(location.hash.slice(1))) document.documentElement.style.setProperty(name, value);</script>
"#;

/// What a tile with custom HTML shows, for its frame.
async fn page(
    State(app): State<Arc<App>>,
    Path(address): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (_, session) = app.session(&headers, false)?;
    let view = app.lives.read(&session.user, &address)?;
    let own = view["data"]["html"].as_str().unwrap_or_default();
    Ok((
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CONTENT_SECURITY_POLICY, PAGE_POLICY),
        ],
        format!("{PAGE_START}{own}"),
    )
        .into_response())
}
