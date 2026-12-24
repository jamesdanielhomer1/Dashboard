//! Signing in and out, and the list of places where you are signed in.

use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
};

use axum::{
    Json,
    extract::{ConnectInfo, Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, App, COOKIE, actions::Asker, address_of, header_text};
use crate::{
    helper::{Answer, Request, uid_of},
    now,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Login {
    user: String,
    password: String,
}

/// The part of an address that belongs to one person. For IPv6 that is a whole /64 network.
fn person_at(address: IpAddr) -> String {
    match address {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => format!("{:x?}", &v6.segments()[..4]),
    }
}

pub fn locked(milliseconds: u64) -> ApiError {
    ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many tries.")
        .hint("Wait until the lock ends, then try again.")
        .wait(milliseconds.div_ceil(1000))
}

pub fn busy() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "The server cannot check passwords right now.",
    )
    .hint("Try again in a moment. If it stays, look at: journalctl -u 'mainlib*'")
}

pub async fn login(
    State(app): State<Arc<App>>,
    connection: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Result<Json<Login>, JsonRejection>,
) -> Result<Response, ApiError> {
    // It goes on when the browser goes away, so that whatever the helper started is known here.
    tokio::spawn(sign_in(app, connection, headers, body))
        .await
        .unwrap_or_else(|_| Err(busy()))
}

async fn sign_in(
    app: Arc<App>,
    connection: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Result<Json<Login>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Ok(Json(login)) = body else {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "The sign-in form was not complete.",
        )
        .hint("Send a user and a password."));
    };
    let address = address_of(connection);
    let person = person_at(address);
    let name_key = format!(
        "{person} {}",
        login.user.chars().take(64).collect::<String>()
    );
    let permit = app.sign_ins.try_acquire().map_err(|_| busy())?;
    let time = now();
    app.by_address
        .lock()
        .unwrap()
        .start_try(&person, time)
        .map_err(locked)?;
    if let Err(wait) = app.by_name.lock().unwrap().start_try(&name_key, time) {
        app.by_address.lock().unwrap().undo_try(&person);
        return Err(locked(wait));
    }

    // People sometimes type a password into the name box, so only known names are written.
    let known = rules::may_sign_in(&app.config.current().allowed_users, &login.user);
    let log_name = if known {
        login.user.as_str()
    } else {
        "unknown"
    };
    let from = address.to_string();
    let entry = app
        .store
        .log_start(log_name, "person", &from, "sign in", "")
        .await;
    let finish = async |result: &str| {
        if let Ok(id) = entry {
            let _ = app.store.log_finish(id, result).await;
        }
    };

    let user = login.user.clone();
    let request = Request::SignIn {
        user: login.user,
        password: login.password,
        from: address,
    };
    let _gate = app.signing_in.read().await;
    let answer = app.ways.helper.ask(&request).await;
    drop(permit);
    let answer = match answer {
        Ok(Answer::Kept | Answer::Ended | Answer::AgentIn { .. }) => {
            Err("the root helper answered something else".to_string())
        }
        other => other,
    };
    match answer {
        Ok(Answer::Kept | Answer::Ended | Answer::AgentIn { .. }) => Err(busy()),
        Err(error) => {
            eprintln!("sign in: {error}");
            // The helper may have started a session process all the same.
            let uid = tokio::task::spawn_blocking(move || known.then(|| uid_of(&user))?);
            let uid = uid.await.ok().flatten();
            app.started.lock().unwrap().extend(uid);
            app.by_name.lock().unwrap().undo_try(&name_key);
            app.by_address.lock().unwrap().undo_try(&person);
            finish("could not check the password").await;
            Err(busy())
        }
        Ok(Answer::Refused { reason }) => {
            finish(&format!("refused: {reason}")).await;
            // One answer for every reason, so nobody learns which names may sign in.
            Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "Wrong name or password.",
            ))
        }
        Ok(Answer::SignedIn { user, uid }) => {
            app.by_name.lock().unwrap().succeeded(&name_key);
            app.by_address.lock().unwrap().succeeded(&person);
            finish("ok").await;
            let browser = header_text(&headers, &header::USER_AGENT);
            app.started.lock().unwrap().insert(uid);
            let token = app.sessions.start(&user, uid, &from, browser, now());
            Ok(with_cookie(
                &token,
                None,
                json!({ "ok": true, "user": user }),
            ))
        }
    }
}

fn with_cookie(token: &str, max_age: Option<u32>, body: Value) -> Response {
    let age = max_age
        .map(|s| format!("; Max-Age={s}"))
        .unwrap_or_default();
    let cookie = format!("{COOKIE}={token}; Path=/; Secure; HttpOnly; SameSite=Strict{age}");
    ([(header::SET_COOKIE, cookie)], Json(body)).into_response()
}

/// Writes something that anyone already did to the action log.
pub async fn log_as(app: &App, asker: &Asker, action: &str, target: &str) {
    let (via, address) = (asker.via(), &asker.address);
    let line = app
        .store
        .log_start(&asker.user, &via, address, action, target)
        .await;
    if let Ok(id) = line {
        let _ = app.store.log_finish(id, "ok").await;
    }
}

/// The same for a person.
pub async fn log_done(app: &App, user: &str, address: &IpAddr, action: &str, target: &str) {
    let address = address.to_string();
    if let Ok(id) = app
        .store
        .log_start(user, "person", &address, action, target)
        .await
    {
        let _ = app.store.log_finish(id, "ok").await;
    }
}

pub async fn logout(
    State(app): State<Arc<App>>,
    connection: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if let Ok((token, session)) = app.session(&headers, false) {
        app.sessions.end(&token);
        log_done(&app, &session.user, &address_of(connection), "sign out", "").await;
    }
    with_cookie("", Some(0), json!({ "ok": true }))
}

pub async fn logout_all(
    State(app): State<Arc<App>>,
    connection: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (_, session) = app.session(&headers, false)?;
    let ended = app.sessions.end_all_of(&session.user);
    let address = address_of(connection);
    log_done(&app, &session.user, &address, "sign out everywhere", "").await;
    Ok(with_cookie(
        "",
        Some(0),
        json!({ "ok": true, "ended": ended }),
    ))
}

pub async fn sessions(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, false)?;
    let list = app.sessions.list(&session.user);
    Ok(Json(
        json!({ "ok": true, "this": session.id, "sessions": list }),
    ))
}

pub async fn end_session(
    State(app): State<Arc<App>>,
    connection: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, true)?;
    if !app.sessions.end_by_id(&session.user, &id) {
        return Err(
            ApiError::new(StatusCode::NOT_FOUND, "That session has already ended.")
                .field("id")
                .hint("Load the list again."),
        );
    }
    log_done(
        &app,
        &session.user,
        &address_of(connection),
        "end a session",
        &id,
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_person_cannot_hide_behind_many_ipv6_addresses() {
        let at = |text: &str| person_at(text.parse().unwrap());
        assert_eq!(at("2001:db8:1:2::1"), at("2001:db8:1:2:ffff::9"));
        assert_ne!(at("2001:db8:1:2::1"), at("2001:db8:1:3::1"));
        assert_ne!(at("192.0.2.1"), at("192.0.2.2"));
    }
}
