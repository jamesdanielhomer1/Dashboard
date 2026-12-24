//! Workflow plugin. See README.md in this folder.

pub mod advice;
pub mod cards;
pub mod commands;
pub mod engine;
pub mod files;
pub mod order;
pub mod place;
pub mod requests;
pub mod rewrite;
pub mod run;
pub mod steps;
pub mod store;
pub mod workflow;

#[cfg(test)]
pub mod testing {
    use crate::{
        cards::card_type,
        workflow::{Card, Workflow},
    };

    /// A new empty folder for one test.
    pub fn temp_dir() -> std::path::PathBuf {
        let name = format!("mainlib-workflow-test-{}", mainlib::sessions::random_hex(8));
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir(&dir).unwrap();
        dir
    }

    /// A workflow as short text. "a:ask>b,c" is a card "a" of type ask with lines to b and c.
    /// The name of each card is its id in capitals.
    pub fn flow(text: &str) -> Workflow {
        let card = |text: &str| {
            let (head, to) = text.split_once('>').unwrap_or((text, ""));
            let (id, kind) = head.split_once(':').unwrap();
            assert!(card_type(kind).is_some(), "{kind}");
            Card {
                id: id.into(),
                kind: kind.into(),
                name: id.to_uppercase(),
                to: to
                    .split(',')
                    .filter(|to| !to.is_empty())
                    .map(String::from)
                    .collect(),
                ..Card::default()
            }
        };
        Workflow {
            name: "Test".into(),
            description: String::new(),
            cards: text.split_whitespace().map(card).collect(),
        }
    }
}
