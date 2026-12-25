//! The two files of a plugin. `plugin.yaml` comes with it and says what it is. The settings
//! in /etc/mainlib/plugins say what a person allowed, so an update cannot give itself more.

use serde::{Deserialize, Serialize};

use crate::config::from_yaml;

/// What a plugin can ask for. Only what works is in this list.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Tiles,
    Notify,
}

impl Permission {
    pub fn words(self) -> &'static str {
        match self {
            Self::Tiles => "fill its own tiles on your dashboards",
            Self::Notify => "show you short notes",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Tiles => "tiles",
            Self::Notify => "notify",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Tile {
    /// A dashboard file names it as plugin/type.
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub about: String,
    /// Seconds between updates.
    #[serde(default = "every")]
    pub every: u32,
    /// Names of its own settings, which are all text and may be left out.
    #[serde(default)]
    pub settings: Vec<String>,
}

const MOST_JOBS: u8 = 4;

fn every() -> u32 {
    5
}

fn plug() -> String {
    "plug".into()
}

fn index() -> String {
    "index.html".into()
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub about: String,
    /// The name of a picture in `web/dom.js`, for its tab.
    #[serde(default = "plug")]
    pub icon: String,
    pub version: String,
    /// The version of this interface that it was written for.
    pub api: u32,
    /// Whether it has a tab beside the dashboards.
    #[serde(default)]
    pub tab: bool,
    /// The file in its `web` folder that the tab opens.
    #[serde(default = "index")]
    pub page: String,
    /// The file name of its program, if it has one.
    #[serde(default)]
    pub program: Option<String>,
    /// Whether the program runs all the time, or only starts when it is first needed.
    #[serde(default)]
    pub always: bool,
    /// Whether the program may use the network.
    #[serde(default)]
    pub network: bool,
    /// How many locked-away jobs it can run side by side, for work that is not to be trusted.
    #[serde(default)]
    pub jobs: u8,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(default)]
    pub tiles: Vec<Tile>,
}

/// A plain file name: no folders, nothing hidden.
pub fn is_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn is_line(text: &str, longest: usize) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= longest
        && !text.chars().any(char::is_control)
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, String> {
        let manifest: Self = from_yaml(text)?;
        manifest.check()?;
        Ok(manifest)
    }

    fn check(&self) -> Result<(), String> {
        let no = |words: String| Err(words);
        if self.api != 1 {
            return no(format!("api: {} is not known here; use 1", self.api));
        }
        if !rules::is_plugin_id(&self.id) {
            return no("id: use small letters, digits and dashes".into());
        }
        for (name, text, longest) in [
            ("name", &self.name, 30),
            ("about", &self.about, 200),
            ("version", &self.version, 30),
            ("icon", &self.icon, 20),
        ] {
            if !is_line(text, longest) {
                return no(format!("{name}: use one line of at most {longest} letters"));
            }
        }
        if !is_file_name(&self.page) {
            return no("page: use the name of a file in the web folder".into());
        }
        // The prefix keeps it from taking the place of another program in /usr/local/bin.
        if let Some(program) = &self.program
            && !(is_file_name(program) && program.starts_with("mainlib-"))
        {
            return no("program: use a file name that starts with mainlib-".into());
        }
        if self.program.is_none() && (self.always || self.network || self.jobs > 0) {
            return no("always, network and jobs are for plugins with a program".into());
        }
        if self.jobs > MOST_JOBS {
            return no(format!("jobs: use a number up to {MOST_JOBS}"));
        }
        if !self.tiles.is_empty()
            && (self.program.is_none() || !self.permissions.contains(&Permission::Tiles))
        {
            return no("tiles need a program and the permission tiles".into());
        }
        for (i, tile) in self.tiles.iter().enumerate() {
            if !rules::is_plugin_id(&tile.kind) {
                return no("tiles: a type has small letters, digits and dashes".into());
            }
            if self.tiles[..i].iter().any(|t| t.kind == tile.kind) {
                return no(format!("tiles: {} is there twice", tile.kind));
            }
            if !is_line(&tile.name, 40) || tile.about.chars().any(char::is_control) {
                return no("tiles: a name is one line of at most 40 letters".into());
            }
            if let Some(bad) = tile.settings.iter().find(|n| {
                !rules::is_plugin_id(n) || ["type", "size", "title", "from"].contains(&n.as_str())
            }) {
                return no(format!("tiles: a setting cannot be called {bad:?}"));
            }
            if !(1..=3600).contains(&tile.every) {
                return no("tiles: every is 1 to 3600 seconds".into());
            }
        }
        Ok(())
    }
}

/// What a person decided about a plugin.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub version: u32,
    /// Whether it is switched on.
    pub on: bool,
    /// Linux users who may use it.
    pub people: Vec<String>,
    pub allowed: Vec<Permission>,
}

impl Settings {
    pub fn parse(text: &str) -> Result<Self, String> {
        let settings: Self = from_yaml(text)?;
        if settings.version != 1 {
            return Err(format!("version: {} is not known; use 1", settings.version));
        }
        if let Some(bad) = settings.people.iter().find(|n| !rules::is_user_name(n)) {
            return Err(format!("people: {bad:?} is not a Linux user name"));
        }
        Ok(settings)
    }

    pub fn to_yaml(&self, id: &str) -> String {
        // Every value here was checked, so none needs quotes except a name YAML could misread.
        let people: Vec<_> = self.people.iter().map(|n| format!("\"{n}\"")).collect();
        let allowed: Vec<_> = self.allowed.iter().map(|p| p.name()).collect();
        format!(
            "# What you decided about the plugin {id}. Change it with: sudo mainlib plugin\n\
             version: 1\non: {}\n# Linux users who may use it. Its program runs as them.\n\
             people: [{}]\nallowed: [{}]\n",
            self.on,
            people.join(", "),
            allowed.join(", ")
        )
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const GOOD: &str = "id: notes\nname: Notes\nabout: Keeps notes\nversion: 1.0.0\napi: 1\n\
         tab: true\nprogram: mainlib-notes\npermissions: [tiles]\n\
         tiles:\n  - {type: last, name: Last note}\n";

    #[test]
    fn a_short_file_is_enough() {
        let notes = Manifest::parse(GOOD).unwrap();
        assert_eq!(notes.page, "index.html");
        assert_eq!(notes.tiles[0].every, 5);
        assert_eq!(notes.icon, "plug");
        assert!(!notes.network && !notes.always);
        let least = "id: a\nname: A\nabout: B\nversion: \"1\"\napi: 1\n";
        assert!(Manifest::parse(least).is_ok());
    }

    #[test]
    fn mistakes_are_named() {
        for (from, to, expected) in [
            ("api: 1", "api: 2", "api"),
            ("id: notes", "id: ../notes", "id:"),
            ("name: Notes", "name: \"\"", "name:"),
            ("tab: true", "tabs: true", "ine 6"),
            ("tab: true", "page: ../x.html", "page:"),
            ("mainlib-notes", "bash", "program:"),
            ("mainlib-notes", "mainlib-/x", "program:"),
            ("tab: true", "jobs: 5", "jobs: use"),
            ("program: mainlib-notes\n", "", "tiles need"),
            ("Last note}", "L, settings: [note, size]}", "\"size\""),
            ("[tiles]", "[notify]", "tiles need"),
            ("[tiles]", "[tiles, root]", "ine 8"),
            ("type: last", "type: La/st", "a type has"),
            ("name: Last note}", "name: L, every: 0}", "3600"),
            ("Last note}", "L}\n  - {type: last, name: M}", "there twice"),
        ] {
            let error = Manifest::parse(&GOOD.replace(from, to)).unwrap_err();
            assert!(error.contains(expected), "{error:?} lacks {expected:?}");
        }
        let alone = "id: a\nname: A\nabout: B\nversion: \"1\"\napi: 1\nnetwork: true\n";
        assert!(Manifest::parse(alone).unwrap_err().contains("network"));
        let alone = alone.replace("network: true", "jobs: 1");
        assert!(Manifest::parse(&alone).unwrap_err().contains("jobs"));
        let most = GOOD.replace("tab: true", "jobs: 4");
        assert_eq!(Manifest::parse(&most).unwrap().jobs, 4);
    }

    #[test]
    fn settings_read_back_the_same() {
        let settings = Settings {
            version: 1,
            on: true,
            people: vec!["alex".into(), "no".into()],
            allowed: vec![Permission::Tiles, Permission::Notify],
        };
        assert_eq!(Settings::parse(&settings.to_yaml("notes")), Ok(settings));
        let bad = |text: &str| Settings::parse(text).is_err();
        assert!(bad("version: 2\non: true\npeople: []\nallowed: []\n"));
        assert!(bad("version: 1\non: true\npeople: ['-x']\nallowed: []\n"));
        assert!(bad("version: 1\non: true\npeople: []\nallowed: [root]\n"));
        assert!(bad("version: 1\non: true\npeople: []\n"));
    }
}
