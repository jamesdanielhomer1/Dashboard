//! Agents and their keys. The root helper checks a key, and this remembers for a minute that
//! it was good. Only a hash of the key is remembered.

use super::*;
use crate::{agents, helper::Answer};

#[derive(Clone)]
pub struct Known {
    pub agent: agents::Agent,
    pub uid: u32,
    /// When the helper last said that the key is good, and when it was last used.
    pub(super) checked: u64,
    seen: u64,
}

#[derive(Default)]
pub struct Keys(pub(super) Mutex<HashMap<String, Known>>);

impl Keys {
    /// Whether an agent of this person used its key lately, so that their processes stay.
    pub fn any_of(&self, uid: u32, minutes: u64) -> bool {
        let mut known = self.0.lock().unwrap();
        known.retain(|_, one| rules::session_is_live(one.seen, now(), minutes));
        known.values().any(|one| one.uid == uid)
    }
}

/// The key in a request, if it has one.
pub fn key_of(headers: &HeaderMap) -> Option<&str> {
    header_text(headers, &header::AUTHORIZATION).strip_prefix("Bearer ")
}

/// Finds the agent with this key. `from` is where it asks from, for the log and the limits.
pub async fn agent(app: &App, key: &str, from: &str) -> Result<Known, ApiError> {
    let hash = agents::hash(key);
    let old = app.keys.0.lock().unwrap().get(&hash).cloned();
    if let Some(mut known) = old
        && now().saturating_sub(known.checked) < defaults::KEY_KEPT_MS
        && rules::may_sign_in(&app.config.current().allowed_users, &known.agent.user)
    {
        known.seen = now();
        app.keys.0.lock().unwrap().insert(hash, known.clone());
        return Ok(known);
    }
    let place = format!("key {from}");
    app.by_address
        .lock()
        .unwrap()
        .start_try(&place, now())
        .map_err(sign_in::locked)?;
    let _room = app.sign_ins.acquire().await.map_err(|_| sign_in::busy())?;
    // Or a process that is started now could be ended before it is known here.
    let _gate = app.signing_in.read().await;
    let request = helper::Request::AgentIn { key: key.into() };
    match app.ways.helper.ask(&request).await {
        Ok(Answer::AgentIn { agent, uid }) => {
            app.by_address.lock().unwrap().succeeded(&place);
            app.started.lock().unwrap().insert(uid);
            let known = Known {
                agent,
                uid,
                checked: now(),
                seen: now(),
            };
            app.keys.0.lock().unwrap().insert(hash, known.clone());
            Ok(known)
        }
        Ok(answer) => {
            app.keys.0.lock().unwrap().remove(&hash);
            eprintln!("an agent was refused: {answer:?}");
            Err(
                ApiError::new(StatusCode::UNAUTHORIZED, "This key does not work.").hint(
                    "A person can look at it with: sudo mainlib agent list, and make a new one with: sudo mainlib agent key NAME",
                ),
            )
        }
        Err(error) => {
            app.by_address.lock().unwrap().undo_try(&place);
            eprintln!("agent: {error}");
            Err(sign_in::busy())
        }
    }
}
