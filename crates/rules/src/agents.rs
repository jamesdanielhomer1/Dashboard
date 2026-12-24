//! What an agent may do with its key. It never gets more than the person it works for.

/// How much a key allows. A new key starts at `Ask`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Level {
    /// Only look.
    Look,
    /// Change dashboards, and ask a person before anything happens to the server.
    #[default]
    Ask,
    /// The same, but the actions listed for this key do not wait for a person.
    Change,
}

/// What happens with something an agent wants to do.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verdict {
    Refuse,
    /// It waits until a person allows it.
    Ask,
    Go,
}

/// `listed`: whether the key names this action. `grave`: whether it turns the server off, which
/// a person always has to allow.
pub fn may_act(level: Level, listed: bool, grave: bool) -> Verdict {
    match level {
        Level::Look => Verdict::Refuse,
        Level::Change if listed && !grave => Verdict::Go,
        Level::Ask | Level::Change => Verdict::Ask,
    }
}

/// Dashboards can always be put back, so changing them does not wait for anyone.
pub fn may_change_dashboards(level: Level) -> bool {
    level != Level::Look
}

/// Only a person takes back what a person did.
pub fn may_undo(change_by: Option<&str>, asker: Option<&str>) -> bool {
    asker.is_none() || change_by == asker
}

/// Names are short, so that they fit in the log and in file names.
pub fn is_agent_name(name: &str) -> bool {
    let good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    (1..=30).contains(&name.len()) && !name.starts_with('-') && name.chars().all(good)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_actions_go_without_asking() {
        for listed in [true, false] {
            for grave in [true, false] {
                assert_eq!(may_act(Level::Look, listed, grave), Verdict::Refuse);
                assert_eq!(may_act(Level::Ask, listed, grave), Verdict::Ask);
            }
        }
        assert_eq!(may_act(Level::Change, true, false), Verdict::Go);
        assert_eq!(may_act(Level::Change, false, false), Verdict::Ask);
        assert_eq!(may_act(Level::Change, true, true), Verdict::Ask);
        assert_eq!(Level::default(), Level::Ask);
    }

    #[test]
    fn dashboards_need_more_than_looking() {
        assert!(!may_change_dashboards(Level::Look));
        assert!(may_change_dashboards(Level::Ask));
        assert!(may_change_dashboards(Level::Change));
    }

    #[test]
    fn agents_only_take_back_their_own_changes() {
        assert!(may_undo(Some("helper"), Some("helper")));
        assert!(!may_undo(Some("other"), Some("helper")));
        assert!(!may_undo(None, Some("helper")));
        assert!(may_undo(None, None));
        assert!(may_undo(Some("helper"), None));
    }

    #[test]
    fn agent_names() {
        for good in ["helper", "a", "night-watch-2"] {
            assert!(is_agent_name(good), "{good}");
        }
        for bad in ["", "-a", "A", "a b", "../a", "a.b", &"a".repeat(31)] {
            assert!(!is_agent_name(bad), "{bad}");
        }
        assert!(is_agent_name(&"a".repeat(30)));
    }
}
