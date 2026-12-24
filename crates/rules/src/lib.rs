//! Who may do what. Every decision here is a plain function of its inputs:
//! no files, no clock, no network. The web service and the root helper both ask here.

pub mod agents;
mod limiter;
mod origin;

pub use limiter::{Limits, SignInLimiter};
pub use origin::{host_is_ours, origin_matches};

/// Longest Linux user name we accept, the same limit as `useradd`.
pub const MAX_USER_NAME: usize = 32;

/// Whether `name` could be a Linux user name. Anything else is refused before it reaches PAM.
pub fn is_user_name(name: &str) -> bool {
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    first_ok
        && name.len() <= MAX_USER_NAME
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '@'))
}

/// Whether `user` may sign in. Names must match exactly; an empty list lets nobody in.
pub fn may_sign_in(allowed: &[String], user: &str) -> bool {
    is_user_name(user) && allowed.iter().any(|name| name == user)
}

/// Whether a session last used at `seen` is still good at `now` (both in milliseconds).
pub fn session_is_live(seen: u64, now: u64, timeout_minutes: u64) -> bool {
    now.saturating_sub(seen) < timeout_minutes * 60_000
}

/// Whether `viewer` may read an action log line about `owner`. Root sees everyone's.
pub fn may_see_log_of(viewer: &str, owner: &str) -> bool {
    viewer == "root" || viewer == owner
}

/// Longest id of a plugin. It becomes part of file and unit names.
pub const MAX_PLUGIN_ID: usize = 32;

/// Whether `id` can name a plugin or one of its tiles: small letters, digits and dashes.
pub fn is_plugin_id(id: &str) -> bool {
    id.len() <= MAX_PLUGIN_ID
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && !id.ends_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Whether `user` may use a plugin. It must be on, and only the listed people get in.
/// Root has no way round the list, because a plugin's program runs as the person.
pub fn may_use_plugin(on: bool, people: &[String], user: &str) -> bool {
    on && may_sign_in(people, user)
}

/// Whether someone in these groups may read what containers write, which can be private.
/// These are the people who can ask Docker for it on the server itself.
pub fn may_read_container_logs(user: &str, groups: &[String]) -> bool {
    user == "root" || groups.iter().any(|name| name == "docker")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_logs_are_for_those_who_can_read_them_anyway() {
        assert!(may_read_container_logs("root", &[]));
        assert!(may_read_container_logs("alex", &list(&["alex", "docker"])));
        assert!(!may_read_container_logs("alex", &list(&["adm", "sudo"])));
        assert!(!may_read_container_logs(
            "alex",
            &list(&["alex", "dockers", "users"])
        ));
        assert!(!may_read_container_logs("alex", &[]));
    }

    fn list(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn user_names() {
        for good in [
            "alex",
            "_apt",
            "a",
            "sam-2",
            "j.doe",
            "alex@example",
            "7zip",
        ] {
            assert!(is_user_name(good), "{good}");
        }
        let long = "a".repeat(33);
        for bad in [
            "", "-rf", ".x", "a b", "a/b", "a\n", "root\0", "ålex", &long,
        ] {
            assert!(!is_user_name(bad), "{bad:?}");
        }
        assert!(is_user_name(&"a".repeat(32)));
    }

    #[test]
    fn only_listed_users_sign_in() {
        let allowed = list(&["alex", "bad name"]);
        assert!(may_sign_in(&allowed, "alex"));
        for refused in ["root", "Alex", "ale", "alexx", "", "bad name"] {
            assert!(!may_sign_in(&allowed, refused), "{refused:?}");
        }
        assert!(!may_sign_in(&[], "root"));
        assert!(may_sign_in(&list(&["root"]), "root"));
    }

    #[test]
    fn sessions_end_exactly_at_the_timeout() {
        let minute = 60_000;
        assert!(session_is_live(1_000, 1_000 + 15 * minute - 1, 15));
        assert!(!session_is_live(1_000, 1_000 + 15 * minute, 15));
        // A clock that jumped back must not end everyone's session.
        assert!(session_is_live(5_000, 1_000, 15));
    }

    #[test]
    fn people_see_their_own_log_and_root_sees_all() {
        assert!(may_see_log_of("alex", "alex"));
        assert!(!may_see_log_of("alex", "sam"));
        assert!(!may_see_log_of("alex", "root"));
        assert!(may_see_log_of("root", "sam"));
    }

    #[test]
    fn plugin_ids_are_safe_in_file_names() {
        for good in ["a", "agent-tasks", "x2", &"a".repeat(32)] {
            assert!(is_plugin_id(good), "{good}");
        }
        for bad in [
            "",
            "-a",
            "a-",
            "2x",
            "A",
            "a/b",
            "..",
            "a.b",
            "a b",
            "a@1",
            "ä",
            &"a".repeat(33),
        ] {
            assert!(!is_plugin_id(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_plugin_is_for_the_listed_people_while_it_is_on() {
        let people = list(&["alex"]);
        assert!(may_use_plugin(true, &people, "alex"));
        assert!(!may_use_plugin(false, &people, "alex"));
        assert!(!may_use_plugin(true, &people, "sam"));
        assert!(!may_use_plugin(true, &people, "root"));
        assert!(!may_use_plugin(true, &[], "alex"));
    }
}
