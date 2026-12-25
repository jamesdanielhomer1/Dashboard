//! When containers, services and virtual machines ran, stopped or failed: writing it down as it changes, and
//! telling the page.

use std::collections::BTreeMap;

use super::*;
use crate::hub::Health;

/// The sources whose things have a state worth keeping, and where their list is.
const KINDS: [(&str, &str); 3] = [("containers", ""), ("services", "/services"), ("vms", "")];

type States = BTreeMap<String, String>;

/// How each thing of one kind is now. Nothing while that is not known.
fn seen(app: &App, kind: &str, list: &str) -> Option<States> {
    let source = app.hub.states(now()).remove(kind)?;
    let things = match source.health {
        Health::Ok => source.details.pointer(list)?.as_array()?.clone(),
        Health::Absent => Vec::new(),
        Health::Starting | Health::Error { .. } => return None,
    };
    let text = |one: &Value, name: &str| one[name].as_str().map(str::to_string);
    let pairs = things
        .iter()
        .filter_map(|one| Some((text(one, "name")?, text(one, "state")?)));
    Some(pairs.collect())
}

/// What is different, with an empty state for what is gone.
fn changes(before: &States, after: &States) -> Vec<(String, String)> {
    let gone = before.keys().filter(|name| !after.contains_key(*name));
    let gone = gone.map(|name| (name.clone(), String::new()));
    let other = after
        .iter()
        .filter(|(name, state)| before.get(*name) != Some(state));
    let other = other.map(|(name, state)| (name.clone(), state.clone()));
    gone.chain(other).collect()
}

/// Looks at everything once and saves what changed since `known`.
async fn save(app: &App, known: &mut [States; KINDS.len()]) {
    for ((kind, list), known) in KINDS.into_iter().zip(known) {
        let Some(after) = seen(app, kind, list) else {
            continue;
        };
        let changed = changes(known, &after);
        if changed.is_empty() {
            continue;
        }
        // What could not be saved is still different the next time.
        if app.store.add_states(kind, now(), changed).await.is_ok() {
            *known = after;
        }
    }
}

/// Keeps writing it down, for as long as the program runs.
pub async fn keep(app: Arc<App>) {
    while app.store.states_unknown(now()).await.is_err() {
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
    let mut known = Default::default();
    loop {
        save(&app, &mut known).await;
        tokio::time::sleep(defaults::STATES_EVERY).await;
    }
}

#[derive(Deserialize)]
pub struct Query {
    of: String,
    from: u64,
}

pub async fn list(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    axum::extract::Query(query): axum::extract::Query<Query>,
) -> Result<Json<Value>, ApiError> {
    app.session(&headers, false)?;
    let kind = KINDS.iter().find(|(kind, _)| *kind == query.of);
    let Some((kind, _)) = kind else {
        let words = "Nothing is written down about this.";
        return Err(ApiError::new(StatusCode::NOT_FOUND, words)
            .field("of")
            .hint("Use containers or services."));
    };
    let lines = app
        .store
        .states(kind, query.from)
        .await
        .map_err(no_history)?;
    let mut things: Vec<Value> = Vec::new();
    for line in lines.chunk_by(|a, b| a.0 == b.0) {
        let changes: Vec<_> = line.iter().map(|(_, at, state)| (at, state)).collect();
        things.push(json!({ "name": line[0].0, "changes": changes }));
    }
    Ok(Json(json!({ "ok": true, "things": things })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changed_is_written_down() {
        let states = |list: &[(&str, &str)]| -> States {
            let pairs = list.iter().map(|(a, b)| (a.to_string(), b.to_string()));
            pairs.collect()
        };
        let before = states(&[("films", "running"), ("old", "stopped"), ("web", "running")]);
        let after = states(&[("films", "failed"), ("new", "starting"), ("web", "running")]);
        let expected = [("old", ""), ("films", "failed"), ("new", "starting")];
        assert_eq!(
            changes(&before, &after),
            expected.map(|(a, b)| (a.to_string(), b.to_string()))
        );
        assert!(changes(&after, &after).is_empty());
    }
}
