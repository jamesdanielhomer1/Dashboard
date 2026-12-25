//! Joins a page to a terminal of the person. What is typed is never written down; the action
//! log only says when a terminal was opened and closed.

use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade, rejection::WebSocketUpgradeRejection},
    response::Response,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;
use crate::{act, terminal};

pub async fn connect(
    State(app): State<Arc<App>>,
    connection: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(wanted): Query<terminal::Wanted>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Result<Response, ApiError> {
    let (token, session) = app.session(&headers, true)?;
    if !app.config.current().terminal {
        return Err(
            ApiError::new(StatusCode::FORBIDDEN, "The terminal is switched off.")
                .hint("It can be switched on with terminal: true in /etc/mainlib/config.yaml."),
        );
    }
    if !wanted.is_good() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "There is no such container or virtual machine.",
        )
        .field("container"));
    }
    let upgrade = upgrade.map_err(|_| {
        ApiError::new(
            StatusCode::UPGRADE_REQUIRED,
            "A terminal needs a live connection.",
        )
        .hint("Connect with a WebSocket.")
    })?;
    let room = app.terminals.clone().try_acquire_owned().map_err(|_| {
        ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many terminals are open.",
        )
        .hint("Close one, then try again.")
    })?;
    let from = address_of(connection).to_string();
    let target = wanted.container.as_ref().or(wanted.vm.as_ref());
    let target = target.cloned().unwrap_or_default();
    let line = app
        .store
        .log_start(&session.user, "person", &from, "open a terminal", &target)
        .await;
    let line = line.map_err(|error| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "No terminal was opened, because it could not be written to the action log.",
        )
        .hint(&error)
    })?;
    Ok(upgrade
        .max_message_size(defaults::MOST_TYPED + 1)
        .on_upgrade(move |mut socket| async move {
            let _room = room;
            let ended = join(&app, &token, session.uid, wanted, &mut socket).await;
            if let Err(error) = &ended {
                let _ = send(&mut socket, error.as_bytes()).await;
            }
            let _ = socket.send(Message::Close(None)).await;
            let words = ended.map_or_else(|error| format!("failed: {error}"), |()| "closed".into());
            let _ = app.store.log_finish(line, &words).await;
        }))
}

async fn send(socket: &mut WebSocket, bytes: &[u8]) -> Result<(), ()> {
    let sent = socket.send(Message::binary(bytes.to_vec()));
    match tokio::time::timeout(defaults::SEND_TIMEOUT, sent).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(()),
    }
}

async fn join(
    app: &App,
    token: &str,
    uid: u32,
    wanted: terminal::Wanted,
    socket: &mut WebSocket,
) -> Result<(), String> {
    let request = act::Request::Terminal(wanted);
    let mut stream = app.act.open(uid, &request).await.map_err(|error| {
        format!("The terminal cannot be reached: {error}. Signing in again may help.")
    })?;
    let mut buffer = vec![0; 32 * 1024];
    let mut look = tokio::time::interval(Duration::from_secs(2));
    loop {
        tokio::select! {
            read = stream.read(&mut buffer) => {
                let count = read.unwrap_or(0);
                if count == 0 || send(socket, &buffer[..count]).await.is_err() {
                    return Ok(());
                }
            }
            _ = look.tick() => {
                let config = app.config.current();
                let signed_in = app.sessions.check(token, now(), &config, false).is_some();
                if !signed_in || !config.terminal {
                    return Ok(());
                }
            }
            message = socket.recv() => {
                // Text is a new size, and the rest was typed.
                let piece = match message {
                    Some(Ok(Message::Binary(typed))) => terminal::piece(b'i', &typed),
                    Some(Ok(Message::Text(size))) => terminal::piece(b's', size.as_bytes()),
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                    _ => return Ok(()),
                };
                let written = tokio::time::timeout(defaults::SEND_TIMEOUT, stream.write_all(&piece));
                if !matches!(written.await, Ok(Ok(()))) {
                    return Ok(());
                }
            }
        }
    }
}
