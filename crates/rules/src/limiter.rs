//! Slows down password guessing. Five failed tries lock a name and address for 30 seconds,
//! and each lock after that lasts twice as long, up to a limit.

use std::collections::HashMap;

/// The numbers behind the lock. Times are in milliseconds.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub tries: u32,
    pub first_lock: u64,
    pub longest_lock: u64,
    /// Failures are forgotten after this long without a new one.
    pub forget_after: u64,
    /// Most names and addresses remembered at once, so a flood cannot use up memory.
    pub max_entries: usize,
}

#[derive(Default)]
struct Entry {
    failures: u32,
    locks: u32,
    locked_until: u64,
    last: u64,
}

pub struct SignInLimiter {
    limits: Limits,
    entries: HashMap<String, Entry>,
}

impl SignInLimiter {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            entries: HashMap::new(),
        }
    }

    /// Call before checking a password. Counts the try as failed straight away, so many tries
    /// sent at the same moment cannot slip through. `Err` holds the milliseconds left to wait.
    pub fn start_try(&mut self, key: &str, now: u64) -> Result<(), u64> {
        let limits = self.limits;
        self.entries.retain(|_, e| {
            now < e.locked_until || now.saturating_sub(e.last) < limits.forget_after
        });
        if self.entries.len() >= limits.max_entries && !self.entries.contains_key(key) {
            // Full: drop whichever matters least, so a flood cannot shut out everyone else.
            let least = self
                .entries
                .iter()
                .min_by_key(|(_, e)| (e.locked_until, e.last));
            if let Some(name) = least.map(|(name, _)| name.clone()) {
                self.entries.remove(&name);
            }
        }
        let entry = self.entries.entry(key.to_string()).or_default();
        if now < entry.locked_until {
            return Err(entry.locked_until - now);
        }
        entry.last = now;
        entry.failures += 1;
        if entry.failures >= limits.tries {
            let length = limits
                .first_lock
                .saturating_mul(1 << entry.locks.min(20))
                .min(limits.longest_lock);
            entry.locked_until = now + length;
            entry.locks += 1;
            entry.failures = 0;
        }
        Ok(())
    }

    /// Call after a correct password.
    pub fn succeeded(&mut self, key: &str) {
        self.entries.remove(key);
    }

    /// Call when the password could not be checked at all, so the try should not count.
    pub fn undo_try(&mut self, key: &str) {
        let Some(entry) = self.entries.get_mut(key) else {
            return;
        };
        if entry.failures > 0 {
            entry.failures -= 1;
        } else if entry.locks > 0 {
            // This try was the one that caused the lock.
            entry.failures = self.limits.tries - 1;
            entry.locks -= 1;
            entry.locked_until = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1_000;
    const LIMITS: Limits = Limits {
        tries: 5,
        first_lock: 30 * SECOND,
        longest_lock: 100 * SECOND,
        forget_after: 3_600 * SECOND,
        max_entries: 3,
    };

    fn fail_five(limiter: &mut SignInLimiter, key: &str, now: u64) {
        for i in 0..5 {
            assert_eq!(limiter.start_try(key, now), Ok(()), "try {i}");
        }
    }

    #[test]
    fn locks_after_five_and_doubles_up_to_the_limit() {
        let mut limiter = SignInLimiter::new(LIMITS);
        let mut now = 1_000_000;
        for lock in [30, 60, 100, 100] {
            fail_five(&mut limiter, "alex", now);
            assert_eq!(limiter.start_try("alex", now), Err(lock * SECOND));
            assert_eq!(limiter.start_try("alex", now + lock * SECOND - 1), Err(1));
            now += lock * SECOND;
        }
    }

    #[test]
    fn a_lock_is_only_for_that_name_and_address() {
        let mut limiter = SignInLimiter::new(LIMITS);
        fail_five(&mut limiter, "alex 192.0.2.1", 0);
        assert!(limiter.start_try("alex 192.0.2.1", 1).is_err());
        assert!(limiter.start_try("alex 192.0.2.2", 1).is_ok());
    }

    #[test]
    fn success_and_time_clear_failures() {
        let mut limiter = SignInLimiter::new(LIMITS);
        for _ in 0..4 {
            limiter.start_try("alex", 0).unwrap();
        }
        limiter.succeeded("alex");
        fail_five(&mut limiter, "alex", 10);
        assert!(limiter.start_try("alex", 10).is_err());

        let mut limiter = SignInLimiter::new(LIMITS);
        for _ in 0..4 {
            limiter.start_try("sam", 0).unwrap();
        }
        fail_five(&mut limiter, "sam", LIMITS.forget_after);
    }

    #[test]
    fn a_try_that_could_not_be_checked_does_not_count() {
        let mut limiter = SignInLimiter::new(LIMITS);
        for _ in 0..4 {
            limiter.start_try("alex", 0).unwrap();
        }
        limiter.undo_try("alex");
        fail_one_and_undo_the_lock(&mut limiter);
        limiter.start_try("alex", 0).unwrap();
        assert_eq!(limiter.start_try("alex", 0), Err(LIMITS.first_lock));
        limiter.undo_try("nobody");
    }

    /// Three failures count so far. The fourth counts; the fifth locks, and is then taken back.
    fn fail_one_and_undo_the_lock(limiter: &mut SignInLimiter) {
        limiter.start_try("alex", 0).unwrap();
        limiter.start_try("alex", 0).unwrap();
        assert!(limiter.start_try("alex", 0).is_err());
        limiter.undo_try("alex");
        assert_eq!(limiter.entries["alex"].failures, LIMITS.tries - 1);
        assert_eq!(limiter.entries["alex"].locks, 0);
    }

    #[test]
    fn a_lock_outlasts_the_time_after_which_failures_are_forgotten() {
        let mut limiter = SignInLimiter::new(Limits {
            forget_after: 10,
            ..LIMITS
        });
        fail_five(&mut limiter, "alex", 0);
        assert!(limiter.start_try("alex", 20).is_err());
        assert!(limiter.start_try("alex", LIMITS.first_lock).is_ok());
        assert_eq!(
            limiter.entries["alex"].locks, 0,
            "forgotten once the lock ended"
        );
    }

    #[test]
    fn a_flood_of_names_drops_the_oldest_but_keeps_locks() {
        let mut limiter = SignInLimiter::new(LIMITS);
        fail_five(&mut limiter, "locked", 0);
        limiter.start_try("old", 1).unwrap();
        for i in 0..50 {
            limiter.start_try(&format!("name{i}"), 2 + i).unwrap();
            assert!(limiter.entries.len() <= LIMITS.max_entries);
        }
        assert!(limiter.start_try("locked", 60).is_err());
        assert!(!limiter.entries.contains_key("old"));
    }
}
