//! Who is signed in. Sessions live in memory only, so restarting the service signs everyone out.

use std::{
    collections::{BTreeSet, HashMap},
    sync::Mutex,
};

use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use serde::Serialize;

use crate::defaults;

#[derive(Clone, Debug, Serialize)]
pub struct Session {
    /// Public name of the session, for ending it. Not the secret in the cookie.
    pub id: String,
    pub user: String,
    #[serde(skip)]
    pub uid: u32,
    pub address: String,
    pub browser: String,
    pub started: u64,
    pub seen: u64,
}

#[derive(Default)]
pub struct Sessions {
    by_token: Mutex<HashMap<String, Session>>,
}

/// `bytes` random bytes as hexadecimal text.
pub fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0; bytes];
    SystemRandom::new()
        .fill(&mut buffer)
        .expect("the system has no random numbers");
    buffer.iter().map(|b| format!("{b:02x}")).collect()
}

impl Sessions {
    /// Starts a session and returns the secret token for the cookie.
    pub fn start(&self, user: &str, uid: u32, address: &str, browser: &str, now: u64) -> String {
        let token = random_hex(32);
        let session = Session {
            id: random_hex(8),
            user: user.to_string(),
            uid,
            address: address.to_string(),
            browser: browser
                .chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect(),
            started: now,
            seen: now,
        };
        let mut sessions = self.by_token.lock().unwrap();
        let mine = sessions.iter().filter(|(_, s)| s.user == user);
        if mine.clone().count() >= defaults::MAX_SESSIONS_PER_USER {
            let oldest = mine.min_by_key(|(_, s)| s.seen).map(|(t, _)| t.clone());
            oldest.map(|token| sessions.remove(&token));
        }
        sessions.insert(token.clone(), session);
        token
    }

    /// The session for a token, if it is still live and its user is still allowed.
    /// `active` marks the person as active, which starts the timeout again.
    pub fn check(
        &self,
        token: &str,
        now: u64,
        config: &crate::config::Config,
        active: bool,
    ) -> Option<Session> {
        let mut sessions = self.by_token.lock().unwrap();
        let session = sessions.get_mut(token)?;
        if !rules::session_is_live(session.seen, now, config.session_timeout_minutes)
            || !rules::may_sign_in(&config.allowed_users, &session.user)
        {
            sessions.remove(token);
            return None;
        }
        if active {
            session.seen = now;
        }
        Some(session.clone())
    }

    pub fn end(&self, token: &str) {
        self.by_token.lock().unwrap().remove(token);
    }

    /// Ends one of `user`'s sessions by its public id. False if there is none.
    pub fn end_by_id(&self, user: &str, id: &str) -> bool {
        let mut sessions = self.by_token.lock().unwrap();
        let before = sessions.len();
        sessions.retain(|_, s| s.user != user || s.id != id);
        sessions.len() < before
    }

    pub fn end_all_of(&self, user: &str) -> usize {
        let mut sessions = self.by_token.lock().unwrap();
        let before = sessions.len();
        sessions.retain(|_, s| s.user != user);
        before - sessions.len()
    }

    /// Everyone who is signed in, once.
    pub fn users(&self) -> BTreeSet<String> {
        let sessions = self.by_token.lock().unwrap();
        sessions.values().map(|s| s.user.clone()).collect()
    }

    pub fn any_of(&self, uid: u32) -> bool {
        let sessions = self.by_token.lock().unwrap();
        sessions.values().any(|s| s.uid == uid)
    }

    pub fn list(&self, user: &str) -> Vec<Session> {
        let sessions = self.by_token.lock().unwrap();
        let mut mine: Vec<_> = sessions
            .values()
            .filter(|s| s.user == user)
            .cloned()
            .collect();
        mine.sort_by_key(|s| std::cmp::Reverse(s.seen));
        mine
    }

    pub fn remove_old(&self, now: u64, timeout_minutes: u64) {
        self.by_token
            .lock()
            .unwrap()
            .retain(|_, s| rules::session_is_live(s.seen, now, timeout_minutes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn config(users: &str) -> Config {
        Config::parse(&format!(
            "version: 1\nlisten: ['127.0.0.1:8443']\nallowed_users: [{users}]\n"
        ))
        .unwrap()
    }

    const MINUTE: u64 = 60_000;

    #[test]
    fn only_activity_keeps_a_session_open() {
        let sessions = Sessions::default();
        let config = config("alex");
        let token = sessions.start("alex", 7, "::1", "test", 0);
        assert!(sessions.check(&token, 10 * MINUTE, &config, true).is_some());
        assert!(
            sessions
                .check(&token, 24 * MINUTE, &config, false)
                .is_some()
        );
        assert!(sessions.check(&token, 25 * MINUTE, &config, true).is_none());
        assert!(sessions.check(&token, 11 * MINUTE, &config, true).is_none());
    }

    #[test]
    fn removing_a_user_from_the_list_ends_their_session() {
        let sessions = Sessions::default();
        let token = sessions.start("alex", 7, "::1", "test", 0);
        assert!(sessions.check(&token, 1, &config("sam"), true).is_none());
        assert!(sessions.check(&token, 1, &config("alex"), true).is_none());
    }

    #[test]
    fn ending_sessions_only_touches_your_own() {
        let sessions = Sessions::default();
        let both = config("alex, sam");
        let a = sessions.start("alex", 7, "::1", "a", 1);
        let b = sessions.start("alex", 7, "::1", "b", 2);
        let c = sessions.start("sam", 7, "::1", "c", 3);
        let sams = sessions.list("sam")[0].id.clone();
        assert!(!sessions.end_by_id("alex", &sams));
        let browsers: Vec<_> = sessions
            .list("alex")
            .into_iter()
            .map(|s| s.browser)
            .collect();
        assert_eq!(browsers, ["b", "a"]);
        let first = sessions.check(&a, 4, &both, false).unwrap().id;
        assert!(sessions.end_by_id("alex", &first));
        assert!(sessions.check(&a, 4, &both, false).is_none());
        assert_eq!(sessions.end_all_of("alex"), 1);
        assert!(sessions.check(&b, 4, &both, false).is_none());
        assert!(sessions.check(&c, 4, &both, false).is_some());
        sessions.end(&c);
        assert!(sessions.list("sam").is_empty());
    }

    #[test]
    fn a_user_cannot_pile_up_sessions() {
        let sessions = Sessions::default();
        let config = config("alex");
        let first = sessions.start("alex", 7, "::1", "first", 0);
        for i in 0..defaults::MAX_SESSIONS_PER_USER as u64 {
            sessions.start("alex", 7, "::1", "x", i + 1);
        }
        assert_eq!(sessions.list("alex").len(), defaults::MAX_SESSIONS_PER_USER);
        assert!(sessions.check(&first, 30, &config, false).is_none());
        sessions.remove_old(15 * MINUTE + 5, 15);
        assert!(sessions.list("alex").iter().all(|s| s.seen > 5));
    }

    #[test]
    fn tokens_are_long_and_never_the_same() {
        assert_eq!(random_hex(32).len(), 64);
        assert_ne!(random_hex(32), random_hex(32));
    }
}
