//! Which Blender there is, and what works with it on this server.

use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use plugin_kit::Refusal;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::settings::OLDEST;

/// Jobs only see these folders, so a Blender anywhere else cannot be used.
const SEEN_BY_JOBS: [&str; 3] = ["/usr/", "/opt/", "/nix/store/"];

/// A graphics card or processor that rendered something.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Device {
    /// "cpu", or the way to reach a card, such as OPTIX.
    pub kind: String,
    pub name: String,
}

/// What was found out by trying.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Ability {
    /// The program, its age and the last start of the server. If one changes, it is tried again.
    pub of: String,
    pub path: PathBuf,
    pub version: String,
    /// What Cycles can use, the best card first and the processor last.
    pub devices: Vec<Device>,
    /// What EEVEE draws with, or nothing if it does not work.
    pub eevee: Option<String>,
    /// Why nothing works.
    pub problem: Option<String>,
    /// False while it is still being tried.
    pub known: bool,
}

/// Looks in the usual places. Newer ones by name come first in /opt.
pub fn find(wanted: Option<&str>, root: &Path) -> Result<PathBuf, String> {
    let under = |path: &str| root.join(path.trim_start_matches('/'));
    let found = match wanted {
        Some(path) => vec![under(path)],
        None => {
            let opt = fs::read_dir(under("/opt")).into_iter().flatten().flatten();
            let mut found: Vec<_> = opt
                .filter(|e| e.file_name().to_string_lossy().starts_with("blender"))
                .map(|e| e.path().join("blender"))
                .collect();
            found.sort_by_key(|path| numbers(&path.to_string_lossy()));
            found.reverse();
            found.push(under("/usr/local/bin/blender"));
            found.push(under("/usr/bin/blender"));
            found
        }
    };
    let Some(program) = found.iter().find(|path| path.is_file()) else {
        return Err(match wanted {
            Some(path) => format!("There is no program at {path}, which blender.yaml names."),
            None => "Blender is not on this server.".into(),
        });
    };
    let real = fs::canonicalize(program).map_err(|e| e.to_string())?;
    let seen = real.strip_prefix(root).unwrap_or(&real);
    let seen = Path::new("/").join(seen);
    if !SEEN_BY_JOBS.iter().any(|folder| seen.starts_with(folder)) {
        return Err(format!(
            "{} cannot be used, because locked-away jobs only see /usr and /opt. \
             Put Blender in /opt.",
            seen.display()
        ));
    }
    Ok(real)
}

/// The numbers in a name, so that 5.10 comes after 5.9.
fn numbers(text: &str) -> Vec<u64> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .collect()
}

/// Changes when the program does, or when the server started again, maybe with another card.
pub fn mark(program: &Path) -> String {
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
    let age = fs::metadata(program).map_or((0, 0), |m| (m.mtime(), m.size()));
    format!("{} {age:?} {}", program.display(), boot.trim())
}

impl Ability {
    /// Takes in what job.py reports while trying. Gives what it is trying now, so that a
    /// graphics driver that crashes Blender is left out the next time.
    pub fn learn(&mut self, report: &Value, trying: &mut Option<String>) {
        let what = report["what"].as_str().unwrap_or_default().to_string();
        match report["report"].as_str() {
            Some("version") => {
                self.version = report["version"].as_str().unwrap_or_default().into();
            }
            Some("trying") => *trying = Some(what),
            Some("works") => {
                *trying = None;
                let name = report["name"].as_str().unwrap_or_default().to_string();
                match what.as_str() {
                    "eevee" => self.eevee = Some(name),
                    "cpu" => self.devices.push(Device { kind: what, name }),
                    _ => {
                        let cards = self.devices.iter().filter(|d| d.kind != "cpu").count();
                        self.devices.insert(cards, Device { kind: what, name });
                    }
                }
            }
            _ => {}
        }
    }

    pub fn is_too_old(&self) -> bool {
        let numbers = numbers(&self.version);
        let get = |i: usize| numbers.get(i).copied().unwrap_or(0) as u32;
        (get(0), get(1)) < OLDEST
    }

    /// Whether anything can be rendered.
    pub fn check(&self) -> Result<(), Refusal> {
        match &self.problem {
            Some(problem) => Err(Refusal::new(problem.clone())),
            None if !self.known => {
                Err(Refusal::new("Blender is still being tried out.")
                    .hint("Try again in a minute."))
            }
            None => Ok(()),
        }
    }

    /// The options of a render for job.py, with the device by its name in Blender.
    pub fn options(&self, options: &Map<String, Value>) -> Result<Value, Refusal> {
        let mut options = options.clone();
        if options.get("engine") == Some(&json!("eevee")) && self.eevee.is_none() {
            return Err(Refusal::new("EEVEE does not work on this server.")
                .field("engine")
                .hint("It needs a graphics card or Mesa's software drawing. Use cycles."));
        }
        let card = self.devices.iter().find(|d| d.kind != "cpu");
        let device = match (options.get("device").and_then(Value::as_str), card) {
            (Some("cpu"), _) | (Some("auto") | None, None) => "cpu",
            (Some("gpu"), None) => {
                return Err(
                    Refusal::new("There is no graphics card that Cycles can use.")
                        .field("device")
                        .hint("Use auto or cpu."),
                );
            }
            (_, Some(card)) => &card.kind,
            _ => return Err(Refusal::new("device is one of: auto, gpu, cpu.").field("device")),
        };
        options.insert("device".into(), device.into());
        options.entry("format").or_insert("png".into());
        Ok(options.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    fn put(root: &Path, path: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "").unwrap();
    }

    #[test]
    fn the_newest_blender_in_opt_comes_first() {
        let root = temp_dir();
        let name = |wanted: Option<&str>| {
            let found = find(wanted, &root)?;
            Ok::<_, String>(found.strip_prefix(&root).unwrap().display().to_string())
        };
        assert!(name(None).unwrap_err().contains("not on this server"));
        put(&root, "usr/bin/blender");
        assert_eq!(name(None).unwrap(), "usr/bin/blender");
        put(&root, "opt/blender-5.9.1-linux-x64/blender");
        put(&root, "opt/blender-5.10.0-linux-x64/blender");
        put(&root, "opt/other/blender");
        assert_eq!(name(None).unwrap(), "opt/blender-5.10.0-linux-x64/blender");
        assert_eq!(name(Some("/usr/bin/blender")).unwrap(), "usr/bin/blender");
        assert!(name(Some("/usr/x")).unwrap_err().contains("blender.yaml"));
        put(&root, "home/alex/blender");
        let error = name(Some("/home/alex/blender")).unwrap_err();
        assert!(error.contains("Put Blender in /opt"), "{error}");
    }

    #[test]
    fn a_new_version_of_blender_is_noticed() {
        let program = temp_dir().join("blender");
        fs::write(&program, "one").unwrap();
        let before = mark(&program);
        assert_eq!(before, mark(&program));
        fs::write(&program, "another").unwrap();
        assert_ne!(before, mark(&program));
    }

    fn learned(reports: &[Value]) -> (Ability, Option<String>) {
        let (mut ability, mut trying) = (Ability::default(), None);
        for report in reports {
            ability.learn(report, &mut trying);
        }
        ability.known = true;
        (ability, trying)
    }

    #[test]
    fn what_worked_is_kept_and_a_crash_is_known_by_its_device() {
        let works = |what: &str| json!({"report": "works", "what": what, "name": "X"});
        let trying = |what: &str| json!({"report": "trying", "what": what});
        let (ability, left) = learned(&[
            json!({"report": "version", "version": "5.3.1"}),
            trying("cpu"),
            works("cpu"),
            trying("OPTIX"),
            works("OPTIX"),
            trying("HIP"),
            works("HIP"),
            trying("cpu"),
            works("cpu"),
            trying("CUDA"),
        ]);
        assert_eq!(left.as_deref(), Some("CUDA"));
        let kinds: Vec<_> = ability.devices.iter().map(|d| d.kind.as_str()).collect();
        assert_eq!(kinds, ["OPTIX", "HIP", "cpu", "cpu"]);
        assert!(!ability.is_too_old());
        for (version, old) in [
            ("4.1.9", true),
            ("4.2.0", false),
            ("", true),
            ("10.0", false),
        ] {
            let version = version.to_string();
            let ability = Ability {
                version,
                ..Ability::default()
            };
            assert_eq!(ability.is_too_old(), old);
        }
    }

    #[test]
    fn a_render_gets_a_device_that_works() {
        let works = |what: &str| json!({"report": "works", "what": what, "name": "X"});
        let options = |a: &Ability, o: Value| a.options(o.as_object().unwrap());
        let (plain, _) = learned(&[works("cpu")]);
        assert_eq!(options(&plain, json!({})).unwrap()["device"], "cpu");
        assert_eq!(options(&plain, json!({})).unwrap()["format"], "png");
        let error = options(&plain, json!({"device": "gpu"})).unwrap_err();
        assert_eq!(error.field.as_deref(), Some("device"));
        let error = options(&plain, json!({"engine": "eevee"})).unwrap_err();
        assert_eq!(error.field.as_deref(), Some("engine"));
        let (card, _) = learned(&[works("cpu"), works("HIP"), works("eevee")]);
        for (device, wanted) in [("auto", "HIP"), ("gpu", "HIP"), ("cpu", "cpu")] {
            let got = options(&card, json!({"device": device, "engine": "eevee"})).unwrap();
            assert_eq!(got["device"], wanted);
        }
        assert!(Ability::default().check().is_err());
        assert!(card.check().is_ok());
    }
}
