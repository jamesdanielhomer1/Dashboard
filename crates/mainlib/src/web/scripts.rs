//! The scripts in tiles. A script that the person did not approve is only shown, because a
//! dashboard can come from someone else, or from an agent. Several pages share one run.

use super::*;
use crate::{
    act,
    script::{Ran, USUAL},
};

#[derive(Clone)]
struct Last {
    began: u64,
    at: u64,
    ended: Result<Ran, String>,
}

/// Held while the script runs.
type Place = Arc<tokio::sync::Mutex<Option<Last>>>;

/// The last run of each script, by the person's number and its text.
#[derive(Default)]
pub struct Scripts(Mutex<HashMap<(u32, String), Place>>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    /// Nothing for the usual one.
    #[serde(default)]
    script: Option<String>,
    /// An answer that is younger than this many seconds will do.
    #[serde(default)]
    every: u64,
}

fn allowed(app: &App) -> Result<(), ApiError> {
    if app.config.current().terminal {
        return Ok(());
    }
    let words = "Scripts are switched off, with the terminal.";
    Err(ApiError::new(StatusCode::FORBIDDEN, words)
        .hint("They can be switched on with terminal: true in /etc/mainlib/config.yaml."))
}

fn check(script: &str) -> Result<(), ApiError> {
    if script.chars().count() <= defaults::LONGEST_SCRIPT {
        return Ok(());
    }
    let words = format!("A script has at most {} letters.", defaults::LONGEST_SCRIPT);
    Err(ApiError::new(StatusCode::BAD_REQUEST, &words).field("script"))
}

fn no_store(error: String) -> ApiError {
    let words = "Which scripts you approved cannot be read or saved.";
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, words).hint(&error)
}

/// Runs a script, or gives what it said a moment ago.
pub async fn run(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(wanted): Json<Wanted>,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, false)?;
    allowed(&app)?;
    let script = match wanted.script {
        None => USUAL.to_string(),
        Some(script) => {
            check(&script)?;
            let approved = app.store.approved(&session.user, &script).await;
            if script != USUAL && !approved.map_err(no_store)? {
                return Ok(Json(json!({ "ok": true, "held": true })));
            }
            script
        }
    };
    let place = {
        let mut all = app.scripts.0.lock().unwrap();
        // One that nobody looks at any more is forgotten.
        all.retain(|_, one| {
            let last = one.try_lock();
            let old = |last: &Option<Last>| {
                last.as_ref()
                    .is_some_and(|last| last.at + defaults::SCRIPTS_KEPT_MS < now())
            };
            last.map_or(true, |last| !old(&last))
        });
        all.entry((session.uid, script.clone()))
            .or_default()
            .clone()
    };
    // Whoever asks while it runs waits here, and gets the same answer.
    let asked = now();
    let mut last = place.lock().await;
    // The page counts from when it asked, and never does so to the millisecond.
    let kept = wanted.every * 900;
    let fresh = |last: &Last| last.at >= asked || asked - last.began < kept;
    let known = last.clone().filter(fresh);
    let one = match known {
        Some(one) => one,
        None => {
            let began = now();
            let request = act::Request::Script { script };
            let ended = match app.act.ask(session.uid, &request).await {
                Ok(act::Answer::Ran(ran)) => Ok(ran),
                Ok(act::Answer::Failed { error }) | Err(error) => Err(error),
                Ok(_) => Err("it answered something else".into()),
            };
            let one = Last {
                began,
                at: now(),
                ended,
            };
            last.insert(one).clone()
        }
    };
    let mut answer = json!({ "ok": true, "at": one.at });
    match one.ended {
        Ok(ran) => answer["ran"] = json!(ran),
        Err(error) => answer["problem"] = error.into(),
    }
    Ok(Json(answer))
}

/// The person read a script and lets it run from now on.
pub async fn approve(
    State(app): State<Arc<App>>,
    connection: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(wanted): Json<Wanted>,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, true)?;
    allowed(&app)?;
    let script = wanted.script.unwrap_or_default();
    check(&script)?;
    let from = address_of(connection).to_string();
    let first = script
        .lines()
        .find(|line| !line.starts_with('#'))
        .unwrap_or_default();
    let about: String = first.chars().take(80).collect();
    let line = app
        .store
        .log_start(&session.user, "person", &from, "approve a script", &about);
    let line = line.await.map_err(no_store)?;
    app.store
        .approve(&session.user, &script)
        .await
        .map_err(no_store)?;
    let _ = app.store.log_finish(line, "ok").await;
    Ok(Json(json!({ "ok": true })))
}
