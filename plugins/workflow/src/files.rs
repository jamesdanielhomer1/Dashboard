//! The workflow files of one person, in `~/.config/mainlib/workflows/`. The program runs as
//! that person, so Linux itself decides what may be read and written.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

use mainlib::{
    dashboards::{
        files::{is_id, read_text, version, write_text},
        yaml::Mistake,
    },
    now,
};

use crate::workflow::{Workflow, new_id, parse};

const MOST_FILES: usize = 200;

pub struct Files {
    folder: PathBuf,
    /// Deleted files are moved here, so they can be put back by hand.
    deleted: PathBuf,
}

/// One file, whether or not its content is right.
#[derive(Debug, PartialEq)]
pub struct File {
    pub id: String,
    pub text: String,
    /// Changes with every change of the text.
    pub version: String,
    pub workflow: Result<Workflow, Mistake>,
}

impl File {
    fn new(id: &str, text: String) -> Self {
        Self {
            id: id.into(),
            version: version(&text),
            workflow: parse(&text),
            text,
        }
    }

    /// What the tabs show. A file with a mistake still has a name.
    pub fn name(&self) -> &str {
        self.workflow
            .as_ref()
            .map_or(&self.id, |workflow| &workflow.name)
    }
}

#[derive(Debug, PartialEq)]
pub enum Problem {
    Mistake(Mistake),
    /// Someone else changed the file since it was read.
    Changed,
    Missing,
    Refused(String),
}

impl From<Mistake> for Problem {
    fn from(mistake: Mistake) -> Self {
        Self::Mistake(mistake)
    }
}

type Answer<T> = Result<T, Problem>;

fn cannot(what: &str, file: &Path, error: &io::Error) -> Problem {
    Problem::Refused(format!("could not {what} {}: {error}", file.display()))
}

impl Files {
    pub fn new(home: &Path) -> Self {
        Self {
            folder: home.join(".config/mainlib/workflows"),
            deleted: home.join(".local/state/mainlib/deleted/workflows"),
        }
    }

    fn file(&self, id: &str) -> Answer<PathBuf> {
        match is_id(id) {
            true => Ok(self.folder.join(format!("{id}.yaml"))),
            false => Err(Problem::Missing),
        }
    }

    /// The ids of all files, in order. Files with names that no id can have are left out.
    pub fn ids(&self) -> Answer<Vec<String>> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(cannot("read", &self.folder, &error)),
        };
        let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
        let ids = names.filter_map(|name| Some(name.strip_suffix(".yaml")?.to_string()));
        let mut ids: Vec<_> = ids.filter(|id| is_id(id)).collect();
        ids.sort();
        ids.truncate(MOST_FILES);
        Ok(ids)
    }

    pub fn read(&self, id: &str) -> Answer<File> {
        let file = self.file(id)?;
        match read_text(&file) {
            Ok(text) => Ok(File::new(id, text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(Problem::Missing),
            Err(error) => Err(cannot("read", &file, &error)),
        }
    }

    /// Finds a file by its id, or by the name of its workflow if only one has it.
    pub fn find(&self, name: &str) -> Answer<File> {
        if let Ok(file) = self.read(name) {
            return Ok(file);
        }
        let files = self.ids()?.into_iter().filter_map(|id| self.read(&id).ok());
        let mut files = files.filter(|file| file.name().eq_ignore_ascii_case(name));
        match (files.next(), files.next()) {
            (Some(file), None) => Ok(file),
            (Some(_), Some(_)) => Err(Problem::Refused(format!(
                "several workflows are called {name}; use the name of the file"
            ))),
            _ => Err(Problem::Missing),
        }
    }

    fn write(&self, id: &str, text: &str) -> Answer<File> {
        let file = self.file(id)?;
        parse(text)?;
        write_text(&file, text).map_err(|error| cannot("write", &file, &error))?;
        self.read(id)
    }

    /// Saves a file, unless it is no longer the version `seen`.
    pub fn save(&self, id: &str, seen: &str, text: &str) -> Answer<File> {
        if self.read(id)?.version != seen {
            return Err(Problem::Changed);
        }
        self.write(id, text)
    }

    /// Adds a file. Its file name comes from the name in it.
    pub fn create(&self, text: &str) -> Answer<File> {
        let name: String = parse(text)?.name.chars().take(30).collect();
        let taken: HashSet<String> = self.ids()?.into_iter().collect();
        if taken.len() >= MOST_FILES {
            let words = format!("there can be at most {MOST_FILES} workflows");
            return Err(Problem::Refused(words));
        }
        let name = if name.contains(|c: char| c.is_ascii_alphanumeric()) {
            name
        } else {
            "workflow".into()
        };
        self.write(&new_id(&name, &taken), text)
    }

    /// Takes a file away. Gives the place where it is kept.
    pub fn delete(&self, id: &str) -> Answer<PathBuf> {
        let file = self.file(id)?;
        let text = self.read(id)?.text;
        let kept = self.deleted.join(format!("{id}-{}.yaml", now()));
        write_text(&kept, &text)
            .and_then(|()| fs::remove_file(&file))
            .map_err(|error| cannot("delete", &file, &error))?;
        Ok(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn files_are_added_changed_and_deleted() {
        let home = temp_dir();
        let files = Files::new(&home);
        assert_eq!(files.ids(), Ok(vec![]));
        let one = files.create("name: Fix it!\n").unwrap();
        assert_eq!((one.id.as_str(), one.name()), ("fix-it", "Fix it!"));
        assert_eq!(files.create("name: Fix it\n").unwrap().id, "fix-it-2");
        assert_eq!(files.create("name: 修\n").unwrap().id, "workflow");
        assert_eq!(files.ids().unwrap(), ["fix-it", "fix-it-2", "workflow"]);
        let two = files
            .save("fix-it", &one.version, "name: Better\n")
            .unwrap();
        assert_eq!(two.name(), "Better");
        assert_ne!(one.version, two.version);
        assert_eq!(
            files.save("fix-it", &one.version, "name: C\n"),
            Err(Problem::Changed)
        );
        let wrong = files.save("fix-it", &two.version, "names: C\n");
        assert!(matches!(wrong, Err(Problem::Mistake(m)) if m.line == 1));
        assert_eq!(
            files.read("fix-it").unwrap(),
            two,
            "a mistake changes nothing"
        );
        let kept = files.delete("fix-it").unwrap();
        assert_eq!(fs::read_to_string(kept).unwrap(), "name: Better\n");
        assert_eq!(files.read("fix-it"), Err(Problem::Missing));
        assert_eq!(files.delete("fix-it"), Err(Problem::Missing));
    }

    #[test]
    fn a_file_is_found_by_name() {
        let files = Files::new(&temp_dir());
        for name in ["One", "Two", "two"] {
            files.create(&format!("name: {name}\n")).unwrap();
        }
        assert_eq!(files.find("one").unwrap().id, "one");
        assert_eq!(files.find("two-2").unwrap().name(), "two");
        assert_eq!(files.find("three"), Err(Problem::Missing));
        files.create("name: ONE!\n").unwrap();
        files
            .save(
                "one-2",
                &files.read("one-2").unwrap().version,
                "name: ONE\n",
            )
            .unwrap();
        fs::rename(files.file("one").unwrap(), files.file("uno").unwrap()).unwrap();
        assert!(matches!(files.find("One"), Err(Problem::Refused(_))));
    }

    #[test]
    fn odd_files_do_no_harm() {
        let files = Files::new(&temp_dir());
        files.create("name: A\n").unwrap();
        for name in ["B.yaml", ".hidden.yaml", "notes.txt"] {
            fs::write(files.folder.join(name), "x").unwrap();
        }
        fs::write(files.folder.join("bad.yaml"), "cards: 5\n").unwrap();
        fs::create_dir(files.folder.join("folder.yaml")).unwrap();
        assert_eq!(files.ids().unwrap(), ["a", "bad", "folder"]);
        let bad = files.read("bad").unwrap();
        assert_eq!((bad.name(), bad.workflow.is_err()), ("bad", true));
        assert!(matches!(files.read("folder"), Err(Problem::Refused(_))));
        for id in ["../a", "", "a/b", "A"] {
            assert_eq!(files.read(id), Err(Problem::Missing));
        }
    }
}
