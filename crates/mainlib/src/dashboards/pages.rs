//! The dashboards that come with the program. A new person gets a copy of each as a file of their
//! own. A copy that nobody changed follows the program when it is updated; every other one stays.

use std::collections::BTreeMap;

use super::files::version;

/// File name and content, in the order of the tabs. To add one, put its file in `pages/`.
pub const PAGES: [(&str, &str); 7] = [
    ("overview", OVERVIEW),
    ("live", include_str!("pages/live.yaml")),
    ("containers", include_str!("pages/containers.yaml")),
    ("storage", include_str!("pages/storage.yaml")),
    ("services", include_str!("pages/services.yaml")),
    ("monitoring", include_str!("pages/monitoring.yaml")),
    ("admin", include_str!("pages/admin.yaml")),
];
pub const OVERVIEW: &str = include_str!("pages/overview.yaml");

/// The overview as it came with earlier programs, which did not write down what they gave.
const EARLIER: [&str; 2] = ["7e5a1f2438fc4135f3246988", "d6e38fdeecc3b4554c9f3d9a"];

/// Which version of each page a person was given, by file name.
pub type Given = BTreeMap<String, String>;

/// What a person should get now, as names and texts. `now` gives the version of a file they
/// have, or nothing if it is not there. `new` is for someone who never had dashboards.
pub fn due(
    given: &Given,
    new: bool,
    now: impl Fn(&str) -> Option<String>,
) -> Vec<(&'static str, &'static str)> {
    let untouched = |id: &str| {
        now(id).is_some_and(|now| match given.get(id) {
            Some(old) => *old == now,
            // The last one counts too: it may be all that a first start with a full disk left.
            None => {
                id == "overview" && (EARLIER.contains(&now.as_str()) || now == version(OVERVIEW))
            }
        })
    };
    // Someone who made the overview their own keeps what they have, and can add pages by hand.
    let more = new || !given.is_empty() || untouched("overview");
    PAGES
        .into_iter()
        .filter(|(id, text)| {
            if given.get(*id) == Some(&version(text)) {
                return false;
            }
            let never = !given.contains_key(*id) && now(id).is_none();
            untouched(id) || (more && never)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboards::files::Kind;

    fn names(list: Vec<(&'static str, &'static str)>) -> Vec<&'static str> {
        list.into_iter().map(|(id, _)| id).collect()
    }

    #[test]
    fn every_page_is_a_dashboard_without_a_ups() {
        for (id, text) in PAGES {
            let page = Kind::Dashboards.check(text).unwrap();
            assert_eq!(page["name"].as_str().unwrap().to_lowercase(), id);
            // Whoever has one can add its tile
            assert!(!text.contains("ups"), "{id}");
        }
    }

    #[test]
    fn a_page_is_given_once_and_a_changed_one_stays() {
        let all: Vec<_> = PAGES.iter().map(|(id, _)| *id).collect();
        let none = |_: &str| None;
        assert_eq!(names(due(&Given::new(), true, none)), all);
        // Everything was given, and what is missing now was deleted
        let given: Given = PAGES.map(|(id, text)| (id.into(), version(text))).into();
        assert!(due(&given, false, none).is_empty());
        // An update replaces only what nobody touched, and does not bring back the deleted one
        let old: Given = all
            .iter()
            .map(|id| (id.to_string(), "old".into()))
            .collect();
        let now = |id: &str| match id {
            "live" => None,
            "admin" => Some("mine".into()),
            _ => Some("old".to_string()),
        };
        assert_eq!(
            names(due(&old, false, now)),
            [
                "overview",
                "containers",
                "storage",
                "services",
                "monitoring"
            ]
        );
        // A page that is new in the program comes along
        let mut one_less = given.clone();
        one_less.remove("storage");
        assert_eq!(names(due(&one_less, false, none)), ["storage"]);
        let theirs = |id: &str| (id == "storage").then(|| "their own".into());
        assert!(due(&one_less, false, theirs).is_empty());
    }

    #[test]
    fn people_from_before_the_pages_get_them_if_their_overview_is_untouched() {
        for version in EARLIER {
            let now = |id: &str| (id == "overview").then(|| version.to_string());
            assert_eq!(due(&Given::new(), false, now).len(), PAGES.len());
        }
        let changed = |id: &str| (id == "overview").then(|| "mine".to_string());
        assert!(due(&Given::new(), false, changed).is_empty());
        assert!(due(&Given::new(), false, |_| None).is_empty());
    }
}
