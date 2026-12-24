//! A person's own files: dashboards, themes, and the order of their tabs. This runs in the
//! session process, as that person, so Linux itself decides what may be read and written.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    layout,
    pages::{Given, PAGES, due},
    rewrite, theme,
    yaml::{Mistake, read},
};
use crate::now;

const LONGEST_FILE: u64 = 256 * 1024;
const MOST_FILES: usize = 100;

/// The two kinds of files that a person can have many of.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Dashboards,
    Themes,
}

/// Why something was not done. The page treats each kind in its own way.
#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Problem {
    /// The YAML has a mistake.
    Mistake(Mistake),
    /// The file changed since the page read it.
    Changed,
    Missing,
    Refused {
        text: String,
    },
}

impl From<Mistake> for Problem {
    fn from(mistake: Mistake) -> Self {
        Self::Mistake(mistake)
    }
}

fn refused(text: impl Into<String>) -> Problem {
    Problem::Refused { text: text.into() }
}

type Answer = Result<Value, Problem>;

pub struct Files {
    /// `~/.config/mainlib`
    config: PathBuf,
    /// `~/.local/state/mainlib`: the last good version of each file, and deleted ones.
    state: PathBuf,
}

/// Names a version of a file by its content.
pub fn version(text: &str) -> String {
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, text.as_bytes());
    let bytes = hash.as_ref()[..12].iter();
    bytes.map(|b| format!("{b:02x}")).collect()
}

/// File names without `.yaml`. Nothing in them can lead to another folder.
pub fn is_id(id: &str) -> bool {
    let good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    (1..=40).contains(&id.len()) && !id.starts_with('-') && id.chars().all(good)
}

/// Turns a name into a file name: "My server!" becomes "my-server".
fn id_for(name: &str) -> String {
    let mut id = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c);
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
        if id.len() == 30 {
            break;
        }
    }
    let id = id.trim_end_matches('-');
    if id.is_empty() {
        "dashboard".into()
    } else {
        id.into()
    }
}

pub fn read_text(file: &Path) -> io::Result<String> {
    let meta = fs::metadata(file)?;
    if !meta.is_file() {
        return Err(io::Error::other("it is not a normal file"));
    }
    if meta.len() > LONGEST_FILE {
        return Err(io::Error::other("it is larger than 256 KB"));
    }
    fs::read_to_string(file)
}

/// Writes beside the target and renames, so a crash never leaves half a file. If the file is a
/// link, as people have who keep their settings elsewhere, the link stays.
pub fn write_text(file: &Path, text: &str) -> io::Result<()> {
    let file = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let folder = file.parent().unwrap_or(Path::new("/"));
    fs::create_dir_all(folder)?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let new = folder.join(format!(".{name}.new"));
    let written = (|| {
        let mut out = fs::File::create(&new)?;
        if let Ok(meta) = fs::metadata(&file) {
            out.set_permissions(meta.permissions())?;
        }
        io::Write::write_all(&mut out, text.as_bytes())?;
        out.sync_all()?;
        fs::rename(&new, &file)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written
}

impl Kind {
    fn folder(self) -> &'static str {
        match self {
            Self::Dashboards => "dashboards",
            Self::Themes => "themes",
        }
    }

    /// Checks the text of a file. The answer always has a `name`.
    pub fn check(self, text: &str) -> Result<Value, Mistake> {
        let item = read(text)?;
        match self {
            Self::Themes => theme::check(&item),
            Self::Dashboards => layout::check(&item).map(|dashboard| {
                let layout = dashboard.layout.map(|layout| layout.to_json());
                json!({ "name": dashboard.name, "layout": layout })
            }),
        }
    }
}

impl Files {
    pub fn new(home: &Path) -> Self {
        Self {
            config: home.join(".config/mainlib"),
            state: home.join(".local/state/mainlib"),
        }
    }

    fn file(&self, kind: Kind, id: &str) -> Result<PathBuf, Problem> {
        if !is_id(id) {
            return Err(Problem::Missing);
        }
        Ok(self.config.join(kind.folder()).join(format!("{id}.yaml")))
    }

    fn last_good(&self, kind: Kind, id: &str) -> PathBuf {
        self.state.join(kind.folder()).join(format!("{id}.yaml"))
    }

    /// The files of one kind in the order of their names, and those with a name that cannot
    /// be used.
    fn ids(&self, kind: Kind) -> Result<(Vec<String>, Vec<String>), Problem> {
        let folder = self.config.join(kind.folder());
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok((Vec::new(), Vec::new()));
            }
            Err(error) => return Err(cannot("read", &folder, &error)),
        };
        let mut names: Vec<_> = entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| !name.starts_with('.') && !name.ends_with('~'))
            .collect();
        names.sort();
        let mut ids = Vec::new();
        let mut ignored = Vec::new();
        for name in names {
            match name.strip_suffix(".yaml") {
                Some(id) if is_id(id) => ids.push(id.to_string()),
                _ => ignored.push(name),
            }
        }
        if ids.len() > MOST_FILES {
            ignored.extend(ids.drain(MOST_FILES..).map(|id| format!("{id}.yaml")));
        }
        ignored.truncate(MOST_FILES);
        Ok((ids, ignored))
    }

    /// Everything the page needs to show the tabs and the theme.
    pub fn list(&self) -> Answer {
        self.start()?;
        let (choices, choices_problem) = self.choices();
        let (mut ids, ignored) = self.ids(Kind::Dashboards)?;
        let tabs = choices["tabs"].as_array().cloned().unwrap_or_default();
        // Tabs that are not in the list come last: those of the program in its order, the rest by name.
        ids.sort_by_key(|id| {
            let tab = tabs.iter().position(|t| t == id);
            let page = PAGES.iter().position(|(page, _)| page == id);
            (tab.unwrap_or(usize::MAX), page.unwrap_or(usize::MAX))
        });
        let brief = |kind, id: &String| {
            let file = self.read(kind, id).ok()?;
            Some(json!({
                "id": id, "name": file["name"], "version": file["version"],
                "problem": file["problem"],
            }))
        };
        let dashboards: Vec<_> = ids
            .iter()
            .filter_map(|id| brief(Kind::Dashboards, id))
            .collect();
        let (themes, _) = self.ids(Kind::Themes)?;
        let themes: Vec<_> = themes
            .iter()
            .filter_map(|id| brief(Kind::Themes, id))
            .collect();
        let theme = match choices["theme"].as_str() {
            Some(id) => self.read(Kind::Themes, id).unwrap_or(Value::Null),
            None => Value::Null,
        };
        Ok(json!({
            "dashboards": dashboards, "ignored": ignored, "themes": themes, "theme": theme,
            "folder": self.config, "problem": choices_problem,
        }))
    }

    /// Gives the dashboards that come with the program, each of them once.
    fn start(&self) -> Result<(), Problem> {
        let new = !self.config.join(Kind::Dashboards.folder()).exists();
        let mut given = self.given();
        let now = |id: &str| {
            let file = self.file(Kind::Dashboards, id).ok()?;
            // A file that cannot be read is there all the same.
            file.exists()
                .then(|| read_text(&file).map_or(String::new(), |text| version(&text)))
        };
        let due = due(&given, new, now);
        if due.is_empty() {
            return Ok(());
        }
        let ids = self.ids(Kind::Dashboards)?.0;
        let mut room = MOST_FILES.saturating_sub(ids.len());
        for (id, text) in due {
            if !ids.iter().any(|have| have == id) {
                if room == 0 {
                    continue;
                }
                room -= 1;
            }
            let file = self.file(Kind::Dashboards, id)?;
            write_text(&file, text).map_err(|e| cannot("write", &file, &e))?;
            self.note(&mut given, id, text)?;
        }
        Ok(())
    }

    fn given_file(&self) -> PathBuf {
        self.state.join("pages.json")
    }

    fn given(&self) -> Given {
        let text = read_text(&self.given_file()).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    /// Writes down that a page was given. After each one, so that the next start goes on from there.
    fn note(&self, given: &mut Given, id: &str, text: &str) -> Result<(), Problem> {
        given.insert(id.into(), version(text));
        let file = self.given_file();
        write_text(&file, &json!(given).to_string()).map_err(|e| cannot("write", &file, &e))
    }

    /// Puts back the dashboards of the program that are not there any more.
    pub fn pages(&self) -> Answer {
        let (ids, _) = self.ids(Kind::Dashboards)?;
        let missing = PAGES.iter().filter(|(id, _)| !ids.iter().any(|i| i == id));
        let missing: Vec<_> = missing.take(MOST_FILES.saturating_sub(ids.len())).collect();
        let mut given = self.given();
        for (id, text) in &missing {
            self.write(Kind::Dashboards, id, text)?;
            self.note(&mut given, id, text)?;
        }
        let mut list = self.list()?;
        list["added"] = missing.len().into();
        Ok(list)
    }

    fn choices_file(&self) -> PathBuf {
        self.config.join("me.yaml")
    }

    fn choices(&self) -> (Value, Option<String>) {
        let none = json!({ "tabs": [], "theme": null });
        let text = match read_text(&self.choices_file()) {
            Ok(text) if text.trim().is_empty() => return (none, None),
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return (none, None),
            Err(error) => return (none, Some(format!("me.yaml: {error}"))),
        };
        match read(&text).and_then(|item| theme::check_choices(&item)) {
            Ok(choices) => (choices, None),
            Err(mistake) => (none, Some(format!("me.yaml: {mistake}"))),
        }
    }

    /// Changes the order of the tabs or the theme.
    pub fn choose(&self, tabs: Option<Vec<String>>, theme: Option<Option<String>>) -> Answer {
        let file = self.choices_file();
        let (before, problem) = self.choices();
        if let Some(problem) = problem {
            let words = format!("{problem}. Correct it in {}", file.display());
            return Err(refused(words));
        }
        let mut wanted = before.clone();
        if let Some(tabs) = tabs {
            if tabs.len() > MOST_FILES || !tabs.iter().all(|id| is_id(id)) {
                return Err(refused("these are not names of dashboards"));
            }
            wanted["tabs"] = json!(tabs);
        }
        if let Some(theme) = theme {
            if let Some(id) = &theme
                && !self.file(Kind::Themes, id)?.exists()
            {
                return Err(Problem::Missing);
            }
            wanted["theme"] = json!(theme);
        }
        let text = read_text(&file).unwrap_or_default();
        let text = if text.trim().is_empty() {
            "# Your own choices on the dashboard page\nversion: 1\n"
        } else {
            &text
        };
        // What is empty is left out of the file.
        let given = |choices: &Value| {
            let mut map = choices.as_object().cloned().unwrap_or_default();
            map.retain(|_, value| !value.is_null() && *value != json!([]));
            map
        };
        let lines: Vec<_> = text.lines().map(str::to_string).collect();
        let text = rewrite::change(&lines, &given(&before), &given(&wanted))
            .ok_or_else(|| refused(format!("change {} by hand", file.display())))?;
        let text = text + "\n";
        let made = read(&text).and_then(|item| theme::check_choices(&item))?;
        if made != wanted {
            return Err(refused(format!("change {} by hand", file.display())));
        }
        write_text(&file, &text).map_err(|e| cannot("write", &file, &e))?;
        self.list()
    }

    /// One file: its text, and what it says. If it has a mistake, `problem` names it and the
    /// rest comes from the last good version, if there is one.
    pub fn read(&self, kind: Kind, id: &str) -> Answer {
        let file = self.file(kind, id)?;
        let text = match read_text(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(Problem::Missing),
            // One file that cannot be read must not hide the others.
            Err(error) => {
                let mistake = Mistake::new(0, format!("it cannot be read: {error}"));
                return Ok(self.describe(kind, id, "", Err(mistake)));
            }
        };
        let checked = kind.check(&text);
        if checked.is_ok() {
            let copy = self.last_good(kind, id);
            if read_text(&copy).ok().as_ref() != Some(&text) {
                // Without the copy, only a later mistake would show less.
                let _ = write_text(&copy, &text);
            }
        }
        Ok(self.describe(kind, id, &text, checked))
    }

    fn describe(&self, kind: Kind, id: &str, text: &str, checked: Result<Value, Mistake>) -> Value {
        let (mut content, problem) = match checked {
            Ok(content) => (content, None),
            Err(mistake) => {
                let old = read_text(&self.last_good(kind, id)).ok();
                let old = old.and_then(|text| kind.check(&text).ok());
                (old.unwrap_or_else(|| json!({ "name": id })), Some(mistake))
            }
        };
        content["id"] = id.into();
        content["text"] = text.into();
        content["version"] = version(text).into();
        content["problem"] = json!(problem);
        content
    }

    fn write(&self, kind: Kind, id: &str, text: &str) -> Answer {
        let file = self.file(kind, id)?;
        if text.len() as u64 > LONGEST_FILE {
            return Err(refused("this is larger than 256 KB"));
        }
        kind.check(text)?;
        write_text(&file, text).map_err(|e| cannot("write", &file, &e))?;
        self.read(kind, id)
    }

    /// Saves a file, unless someone else changed it since `version`.
    pub fn save(&self, kind: Kind, id: &str, seen: &str, text: &str) -> Answer {
        let now = self.read(kind, id)?;
        if now["version"] != seen {
            return Err(Problem::Changed);
        }
        self.write(kind, id, text)
    }

    /// Adds a file. Its file name comes from the name in it.
    pub fn create(&self, kind: Kind, text: &str) -> Answer {
        let name = kind.check(text)?["name"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let (ids, _) = self.ids(kind)?;
        if ids.len() >= MOST_FILES {
            return Err(refused(format!("there can be at most {MOST_FILES}")));
        }
        let first = id_for(&name);
        let id = (1..)
            .map(|n| {
                if n == 1 {
                    first.clone()
                } else {
                    format!("{first}-{n}")
                }
            })
            .find(|id| self.file(kind, id).is_ok_and(|file| !file.exists()))
            .unwrap_or(first);
        self.write(kind, &id, text)
    }

    /// Takes a file away. It is kept in the state folder, so it can be put back by hand.
    pub fn delete(&self, kind: Kind, id: &str) -> Answer {
        let file = self.file(kind, id)?;
        let (ids, _) = self.ids(kind)?;
        if !ids.iter().any(|other| other == id) {
            return Err(Problem::Missing);
        }
        if kind == Kind::Dashboards && ids.len() == 1 {
            return Err(refused("this is your only dashboard"));
        }
        let kept = self.state.join("deleted").join(kind.folder());
        let kept = kept.join(format!("{id}-{}.yaml", now()));
        let moved = read_text(&file)
            .and_then(|text| write_text(&kept, &text))
            .and_then(|()| fs::remove_file(&file));
        moved.map_err(|e| cannot("delete", &file, &e))?;
        let _ = fs::remove_file(self.last_good(kind, id));
        self.list().map(|mut list| {
            list["kept"] = json!(kept);
            list
        })
    }
}

fn cannot(what: &str, file: &Path, error: &io::Error) -> Problem {
    refused(format!("could not {what} {}: {error}", file.display()))
}

/// Puts a layout into the text of a dashboard. Without text, it starts a new one.
pub fn arrange(text: Option<&str>, name: &str, layout: &Value) -> Answer {
    let text = match text {
        Some(text) => rewrite::rewrite(text, name, layout)?,
        None => rewrite::fresh(name, layout)?,
    };
    let mut made = Kind::Dashboards.check(&text)?;
    made["text"] = text.into();
    Ok(made)
}

/// Puts changed values into the text of a theme. Without text, it starts a new one.
pub fn restyle(text: &str, theme: &Value) -> Answer {
    let text = theme::rewrite(text, theme)?;
    let mut made = Kind::Themes.check(&text)?;
    made["text"] = text.into();
    Ok(made)
}

/// One tile as YAML, and back.
pub fn tile(tile: Option<Value>, text: Option<&str>) -> Answer {
    if let Some(tile) = tile {
        return Ok(json!({ "text": rewrite::tile_text(&tile)? }));
    }
    let node = layout::layout_of(&read(text.unwrap_or_default())?)?;
    match node {
        Some(node) if node.list.is_none() => {
            let mut tile = Value::Object(node.settings);
            if let Some(tile) = tile.as_object_mut() {
                tile.remove("size");
            }
            Ok(json!({ "tile": tile }))
        }
        _ => Err(Mistake::new(1, "write one tile here, starting with its type").into()),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;
    use crate::{dashboards::pages::OVERVIEW, testing::temp_dir};

    const SMALL: &str = "name: My server!\nlayout: {type: audit}\n";

    fn files() -> (PathBuf, Files) {
        let home = temp_dir();
        let files = Files::new(&home);
        (home, files)
    }

    fn ids(list: &Value, what: &str) -> Vec<String> {
        let list = list[what].as_array().unwrap();
        list.iter()
            .map(|d| d["id"].as_str().unwrap().to_string())
            .collect()
    }

    /// Those that come with the program, in the order of their tabs.
    const ALL: [&str; 7] = [
        "overview",
        "live",
        "containers",
        "storage",
        "services",
        "monitoring",
        "admin",
    ];

    #[test]
    fn a_new_person_gets_the_overview() {
        let (home, files) = files();
        let list = files.list().unwrap();
        assert_eq!(ids(&list, "dashboards"), ALL);
        assert_eq!(list["dashboards"][0]["name"], "Overview");
        assert_eq!(list["theme"], Value::Null);
        assert!(
            home.join(".config/mainlib/dashboards/overview.yaml")
                .exists()
        );
        let one = files.read(Kind::Dashboards, "overview").unwrap();
        assert_eq!(one["text"], OVERVIEW);
        assert_eq!(one["problem"], Value::Null);
        assert_eq!(one["layout"]["rows"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn dashboards_come_go_and_keep_their_order() {
        let (home, files) = files();
        files.list().unwrap();
        let one = files.create(Kind::Dashboards, SMALL).unwrap();
        assert_eq!(
            (&one["id"], &one["name"]),
            (&"my-server".into(), &"My server!".into())
        );
        let two = files.create(Kind::Dashboards, SMALL).unwrap();
        assert_eq!(two["id"], "my-server-2");
        let order = ["my-server-2", "overview", "no"].map(String::from).to_vec();
        let list = files.choose(Some(order), None).unwrap();
        assert_eq!(
            ids(&list, "dashboards"),
            [&["my-server-2"], &ALL[..], &["my-server"]].concat()
        );
        assert!(files.choose(Some(vec!["../x".into()]), None).is_err());

        let list = files.delete(Kind::Dashboards, "overview").unwrap();
        let kept = fs::read_to_string(list["kept"].as_str().unwrap()).unwrap();
        assert_eq!(kept, OVERVIEW);
        for id in &ALL[1..] {
            files.delete(Kind::Dashboards, id).unwrap();
        }
        files.delete(Kind::Dashboards, "my-server").unwrap();
        let last = files.delete(Kind::Dashboards, "my-server-2").unwrap_err();
        assert!(matches!(last, Problem::Refused { text } if text.contains("only")));
        assert_eq!(
            files.delete(Kind::Dashboards, "nope"),
            Err(Problem::Missing)
        );
        assert!(
            home.join(".config/mainlib/dashboards/my-server-2.yaml")
                .exists()
        );
    }

    #[test]
    fn pages_that_were_deleted_come_back_only_when_asked() {
        let (home, files) = files();
        files.list().unwrap();
        files.delete(Kind::Dashboards, "live").unwrap();
        files.delete(Kind::Dashboards, "admin").unwrap();
        assert_eq!(ids(&files.list().unwrap(), "dashboards").len(), 5);
        let folder = home.join(".config/mainlib/dashboards");
        fs::write(folder.join("storage.yaml"), SMALL).unwrap();
        let list = files.pages().unwrap();
        assert_eq!(list["added"], 2);
        assert_eq!(ids(&list, "dashboards"), ALL);
        let mine = fs::read_to_string(folder.join("storage.yaml")).unwrap();
        assert_eq!(mine, SMALL);
        assert_eq!(files.pages().unwrap()["added"], 0);
        // What came back is known, also when nothing was written down before
        let note = home.join(".local/state/mainlib/pages.json");
        let given = fs::read_to_string(&note).unwrap();
        fs::write(&note, "{}").unwrap();
        files.delete(Kind::Dashboards, "live").unwrap();
        files.pages().unwrap();
        let live: Given = serde_json::from_str(&fs::read_to_string(&note).unwrap()).unwrap();
        let all: Given = serde_json::from_str(&given).unwrap();
        assert_eq!(live["live"], all["live"]);
        // With a full folder there is room for none
        for i in ALL.len()..MOST_FILES {
            fs::write(folder.join(format!("n{i}.yaml")), SMALL).unwrap();
        }
        fs::rename(folder.join("live.yaml"), folder.join("n.yaml")).unwrap();
        assert_eq!(files.pages().unwrap()["added"], 0);
    }

    #[test]
    fn a_first_start_that_broke_off_goes_on_later() {
        let (home, files) = files();
        let folder = home.join(".config/mainlib/dashboards");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("overview.yaml"), OVERVIEW).unwrap();
        assert_eq!(ids(&files.list().unwrap(), "dashboards"), ALL);
    }

    #[test]
    fn new_pages_only_fill_the_room_there_is() {
        let (home, files) = files();
        let folder = home.join(".config/mainlib/dashboards");
        fs::create_dir_all(&folder).unwrap();
        // The overview of an earlier start, 97 of their own, and so room for two
        fs::write(folder.join("overview.yaml"), OVERVIEW).unwrap();
        for i in 0..MOST_FILES - 3 {
            fs::write(folder.join(format!("n{i}.yaml")), SMALL).unwrap();
        }
        let list = files.list().unwrap();
        assert_eq!(ids(&list, "dashboards").len(), MOST_FILES);
        for (id, there) in [("live", true), ("containers", true), ("storage", false)] {
            assert_eq!(folder.join(format!("{id}.yaml")).exists(), there, "{id}");
        }
        // The rest come when there is room
        fs::remove_file(folder.join("n0.yaml")).unwrap();
        files.list().unwrap();
        assert!(folder.join("storage.yaml").exists());
        assert!(!folder.join("services.yaml").exists());
    }

    #[test]
    fn an_untouched_page_follows_the_program() {
        let (home, files) = files();
        files.list().unwrap();
        let live = home.join(".config/mainlib/dashboards/live.yaml");
        let note = home.join(".local/state/mainlib/pages.json");
        let before = fs::read_to_string(&live).unwrap();
        // As if an earlier program gave another text
        let given = fs::read_to_string(&note).unwrap();
        fs::write(&note, given.replace(&version(&before), &version(SMALL))).unwrap();
        fs::write(&live, SMALL).unwrap();
        files.list().unwrap();
        assert_eq!(fs::read_to_string(&live).unwrap(), before);
        assert_eq!(fs::read_to_string(&note).unwrap(), given);
        // What a person changed stays
        fs::write(&live, SMALL).unwrap();
        files.list().unwrap();
        assert_eq!(fs::read_to_string(&live).unwrap(), SMALL);
    }

    #[test]
    fn a_change_made_elsewhere_is_never_overwritten() {
        let (home, files) = files();
        let one = files.create(Kind::Dashboards, SMALL).unwrap();
        let seen = one["version"].as_str().unwrap();
        let new = SMALL.replace("server!", "box");
        let saved = files
            .save(Kind::Dashboards, "my-server", seen, &new)
            .unwrap();
        assert_eq!(saved["name"], "My box");
        let again = files.save(Kind::Dashboards, "my-server", seen, SMALL);
        assert_eq!(again, Err(Problem::Changed));
        let file = home.join(".config/mainlib/dashboards/my-server.yaml");
        assert_eq!(fs::read_to_string(file).unwrap(), new);
        let bad = files.save(
            Kind::Dashboards,
            "my-server",
            saved["version"].as_str().unwrap(),
            "name: A\nlayout: 5\n",
        );
        assert!(matches!(bad, Err(Problem::Mistake(m)) if m.line == 2));
    }

    #[test]
    fn a_mistake_shows_the_last_good_version_and_the_line() {
        let (home, files) = files();
        files.create(Kind::Dashboards, SMALL).unwrap();
        let file = home.join(".config/mainlib/dashboards/my-server.yaml");
        fs::write(&file, "name: Broken\nlayout: {type: graph}\n").unwrap();
        let one = files.read(Kind::Dashboards, "my-server").unwrap();
        assert_eq!(one["problem"]["line"], 2);
        assert_eq!(one["name"], "My server!");
        assert_eq!(one["layout"]["type"], "audit");
        assert!(one["text"].as_str().unwrap().contains("graph"));
        // It can be corrected from the page
        let seen = one["version"].as_str().unwrap();
        files
            .save(Kind::Dashboards, "my-server", seen, SMALL)
            .unwrap();
        // Files that cannot be read leave the others alone
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        fs::write(file.with_file_name("Big Name.yaml"), SMALL).unwrap();
        fs::write(file.with_file_name("other.yaml"), SMALL).unwrap();
        fs::write(file.with_file_name(".other.yaml.swp"), "").unwrap();
        let list = files.list().unwrap();
        assert_eq!(ids(&list, "dashboards"), ["my-server", "other"]);
        assert_eq!(list["ignored"], json!(["Big Name.yaml"]));
        let words = list["dashboards"][0]["problem"]["text"].as_str().unwrap();
        assert!(words.contains("not a normal file"), "{words}");
    }

    #[test]
    fn stray_files_never_push_dashboards_out() {
        let (home, files) = files();
        files.create(Kind::Dashboards, SMALL).unwrap();
        let folder = home.join(".config/mainlib/dashboards");
        for i in 0..MOST_FILES {
            fs::write(folder.join(format!("A{i}.txt")), "").unwrap();
        }
        assert_eq!(ids(&files.list().unwrap(), "dashboards"), ["my-server"]);
        for i in 1..MOST_FILES {
            fs::write(folder.join(format!("a{i}.yaml")), SMALL).unwrap();
        }
        let full = files.create(Kind::Dashboards, SMALL).unwrap_err();
        assert!(matches!(full, Problem::Refused { text } if text.contains("at most")));
    }

    #[test]
    fn names_never_lead_out_of_the_folder() {
        let (_, files) = files();
        for id in ["../me", "", "a/b", ".x", "-x", "A", &"x".repeat(41)] {
            assert_eq!(files.read(Kind::Dashboards, id), Err(Problem::Missing));
            assert_eq!(files.delete(Kind::Dashboards, id), Err(Problem::Missing));
        }
        assert_eq!(id_for("  Ünï & co. 2 "), "n-co-2");
        assert_eq!(id_for("日本"), "dashboard");
        assert!(is_id(&id_for(&"long name ".repeat(9))));
    }

    #[test]
    fn links_and_rights_of_a_file_stay() {
        let (home, files) = files();
        files.list().unwrap();
        let folder = home.join(".config/mainlib/dashboards");
        let elsewhere = home.join("dotfiles.yaml");
        fs::write(&elsewhere, SMALL).unwrap();
        fs::set_permissions(&elsewhere, fs::Permissions::from_mode(0o640)).unwrap();
        symlink(&elsewhere, folder.join("linked.yaml")).unwrap();
        let one = files.read(Kind::Dashboards, "linked").unwrap();
        let new = SMALL.replace("audit", "system");
        let seen = one["version"].as_str().unwrap();
        files.save(Kind::Dashboards, "linked", seen, &new).unwrap();
        assert_eq!(fs::read_to_string(&elsewhere).unwrap(), new);
        let mode = fs::metadata(&elsewhere).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        assert!(folder.join("linked.yaml").is_symlink());
        let left: Vec<_> = fs::read_dir(&home).unwrap().flatten().collect();
        assert_eq!(left.len(), 3, "a temporary file is left: {left:?}");
    }

    #[test]
    fn a_theme_can_be_chosen_and_comments_stay() {
        let (home, files) = files();
        let theme = files.create(Kind::Themes, "name: 'No'\n").unwrap();
        assert_eq!(theme["id"], "no");
        let file = home.join(".config/mainlib/me.yaml");
        fs::write(&file, "# mine\ntabs: [a] # first\n").unwrap();
        let list = files.choose(None, Some(Some("no".into()))).unwrap();
        assert_eq!(list["theme"]["name"], "No");
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("# mine\ntabs: [a] # first\n"), "{text}");
        assert_eq!(
            files.choose(None, Some(Some("nope".into()))),
            Err(Problem::Missing)
        );
        let list = files.choose(None, Some(None)).unwrap();
        assert_eq!(list["theme"], Value::Null);
        fs::write(&file, "tabs: 5\n").unwrap();
        let list = files.list().unwrap();
        assert_eq!(list["problem"], "me.yaml: Line 1: tabs must be a list");
        assert!(files.choose(None, Some(None)).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "tabs: 5\n");
    }

    #[test]
    fn tiles_go_to_yaml_and_back() {
        let made = tile(
            Some(json!({ "type": "stat", "metric": "cpu", "size": 5 })),
            None,
        );
        assert_eq!(made.unwrap()["text"], "type: stat\nmetric: cpu\n");
        let back = tile(None, Some("type: stat\nmetric: cpu\nsize: 3\n")).unwrap();
        assert_eq!(back["tile"], json!({ "type": "stat", "metric": "cpu" }));
        assert!(tile(None, Some("rows: [{type: audit}]")).is_err());
        assert!(tile(None, Some("")).is_err());
        let made = arrange(None, "A", &json!({ "type": "audit" })).unwrap();
        assert_eq!(made["layout"]["type"], "audit");
        assert!(made["text"].as_str().unwrap().starts_with("version: 1\n"));
    }

    #[test]
    fn a_file_may_be_as_long_as_the_limit_and_no_longer() {
        let file = temp_dir().join("long.yaml");
        fs::write(&file, vec![b'#'; LONGEST_FILE as usize]).unwrap();
        assert!(read_text(&file).is_ok());
        fs::write(&file, vec![b'#'; LONGEST_FILE as usize + 1]).unwrap();
        assert!(read_text(&file).is_err());
    }

    #[test]
    fn a_folder_that_cannot_be_read_is_not_an_empty_one() {
        let (home, files) = files();
        let config = home.join(".config/mainlib");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("themes"), "").unwrap();
        assert!(matches!(files.list(), Err(Problem::Refused { .. })));
        fs::remove_file(config.join("themes")).unwrap();
        // A file of choices that says nothing is fine, one that cannot be read is told
        let problem = |list: Value| list["problem"].clone();
        for text in ["\n", "tabs: []\ntheme:\n"] {
            fs::write(config.join("me.yaml"), text).unwrap();
            assert_eq!(problem(files.list().unwrap()), Value::Null, "{text}");
        }
        fs::remove_file(config.join("me.yaml")).unwrap();
        fs::create_dir(config.join("me.yaml")).unwrap();
        assert_ne!(problem(files.list().unwrap()), Value::Null);
    }

    #[test]
    fn a_hundred_files_and_tabs_are_not_too_many() {
        let (home, files) = files();
        files.create(Kind::Dashboards, SMALL).unwrap();
        let folder = home.join(".config/mainlib/dashboards");
        for i in 1..MOST_FILES {
            fs::write(folder.join(format!("n{i}.yaml")), SMALL).unwrap();
        }
        let list = files.list().unwrap();
        assert_eq!(ids(&list, "dashboards").len(), MOST_FILES);
        assert_eq!(list["ignored"], json!([]));
        fs::write(folder.join("z.yaml"), SMALL).unwrap();
        let list = files.list().unwrap();
        assert_eq!(ids(&list, "dashboards").len(), MOST_FILES);
        assert_eq!(list["ignored"], json!(["z.yaml"]));

        let tabs = |n: usize| (0..n).map(|i| format!("n{i}")).collect();
        assert!(files.choose(Some(tabs(MOST_FILES)), None).is_ok());
        assert!(files.choose(Some(tabs(MOST_FILES + 1)), None).is_err());
    }
}
