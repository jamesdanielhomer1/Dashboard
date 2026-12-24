//! Follows one log for a page. The journal comes from the person's session process, so they
//! see what Linux lets them see. The logs of containers come from the watcher.

use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    response::Response,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};

use super::*;
use crate::{
    logs::{Line, Log},
    session, watch,
};

const NOT_YOURS: &str = "Container logs can hold private things. To see them, ask an administrator to add you to the group docker.";

#[derive(Deserialize)]
pub struct Wanted {
    /// `all`, `kernel`, `service:NAME` or `container:NAME`.
    of: String,
}

pub async fn connect(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(wanted): Query<Wanted>,
    upgrade: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Result<Response, ApiError> {
    let (token, session) = app.session(&headers, false)?;
    let Some(log) = Log::parse(&wanted.of) else {
        return Err(
            ApiError::new(StatusCode::BAD_REQUEST, "There is no such log.")
                .field("of")
                .hint("Use all, kernel, service:NAME or container:NAME."),
        );
    };
    let upgrade = upgrade.map_err(|_| {
        ApiError::new(
            StatusCode::UPGRADE_REQUIRED,
            "A log needs a live connection.",
        )
        .hint("Connect with a WebSocket.")
    })?;
    let room = app.logs.clone().try_acquire_owned().map_err(|_| {
        ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many logs are open.")
            .hint("Close some log tiles, then try again.")
    })?;
    Ok(upgrade
        .max_message_size(1024)
        .on_upgrade(move |mut socket| async move {
            let _room = room;
            // Said as a line, because a browser does not tell the page why it was refused.
            if matches!(log, Log::Container(_)) && !may_read(&app, session.user).await {
                let _ = send(&mut socket, &[Line::end(NOT_YOURS)]).await;
                return;
            }
            if let Err(error) = follow(&app, &token, session.uid, log, &mut socket).await {
                let _ = send(&mut socket, &[Line::note(&error)]).await;
            }
        }))
}

/// Asks Linux each time, so that a change of groups counts at once.
pub(super) async fn may_read(app: &App, user: String) -> bool {
    let groups_of = app.ways.groups_of;
    let look = move || rules::may_read_container_logs(&user, &groups_of(&user));
    tokio::task::spawn_blocking(look).await.unwrap_or(false)
}

async fn open(app: &App, uid: u32, log: Log, ends: bool) -> std::io::Result<UnixStream> {
    let (socket, mut request) = match log {
        Log::Container(container) => {
            let lines = defaults::LOG_LINES;
            let request = watch::Request::Log {
                container,
                lines,
                ends,
            };
            (app.ways.watcher.clone(), serde_json::to_vec(&request)?)
        }
        log => {
            let request = session::Request::Log { log, ends };
            let socket = session::socket(&app.ways.files.folder, uid);
            (socket, serde_json::to_vec(&request)?)
        }
    };
    let mut stream = UnixStream::connect(socket).await?;
    request.push(b'\n');
    stream.write_all(&request).await?;
    Ok(stream)
}

async fn send(socket: &mut WebSocket, lines: &[Line]) -> Result<(), String> {
    let text = serde_json::to_string(lines).map_err(|e| e.to_string())?;
    let sent = tokio::time::timeout(defaults::SEND_TIMEOUT, socket.send(Message::text(text)));
    match sent.await {
        Ok(Ok(())) => Ok(()),
        _ => Err("the page is gone".into()),
    }
}

/// The newest lines of a log, for a command.
pub async fn last_lines(app: &App, user: &str, uid: u32, log: Log) -> Result<Vec<Line>, ApiError> {
    if matches!(log, Log::Container(_)) && !may_read(app, user.into()).await {
        return Err(ApiError::new(StatusCode::FORBIDDEN, NOT_YOURS));
    }
    let stream = open(app, uid, log, true).await.map_err(|error| {
        let words = "This log cannot be reached.";
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, words).hint(&error.to_string())
    })?;
    let mut lines = BufReader::new(stream);
    let mut found = Vec::new();
    let until = tokio::time::Instant::now() + defaults::LAST_LINES_TIME;
    while found.len() < defaults::MOST_LOG_LINES as usize {
        let mut line = Vec::new();
        let mut limited = (&mut lines).take(4 * defaults::LONGEST_LOG_LINE as u64);
        match tokio::time::timeout_at(until, limited.read_until(b'\n', &mut line)).await {
            Ok(Ok(1..)) => found.extend(serde_json::from_slice::<Line>(&line).ok()),
            Ok(_) => break,
            // Part of a log would look like all of it.
            Err(_) => {
                let words = "The log takes too long to read.";
                return Err(ApiError::new(StatusCode::GATEWAY_TIMEOUT, words)
                    .hint("Try again. The server may be busy."));
            }
        }
    }
    Ok(found)
}

/// Passes lines on, those that come together in one message. An error is told to the page.
async fn follow(
    app: &App,
    token: &str,
    uid: u32,
    log: Log,
    socket: &mut WebSocket,
) -> Result<(), String> {
    let stream = open(app, uid, log, false).await.map_err(|error| {
        format!("This log cannot be reached: {error}. Signing in again may help.")
    })?;
    let mut lines = BufReader::new(stream);
    let mut line = Vec::new();
    let mut waiting: Vec<Line> = Vec::new();
    let mut look = tokio::time::interval(Duration::from_secs(5));
    loop {
        let mut limited = (&mut lines).take(4 * defaults::LONGEST_LOG_LINE as u64);
        tokio::select! {
            // What it read so far stays in `line` if something else comes first.
            read = limited.read_until(b'\n', &mut line) => {
                if read.map_err(|e| e.to_string())? == 0 {
                    return send(socket, &waiting).await;
                }
                waiting.extend(serde_json::from_slice::<Line>(&line).ok());
                line.clear();
                let more = lines.buffer().contains(&b'\n');
                if !more || waiting.len() >= 500 {
                    send(socket, &waiting).await?;
                    waiting.clear();
                }
            }
            _ = look.tick() => {
                if app.sessions.check(token, now(), &app.config.current(), false).is_none() {
                    return Ok(());
                }
            }
            message = socket.recv() => match message {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return Ok(()),
                Some(Ok(_)) => tokio::time::sleep(Duration::from_millis(100)).await,
            },
        }
    }
}
