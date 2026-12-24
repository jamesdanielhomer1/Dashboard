//! What changes with a package that can be updated. The lists come from `runs/updates.rs`;
//! these notes are fetched when someone looks at a package, because that can take a while.

use std::collections::HashMap;

use super::*;
use crate::runs::updates;

pub struct Notes {
    room: Semaphore,
    /// By name and version, which never change what they say.
    pub(super) known: Mutex<HashMap<(String, String), Option<String>>>,
}

impl Default for Notes {
    fn default() -> Self {
        Self {
            room: Semaphore::new(defaults::NOTES_AT_ONCE),
            known: Mutex::default(),
        }
    }
}

/// The notes of a package that waits, or null if its makers wrote none.
pub async fn notes(app: &App, name: &str) -> Result<Value, ApiError> {
    let state = app.hub.states(now()).remove("updates");
    let details = state.map(|state| state.details).unwrap_or_default();
    let packages = details["packages"].as_array();
    let package = packages.and_then(|list| list.iter().find(|one| one["name"] == name));
    // Only names from the list get any further.
    let Some(package) = package.cloned() else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "There is no update for this package.",
        )
        .field("name")
        .hint("It may be installed by now."));
    };
    let version = package["new"].as_str().unwrap_or_default();
    let key = (name.to_string(), version.to_string());
    if let Some(known) = app.notes.known.lock().unwrap().get(&key) {
        return Ok(json!(known));
    }
    let room = tokio::time::timeout(defaults::NOTES_WAIT, app.notes.room.acquire()).await;
    let _room = room.map_err(|_| {
        let words = "Others are being fetched already.";
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, words).hint("Try again in a moment.")
    })?;
    let manager = details["manager"].as_str().unwrap_or_default().to_string();
    let found = tokio::task::spawn_blocking(move || updates::notes(&manager, &package)).await;
    let found = found.map_err(|error| error.to_string()).flatten();
    let notes = found.map_err(|error| {
        let words = "What changes could not be fetched.";
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, words).hint(&error)
    })?;
    let mut known = app.notes.known.lock().unwrap();
    if known.len() >= defaults::NOTES_KEPT {
        known.clear();
    }
    known.insert(key, notes.clone());
    Ok(json!(notes))
}

#[derive(Deserialize)]
pub struct Wanted {
    name: String,
}

pub async fn send_notes(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(wanted): Query<Wanted>,
) -> Result<Json<Value>, ApiError> {
    app.session(&headers, true)?;
    let notes = notes(&app, &wanted.name).await?;
    Ok(Json(json!({ "ok": true, "notes": notes })))
}
