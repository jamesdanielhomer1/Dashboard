//! The plugins that are on this server, kept up to date with their files. A plugin with a
//! mistake keeps its last good files, and the others never notice.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

use serde_json::{Value, json};

use super::manifest::{Manifest, Permission, Settings};
use crate::{
    config::{Stamp, stamp},
    defaults,
};

/// Where everything about plugins is.
#[derive(Clone)]
pub struct Places {
    pub settings: PathBuf,
    pub files: PathBuf,
    pub programs: PathBuf,
    pub sockets: PathBuf,
    pub units: PathBuf,
}

impl Default for Places {
    fn default() -> Self {
        Self {
            settings: defaults::PLUGIN_SETTINGS.into(),
            files: defaults::PLUGIN_FILES.into(),
            programs: defaults::PLUGIN_PROGRAMS.into(),
            sockets: defaults::PLUGIN_SOCKETS.into(),
            units: defaults::UNITS.into(),
        }
    }
}

impl Places {
    /// Everything in one folder, for trying a plugin without installing anything.
    pub fn under(dir: &Path) -> Self {
        Self {
            settings: dir.join("etc"),
            files: dir.join("lib"),
            programs: dir.join("bin"),
            sockets: dir.join("run"),
            units: dir.join("units"),
        }
    }

    pub fn settings_of(&self, id: &str) -> PathBuf {
        self.settings.join(format!("{id}.yaml"))
    }

    pub fn manifest_of(&self, id: &str) -> PathBuf {
        self.files.join(id).join("plugin.yaml")
    }

    pub fn socket_of(&self, id: &str, uid: u32) -> PathBuf {
        self.sockets.join(id).join(format!("{uid}.sock"))
    }

    /// Reads the files of one plugin.
    pub fn read(&self, id: &str) -> Result<(Manifest, Settings), String> {
        let read = |file: PathBuf| {
            let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()));
            Ok::<_, String>((text?, file))
        };
        let (text, file) = read(self.settings_of(id))?;
        let settings = Settings::parse(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        let (text, file) = read(self.manifest_of(id))?;
        let manifest = Manifest::parse(&text).map_err(|e| format!("{}: {e}", file.display()))?;
        if manifest.id != id {
            return Err(format!("{}: its id is not {id}", file.display()));
        }
        Ok((manifest, settings))
    }

    /// The ids that have a settings file.
    pub fn ids(&self) -> Vec<String> {
        let found = fs::read_dir(&self.settings).into_iter().flatten().flatten();
        let mut ids: Vec<_> = found
            .filter_map(|entry| Some(entry.file_name().to_str()?.strip_suffix(".yaml")?.into()))
            .filter(|id: &String| rules::is_plugin_id(id))
            .collect();
        ids.sort();
        ids
    }
}

#[derive(Clone)]
pub struct Plugin {
    /// Nothing if its files never worked since this program started.
    pub good: Option<Arc<(Manifest, Settings)>>,
    pub problem: Option<String>,
    seen: (Stamp, Stamp),
}

pub struct Plugins {
    pub places: Places,
    all: RwLock<BTreeMap<String, Plugin>>,
}

impl Plugins {
    pub fn load(places: Places) -> Self {
        let plugins = Self {
            places,
            all: RwLock::default(),
        };
        plugins.refresh();
        plugins
    }

    /// Whether there is such a plugin, on or off.
    pub fn has(&self, id: &str) -> bool {
        self.all.read().unwrap().contains_key(id)
    }

    /// What to allow a plugin that is added or updated, until a person says otherwise: all it
    /// asks for, except what was refused before.
    pub fn suggested(&self, new: &Manifest) -> Vec<Permission> {
        let all = self.all.read().unwrap();
        let old = all.get(&new.id).and_then(|plugin| plugin.good.as_deref());
        let refused = |permission: &Permission| {
            old.is_some_and(|(manifest, settings)| {
                manifest.permissions.contains(permission) && !settings.allowed.contains(permission)
            })
        };
        let asked = new.permissions.iter().copied();
        asked.filter(|one| !refused(one)).collect()
    }

    /// Reads what changed.
    pub fn refresh(&self) {
        let ids = self.places.ids();
        let before = self.all.read().unwrap().clone();
        let mut all = BTreeMap::new();
        for id in ids {
            let seen = (
                stamp(&self.places.settings_of(&id)),
                stamp(&self.places.manifest_of(&id)),
            );
            let old = before.get(&id);
            let plugin = match old {
                Some(old) if old.seen == seen => old.clone(),
                _ => match self.places.read(&id) {
                    Ok(good) => Plugin {
                        good: Some(Arc::new(good)),
                        problem: None,
                        seen,
                    },
                    Err(problem) => {
                        eprintln!("plugin {id}: {problem}");
                        Plugin {
                            good: old.and_then(|old| old.good.clone()),
                            problem: Some(problem),
                            seen,
                        }
                    }
                },
            };
            all.insert(id, plugin);
        }
        *self.all.write().unwrap() = all;
    }

    /// A plugin that this person may use now.
    pub fn for_person(&self, id: &str, user: &str) -> Option<Arc<(Manifest, Settings)>> {
        let good = self.switched_on(id)?;
        rules::may_use_plugin(good.1.on, &good.1.people, user).then_some(good)
    }

    pub fn switched_on(&self, id: &str) -> Option<Arc<(Manifest, Settings)>> {
        let good = self.all.read().unwrap().get(id)?.good.clone()?;
        good.1.on.then_some(good)
    }

    /// What the page needs to know. Plugins that are for other people are listed without their
    /// tiles, so that a tile can say why it is empty.
    pub fn list_for(&self, user: &str) -> Value {
        let all = self.all.read().unwrap();
        let list = all.iter().map(|(id, plugin)| {
            let Some((manifest, settings)) = plugin.good.as_deref() else {
                return json!({ "id": id, "name": id, "on": false, "yours": false,
                    "problem": plugin.problem });
            };
            let yours = settings.people.iter().any(|name| name == user);
            let usable = rules::may_use_plugin(settings.on, &settings.people, user);
            let mut entry = json!({
                "id": id, "name": manifest.name, "about": manifest.about,
                "icon": manifest.icon,
                "version": manifest.version, "on": settings.on, "yours": yours,
                "problem": plugin.problem, "allowed": settings.allowed,
                "permissions": manifest.permissions, "program": manifest.program,
                "network": manifest.network, "always": manifest.always,
                "tab": usable && manifest.tab, "tiles": [],
            });
            if usable {
                entry["page"] = manifest.page.as_str().into();
                if settings.allowed.contains(&Permission::Tiles) {
                    entry["tiles"] = json!(manifest.tiles);
                }
            }
            entry
        });
        list.collect()
    }

    pub fn problems(&self) -> Vec<(String, String)> {
        let all = self.all.read().unwrap();
        all.iter()
            .filter_map(|(id, plugin)| Some((id.clone(), plugin.problem.clone()?)))
            .collect()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{plugins::manifest::tests::GOOD, testing::temp_dir};

    pub fn places(dir: &Path) -> Places {
        let places = Places::under(dir);
        for folder in [
            &places.settings,
            &places.files,
            &places.programs,
            &places.sockets,
            &places.units,
        ] {
            fs::create_dir_all(folder).unwrap();
        }
        places
    }

    /// Puts the plugin "notes" in its places, for the person "alex".
    pub fn put(places: &Places) {
        let web = places.files.join("notes/web");
        fs::create_dir_all(&web).unwrap();
        fs::write(places.manifest_of("notes"), GOOD).unwrap();
        fs::write(web.join("index.html"), "<p>Notes</p>").unwrap();
        fs::write(places.settings_of("notes"), SETTINGS).unwrap();
    }

    pub const SETTINGS: &str = "version: 1\non: true\npeople: [alex]\nallowed: [tiles]\n";

    #[test]
    fn a_plugin_is_there_for_its_people_only() {
        let places = places(&temp_dir());
        put(&places);
        let plugins = Plugins::load(places.clone());
        assert!(plugins.for_person("notes", "alex").is_some());
        assert!(plugins.for_person("notes", "sam").is_none());
        assert!(plugins.for_person("other", "alex").is_none());
        let mine = plugins.list_for("alex");
        assert_eq!(mine[0]["tab"], true);
        assert_eq!(mine[0]["tiles"][0]["type"], "last");
        let sams = plugins.list_for("sam");
        assert_eq!(sams[0]["name"], "Notes");
        assert_eq!(sams[0]["tab"], false);
        assert_eq!(sams[0]["tiles"], json!([]));

        let off = SETTINGS.replace("on: true", "on: false");
        fs::write(places.settings_of("notes"), off).unwrap();
        plugins.refresh();
        assert!(plugins.for_person("notes", "alex").is_none());
        assert!(plugins.switched_on("notes").is_none());
        assert_eq!(plugins.list_for("alex")[0]["yours"], true);
        let less = SETTINGS.replace("[tiles]", "[]");
        fs::write(places.settings_of("notes"), less).unwrap();
        plugins.refresh();
        assert_eq!(plugins.list_for("alex")[0]["tiles"], json!([]));

        fs::remove_file(places.settings_of("notes")).unwrap();
        plugins.refresh();
        assert_eq!(plugins.list_for("alex"), json!([]));
    }

    #[test]
    fn an_update_does_not_suggest_what_was_refused() {
        let places = places(&temp_dir());
        put(&places);
        let more = |list: &str| {
            let text = GOOD.replace("permissions: [tiles]", &format!("permissions: [{list}]"));
            Manifest::parse(&text).unwrap()
        };
        let both = [Permission::Tiles, Permission::Notify];
        let plugins = Plugins::load(places.clone());
        assert_eq!(plugins.suggested(&more("tiles, notify")), both);
        let less = SETTINGS.replace("[tiles]", "[]");
        fs::write(places.settings_of("notes"), less).unwrap();
        plugins.refresh();
        assert_eq!(
            plugins.suggested(&more("tiles, notify")),
            [Permission::Notify]
        );
        fs::remove_file(places.settings_of("notes")).unwrap();
        plugins.refresh();
        assert_eq!(plugins.suggested(&more("tiles, notify")), both);
    }

    #[test]
    fn a_mistake_keeps_the_last_good_files_and_the_other_plugins() {
        let places = places(&temp_dir());
        put(&places);
        fs::write(places.settings_of("broken"), "on: maybe").unwrap();
        fs::write(places.settings_of("Not a name"), "").unwrap();
        let plugins = Plugins::load(places.clone());
        assert_eq!(plugins.problems().len(), 1);
        assert!(plugins.switched_on("broken").is_none());
        assert_eq!(plugins.list_for("alex")[0]["id"], "broken");
        assert!(plugins.for_person("notes", "alex").is_some());

        fs::write(places.manifest_of("notes"), "id: 5000").unwrap();
        plugins.refresh();
        assert!(plugins.for_person("notes", "alex").is_some());
        let problems = plugins.problems();
        assert!(problems.iter().any(|(id, _)| id == "notes"));
        // After a restart there is nothing good to fall back to
        assert!(Plugins::load(places.clone()).switched_on("notes").is_none());
        let other = GOOD.replace("id: notes", "id: other");
        fs::write(places.manifest_of("notes"), other).unwrap();
        assert!(places.read("notes").unwrap_err().contains("its id is not"));
    }
}
