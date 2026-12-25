//! Earlier versions of projects, for undo and redo. They are copies in a folder that scripts in
//! Blender cannot reach, so a script that empties a project can always be undone.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use plugin_kit::By;
use serde::{Deserialize, Serialize};

use crate::{
    files::{copy, load, save},
    folder::Folder,
};

/// One change, with the version before it (to undo) or after it (to redo).
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Step {
    /// The name of its copy.
    pub n: u64,
    pub what: String,
    pub by: By,
    pub at: u64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct History {
    next: u64,
    pub undo: Vec<Step>,
    pub redo: Vec<Step>,
}

/// The versions of one project, in a folder of their own.
pub struct Versions {
    dir: PathBuf,
}

impl Versions {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn file(&self, n: u64) -> PathBuf {
        self.dir.join(format!("{n}.blend"))
    }

    pub fn history(&self) -> History {
        load(&self.dir.join("history.json")).unwrap_or_default()
    }

    fn save(&self, history: &History) -> io::Result<()> {
        save(&self.dir.join("history.json"), history)
    }

    /// Keeps the content of a project before it changes. Nothing counts until `changed`.
    pub fn keep(&self, content: &mut File) -> io::Result<u64> {
        let mut history = self.history();
        history.next += 1;
        copy(content, &self.file(history.next))?;
        self.save(&history)?;
        Ok(history.next)
    }

    /// The change was made. What was undone before can no longer be done again.
    pub fn changed(&self, step: Step, most: usize) -> io::Result<()> {
        let mut history = self.history();
        history.undo.push(step);
        history.redo.clear();
        let extra = history.undo.len().saturating_sub(most);
        history.undo.drain(..extra);
        self.save(&history)?;
        self.tidy(&history);
        Ok(())
    }

    /// Removes copies that no step needs.
    pub fn tidy(&self, history: &History) {
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(n) = name
                .strip_suffix(".blend")
                .and_then(|n| n.parse::<u64>().ok())
            else {
                continue;
            };
            if !history.undo.iter().chain(&history.redo).any(|s| s.n == n) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Puts the project one step back, or forward again. Says what was undone or done.
    pub fn go(&self, folder: &Folder, project: &Path, back: bool) -> io::Result<Option<Step>> {
        let mut history = self.history();
        let step = match back {
            true => history.undo.pop(),
            false => history.redo.pop(),
        };
        let Some(step) = step else {
            return Ok(None);
        };
        let mut content = File::open(self.file(step.n))?;
        // What is there now can be brought back, also if someone changed it by hand
        history.next += 1;
        copy(&mut folder.read(project)?, &self.file(history.next))?;
        let other = Step {
            n: history.next,
            ..step.clone()
        };
        match back {
            true => history.redo.push(other),
            false => history.undo.push(other),
        }
        folder.write(project, &mut content)?;
        self.save(&history)?;
        self.tidy(&history);
        Ok(Some(step))
    }
}

#[cfg(test)]
mod tests {
    use plugin_kit::Caller;

    use super::*;
    use crate::testing::temp_dir;

    struct One {
        folder: Folder,
        versions: Versions,
    }

    impl One {
        fn new() -> Self {
            let dir = temp_dir();
            fs::create_dir(dir.join("work")).unwrap();
            let one = Self {
                folder: Folder::open(&dir.join("work")).unwrap(),
                versions: Versions::new(dir.join("versions")),
            };
            one.put("0");
            one
        }

        fn put(&self, text: &str) {
            fs::write(self.folder.path.join("a.blend"), text).unwrap();
        }

        fn text(&self) -> String {
            fs::read_to_string(self.folder.path.join("a.blend")).unwrap()
        }

        fn change(&self, to: &str, most: usize) {
            let mut content = self.folder.read(Path::new("a.blend")).unwrap();
            let n = self.versions.keep(&mut content).unwrap();
            self.put(to);
            let step = Step {
                n,
                what: format!("to {to}"),
                by: Caller::person("alex").by,
                at: 1,
            };
            self.versions.changed(step, most).unwrap();
        }

        fn go(&self, back: bool) -> Option<String> {
            let step = self.versions.go(&self.folder, Path::new("a.blend"), back);
            step.unwrap().map(|s| s.what)
        }

        fn copies(&self) -> usize {
            fs::read_dir(&self.versions.dir).unwrap().count() - 1
        }
    }

    #[test]
    fn steps_go_back_and_forward() {
        let one = One::new();
        assert_eq!(one.go(true), None);
        for to in ["1", "2", "3"] {
            one.change(to, 10);
        }
        assert_eq!(one.go(true).as_deref(), Some("to 3"));
        assert_eq!(one.text(), "2");
        assert_eq!(one.go(true).as_deref(), Some("to 2"));
        assert_eq!(one.text(), "1");
        assert_eq!(one.go(false).as_deref(), Some("to 2"));
        assert_eq!(one.text(), "2");
        assert_eq!(one.copies(), 3);
        // A new change ends what could be done again
        one.change("4", 10);
        assert_eq!(one.go(false), None);
        assert_eq!(one.copies(), 3);
        for text in ["2", "1", "0"] {
            one.go(true).unwrap();
            assert_eq!(one.text(), text);
        }
        assert_eq!(one.go(true), None);
        one.go(false);
        one.go(false);
        one.go(false);
        assert_eq!(one.text(), "4");
    }

    #[test]
    fn only_so_many_are_kept_and_changes_by_hand_are_not_lost() {
        let one = One::new();
        for to in ["1", "2", "3", "4"] {
            one.change(to, 2);
        }
        assert_eq!(one.versions.history().undo.len(), 2);
        assert_eq!(one.copies(), 2);
        one.put("by hand");
        one.go(true).unwrap();
        assert_eq!(one.text(), "3");
        one.go(false).unwrap();
        assert_eq!(one.text(), "by hand");
    }

    #[test]
    fn a_lost_copy_changes_nothing() {
        let one = One::new();
        one.change("1", 10);
        let before = one.versions.history();
        fs::remove_file(one.versions.file(before.undo[0].n)).unwrap();
        let gone = one.versions.go(&one.folder, Path::new("a.blend"), true);
        assert!(gone.is_err());
        assert_eq!(one.text(), "1");
        assert_eq!(one.versions.history(), before);
    }
}
