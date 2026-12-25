//! Plugins: their pages, and passing requests on to their programs. The dashboard says who is
//! asking; a page cannot. A plugin that fails gives an error here and nothing else notices.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use plugin_kit::Caller;

use super::*;
use crate::{
    act,
    plugins::{
        client,
        manifest::{Manifest, Permission, is_file_name},
    },
};

/// A page of a plugin gets no cookies, no network, and no way to reach the page around it
/// except through messages, also when someone opens its address by itself.
const PAGE_POLICY: &str = "sandbox allow-scripts allow-forms; default-src 'none'; \
     script-src 'self'; style-src 'self'; img-src 'self' data: blob:; font-src 'self'; \
     form-action 'none'; base-uri 'none'; frame-ancestors 'self'";

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/api/plugins", get(list))
        .route("/api/plugins/review", post(review))
        .route("/api/plugins/agree", post(agree))
        .route("/api/plugins/{id}/ask", post(ask))
        .route("/api/plugins/{id}/tile", post(tile))
        .route("/api/plugins/{id}/events", any(events))
        .route("/plugins/{id}/{*file}", get(file))
        .layer(DefaultBodyLimit::max(defaults::MAX_FILE_REQUEST))
}

type Answer = Result<Json<Value>, ApiError>;

async fn list(State(app): State<Arc<App>>, headers: HeaderMap) -> Answer {
    let (_, session) = app.session(&headers, false)?;
    let plugins = app.plugins.list_for(&session.user);
    Ok(Json(json!({ "ok": true, "plugins": plugins })))
}

/// What people agreed to, by their number and the folder: the permissions and the mark of what
/// they read. A plugin is only added with it.
#[derive(Default)]
pub struct Agreed(Mutex<HashMap<(u32, String), (u64, String)>>);

impl Agreed {
    fn put(&self, uid: u32, folder: &str, what: String) {
        let mut all = self.0.lock().unwrap();
        all.retain(|_, (at, _)| now() < *at + defaults::ACTIONS_KEPT_MS);
        all.insert((uid, folder.into()), (now(), what));
    }

    /// It stays for a while, because sudo may still ask for a password.
    pub fn take(&self, uid: u32, folder: &str) -> Option<String> {
        let all = self.0.lock().unwrap();
        let (at, what) = all.get(&(uid, folder.to_string()))?;
        (now() < at + defaults::ACTIONS_KEPT_MS).then(|| what.clone())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    folder: String,
}

async fn look_at(
    app: &App,
    uid: u32,
    folder: String,
) -> Result<(String, Manifest, String), ApiError> {
    let cannot = |error: &str| {
        ApiError::new(StatusCode::BAD_REQUEST, "This folder cannot be added.")
            .field("folder")
            .hint(error)
    };
    match app.act.ask(uid, &act::Request::Plugin { folder }).await {
        Ok(act::Answer::Plugin {
            folder,
            manifest,
            mark,
        }) => Ok((folder, *manifest, mark)),
        Ok(act::Answer::Failed { error }) => Err(cannot(&error)),
        Ok(_) => Err(cannot("your own process answered something else")),
        Err(error) => Err(cannot(&error)),
    }
}

/// What a plugin says about itself, for a person to read. Changes nothing.
async fn review(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(wanted): Json<Review>,
) -> Answer {
    let (_, session) = app.session(&headers, true)?;
    let (folder, manifest, mark) = look_at(&app, session.uid, wanted.folder).await?;
    let here = app.plugins.has(&manifest.id);
    let suggested = app.plugins.suggested(&manifest);
    Ok(Json(
        json!({ "ok": true, "folder": folder, "plugin": manifest, "mark": mark, "here": here,
            "suggested": suggested }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Agree {
    folder: String,
    mark: String,
    allowed: Vec<Permission>,
}

/// Remembers what a person allows. The action plugin.add then needs their sudo.
async fn agree(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(wanted): Json<Agree>,
) -> Answer {
    let (_, session) = app.session(&headers, true)?;
    let (folder, _, mark) = look_at(&app, session.uid, wanted.folder).await?;
    if mark != wanted.mark {
        let words = "Its plugin.yaml changed after you read it.";
        return Err(ApiError::new(StatusCode::CONFLICT, words).hint("Look at it again."));
    }
    let names: Vec<_> = wanted.allowed.iter().map(|p| p.name()).collect();
    let names = if names.is_empty() {
        "none".into()
    } else {
        names.join(",")
    };
    app.agreed
        .put(session.uid, &folder, format!("{names} {mark}"));
    Ok(Json(json!({ "ok": true })))
}

fn not_yours() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "You cannot use this plugin.")
        .hint("It is off, not on this server, or not for you. See: sudo mainlib plugin list")
}

fn program_of(app: &App, id: &str, session: &Session) -> Result<(Manifest, PathBuf), ApiError> {
    let good = app
        .plugins
        .for_person(id, &session.user)
        .ok_or_else(not_yours)?;
    if good.0.program.is_none() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "This plugin has no program.",
        ));
    }
    let socket = app.plugins.places.socket_of(id, session.uid);
    Ok((good.0.clone(), socket))
}

fn unreachable(name: &str, error: &str) -> ApiError {
    let words = format!("{name} could not be reached.");
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, &words).hint(&format!(
        "{error}. If it stays, look at: journalctl -u 'mainlib-plugin-*'"
    ))
}

/// Gives the program's own answer. Its refusals look like those of the dashboard.
async fn pass_on(
    name: &str,
    socket: &std::path::Path,
    session: &Session,
    request: Value,
) -> Answer {
    let caller = Caller::person(&session.user);
    let answer = client::ask(socket, caller, request, defaults::PLUGIN_ANSWER_TIME).await;
    let answer = answer.map_err(|error| unreachable(name, &error))?;
    if answer["ok"] == true {
        return Ok(Json(answer));
    }
    Err(ApiError {
        status: StatusCode::BAD_REQUEST,
        body: answer,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    request: Value,
}

/// A request from the plugin's page. One with `do` changes something, so it is written to the
/// action log before it is passed on.
async fn ask(
    State(app): State<Arc<App>>,
    who: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(Ask { request }): Json<Ask>,
) -> Answer {
    // Pages also ask by themselves, so this does not count as the person being active.
    let (_, session) = app.session(&headers, false)?;
    let (manifest, socket) = program_of(&app, &id, &session)?;
    let Some(action) = request["do"].as_str() else {
        return pass_on(&manifest.name, &socket, &session, request).await;
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.');
    let action: String = action.chars().filter(|c| plain(*c)).take(40).collect();
    let target = request["id"].as_str().unwrap_or_default();
    let target: String = target.chars().filter(|c| plain(*c)).take(60).collect();
    let from = address_of(who).to_string();
    let entry = app
        .store
        .log_start(
            &session.user,
            "person",
            &from,
            &format!("{}: {action}", manifest.name),
            &target,
        )
        .await
        .map_err(|error| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "This cannot be written to the action log, so it was not done.",
            )
            .hint(&error)
        })?;
    let answer = pass_on(&manifest.name, &socket, &session, request).await;
    let result = match &answer {
        Ok(_) => "ok".to_string(),
        Err(error) => {
            let words = error.body["error"].as_str().unwrap_or("failed");
            words.chars().take(200).collect()
        }
    };
    let _ = app.store.log_finish(entry, &result).await;
    answer
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TileQuery {
    tile: String,
    /// The tile's settings, as they are in the dashboard file.
    settings: Value,
}

/// What a tile shows now.
async fn tile(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(query): Json<TileQuery>,
) -> Answer {
    let (_, session) = app.session(&headers, false)?;
    let good = app.plugins.for_person(&id, &session.user);
    let good = good.ok_or_else(not_yours)?;
    if !good.1.allowed.contains(&Permission::Tiles)
        || !good.0.tiles.iter().any(|t| t.kind == query.tile)
    {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "This plugin does not fill a tile with this name.",
        )
        .field("tile"));
    }
    let (manifest, socket) = program_of(&app, &id, &session)?;
    let request = json!({ "tile": query.tile, "settings": query.settings });
    pass_on(&manifest.name, &socket, &session, request).await
}

#[derive(Deserialize)]
struct Since {
    #[serde(default)]
    since: u64,
}

/// What happens in a plugin, as it happens.
async fn events(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(Since { since }): Query<Since>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let (token, session) = app.session(&headers, false)?;
    let (manifest, socket) = program_of(&app, &id, &session)?;
    let busy = || {
        ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "This plugin is open in too many places.",
        )
        .hint("Close some of its tabs.")
    };
    let place = {
        let mut open = app.plugin_pages.lock().unwrap();
        let places = open
            .entry((id.clone(), session.uid))
            .or_insert_with(|| Arc::new(Semaphore::new(defaults::PLUGIN_PAGES)));
        places.clone().try_acquire_owned().map_err(|_| busy())?
    };
    let lines = client::events(&socket, Caller::person(&session.user), since).await;
    let mut lines = lines.map_err(|error| unreachable(&manifest.name, &error))?;
    Ok(upgrade.max_message_size(1024).on_upgrade(move |socket| {
        async move {
            let _place = place;
            // Reading a line must not be cut short, so it has a task of its own.
            let (send, mut events) = tokio::sync::mpsc::channel(32);
            let reader = tokio::spawn(async move {
                while let Some(line) = lines.next().await {
                    if send.send(line).await.is_err() {
                        return;
                    }
                }
            });
            // An error means that the page went away.
            let _ = forward(&app, &token, &id, &mut events, socket).await;
            reader.abort();
        }
    }))
}

async fn forward(
    app: &App,
    token: &str,
    id: &str,
    events: &mut tokio::sync::mpsc::Receiver<String>,
    mut socket: WebSocket,
) -> Result<(), ()> {
    let mut check = tokio::time::interval(defaults::READ_EVERY);
    loop {
        tokio::select! {
            line = events.recv() => {
                let text = line.ok_or(())?;
                let sent = socket.send(Message::text(text));
                match tokio::time::timeout(defaults::SEND_TIMEOUT, sent).await {
                    Ok(Ok(())) => {}
                    _ => return Err(()),
                }
            }
            // Rights can end while the page is open.
            _ = check.tick() => {
                let config = app.config.current();
                let session = app.sessions.check(token, now(), &config, false).ok_or(())?;
                app.plugins.for_person(id, &session.user).ok_or(())?;
            }
            message = socket.recv() => match message {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return Err(()),
                Some(Ok(_)) => tokio::time::sleep(Duration::from_millis(100)).await,
            },
        }
    }
}

fn type_of(name: &str) -> Option<&'static str> {
    Some(match name.rsplit_once('.')?.1 {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        _ => return None,
    })
}

/// A web file of a plugin. The sandbox keeps cookies away from its requests, so these files
/// are open to anyone who can reach the dashboard, like the dashboard's own.
async fn file(State(app): State<Arc<App>>, Path((id, file)): Path<(String, String)>) -> Response {
    let missing = || {
        ApiError::new(StatusCode::NOT_FOUND, "There is nothing at this address.").into_response()
    };
    let safe = file.split('/').all(is_file_name);
    let (Some(_), Some(kind), true) = (app.plugins.switched_on(&id), type_of(&file), safe) else {
        return missing();
    };
    let path = app.plugins.places.files.join(&id).join("web").join(&file);
    let content = tokio::task::spawn_blocking(move || std::fs::read(path)).await;
    let Ok(Ok(content)) = content else {
        return missing();
    };
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "no-cache"),
            (header::CONTENT_SECURITY_POLICY, PAGE_POLICY),
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        ],
        content,
    )
        .into_response()
}
