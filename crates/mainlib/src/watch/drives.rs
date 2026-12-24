//! Health of the drives, asked from `smartctl`. A sleeping drive is left asleep.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    thread,
    time::Instant,
};

use serde::Serialize;
use serde_json::{Value, json};

use super::{Looker, pools::size_of};
use crate::{command, defaults};

/// Not drives, or drives that only exist in software.
const LEFT_OUT: [&str; 13] = [
    "loop", "ram", "zram", "dm-", "md", "sr", "fd", "nbd", "rbd", "zd", "vd", "xvd", "bcache",
];
const VIRTUAL: [&str; 5] = ["QEMU", "VMware", "Msft", "VBOX", "Virtual"];

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Drive {
    pub name: String,
    pub model: String,
    pub size: Option<u64>,
    /// "hard disk", "SSD" or "NVMe".
    pub kind: &'static str,
    #[serde(flatten)]
    pub health: Health,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Health {
    /// healthy, warning, failing, asleep or unknown.
    pub state: &'static str,
    pub why: Option<String>,
    pub temperature: Option<i64>,
    pub hours: Option<u64>,
    /// Share of its writing life that is used, in percent.
    pub worn: Option<u64>,
}

impl Health {
    fn unknown(why: &str) -> Self {
        Self {
            state: "unknown",
            why: Some(why.into()),
            ..Self::default()
        }
    }
}

/// The drives that are really there, with what Linux itself knows.
fn drives(root: &Path) -> Vec<Drive> {
    let blocks = root.join("sys/block");
    let entries = fs::read_dir(&blocks).into_iter().flatten().flatten();
    let mut drives: Vec<_> = entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|name| {
            let device = blocks.join(&name);
            let text = |file: &str| {
                let text = fs::read_to_string(device.join(file)).unwrap_or_default();
                text.trim().to_string()
            };
            let maker = text("device/vendor");
            let model = text("device/model");
            let left_out = LEFT_OUT.iter().any(|start| name.starts_with(start))
                || name.contains("boot")
                // A second way to the same NVMe drive
                || text("hidden") == "1"
                || !device.join("device").exists()
                || VIRTUAL
                    .iter()
                    .any(|v| maker.contains(v) || model.contains(v));
            (!left_out).then(|| Drive {
                kind: match (name.starts_with("nvme"), &*text("queue/rotational")) {
                    (true, _) => "NVMe",
                    (_, "1") => "hard disk",
                    _ => "SSD",
                },
                size: size_of(&device).filter(|size| *size > 0),
                model,
                name,
                health: Health::default(),
            })
        })
        .collect();
    drives.sort_by(|a, b| a.name.cmp(&b.name));
    drives
}

/// Makes sense of what `smartctl --json` says.
fn health(answer: &Value) -> Health {
    let messages = answer["smartctl"]["messages"].as_array();
    let said = messages.and_then(|list| list.iter().find_map(|m| m["string"].as_str()));
    if said.is_some_and(|text| text.contains("STANDBY") || text.contains("SLEEP")) {
        return Health {
            state: "asleep",
            ..Health::default()
        };
    }
    let Some(passed) = answer["smart_status"]["passed"].as_bool() else {
        return Health::unknown(said.unwrap_or("this drive does not report its health"));
    };
    let table = answer["ata_smart_attributes"]["table"].as_array();
    let count = |ids: &[u64]| -> u64 {
        let rows = table.into_iter().flatten();
        let rows = rows.filter(|row| row["id"].as_u64().is_some_and(|id| ids.contains(&id)));
        // Some makers keep other things in the upper part of these numbers.
        rows.filter_map(|row| Some(row["raw"]["value"].as_u64()? & 0xffff_ffff))
            .sum()
    };
    let nvme = &answer["nvme_smart_health_information_log"];
    // Moved, waiting to be moved, and unreadable.
    let bad = count(&[5, 197, 198]);
    let worn = nvme["percentage_used"].as_u64();
    let lost = nvme["media_errors"].as_u64().unwrap_or(0);
    // Each bit is a warning of its own. The second one is only about the temperature.
    let warning = nvme["critical_warning"].as_u64().unwrap_or(0);
    let (state, why) = if warning == 2 {
        ("warning", Some("it is too hot".to_string()))
    } else if !passed || warning > 0 {
        (
            "failing",
            Some("the drive says it is failing; copy your files off it".to_string()),
        )
    } else if bad > 0 {
        ("warning", Some(format!("{bad} bad sectors")))
    } else if lost > 0 {
        ("warning", Some(format!("{lost} reading errors")))
    } else if worn.is_some_and(|worn| worn >= 90) {
        ("warning", Some("most of its writing life is used".into()))
    } else {
        ("healthy", None)
    };
    Health {
        state,
        why,
        temperature: answer["temperature"]["current"].as_i64().filter(|t| *t > 0),
        hours: answer["power_on_time"]["hours"].as_u64(),
        worn,
    }
}

fn ask(name: &str) -> Health {
    let device = format!("/dev/{name}");
    let args = [
        "--json",
        "--health",
        "--attributes",
        "--nocheck=standby",
        &device,
    ];
    match command::run("smartctl", &args, defaults::COMMAND_TIME) {
        Ok(None) => Health::unknown("install smartmontools to see its health"),
        // The number it ends with has a bit for each thing it noticed, so the text decides.
        Ok(Some(output)) => match serde_json::from_str(&output.text) {
            Ok(answer) => health(&answer),
            Err(_) => {
                Health::unknown("this version of smartctl is too old; 7.0 or newer is needed")
            }
        },
        Err(error) => Health::unknown(&error),
    }
}

pub struct Drives {
    root: PathBuf,
    ask: fn(&str) -> Health,
    asked: HashMap<String, (Instant, Health)>,
}

impl Drives {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            ask,
            asked: HashMap::new(),
        }
    }
}

impl Looker for Drives {
    fn look(&mut self) -> Result<Option<Value>, String> {
        let mut drives = drives(&self.root);
        self.asked.retain(|name, (at, _)| {
            at.elapsed() < defaults::DRIVES_ASKED_EVERY && drives.iter().any(|d| d.name == *name)
        });
        let ask = self.ask;
        let new: Vec<_> = thread::scope(|scope| {
            let missing = drives.iter().filter(|d| !self.asked.contains_key(&d.name));
            let threads: Vec<_> = missing
                .map(|drive| (drive.name.clone(), scope.spawn(move || ask(&drive.name))))
                .collect();
            let answers = threads.into_iter().map(|(name, thread)| {
                let answer = thread.join();
                (
                    name,
                    answer.unwrap_or_else(|_| Health::unknown("asking for its health crashed")),
                )
            });
            answers.collect()
        });
        for (name, health) in new {
            self.asked.insert(name, (Instant::now(), health));
        }
        for drive in &mut drives {
            drive.health = self.asked[&drive.name].1.clone();
        }
        Ok((!drives.is_empty()).then(|| json!(drives)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn only_real_drives_are_listed_and_asked_now_and_then() {
        let root = temp_dir();
        for (name, model, rotational) in [
            ("sda", "WDC WD40", "1"),
            ("sdb", "QEMU HARDDISK", "1"),
            ("nvme0n1", "Fast 1TB", "0"),
            ("vda", "", "1"),
            ("loop0", "", "0"),
            ("mmcblk0boot0", "", "0"),
        ] {
            let device = root.join("sys/block").join(name);
            fs::create_dir_all(device.join("device")).unwrap();
            fs::create_dir_all(device.join("queue")).unwrap();
            fs::write(device.join("device/model"), model).unwrap();
            fs::write(device.join("queue/rotational"), rotational).unwrap();
            fs::write(device.join("size"), "2000\n").unwrap();
        }
        let second = root.join("sys/block/nvme0c0n1");
        fs::create_dir_all(second.join("device")).unwrap();
        fs::write(second.join("size"), "2000\n").unwrap();
        fs::write(second.join("hidden"), "1\n").unwrap();
        let mut looker = Drives::new(&root);
        looker.ask = |name| Health::unknown(name);
        let list = looker.look().unwrap().unwrap();
        assert_eq!(list.as_array().unwrap().len(), 2);
        assert_eq!(
            (&list[0]["name"], &list[0]["kind"]),
            (&"nvme0n1".into(), &"NVMe".into())
        );
        assert_eq!(
            (&list[1]["model"], &list[1]["kind"]),
            (&"WDC WD40".into(), &"hard disk".into())
        );
        assert_eq!(
            (&list[1]["size"], &list[1]["why"]),
            (&1_024_000.into(), &"sda".into())
        );
        // The answer is kept
        looker.ask = |_| panic!("asked again");
        assert_eq!(looker.look().unwrap().unwrap(), list);
        // A drive that crashes the reading only says so for itself
        fs::rename(root.join("sys/block/sda"), root.join("sys/block/sdc")).unwrap();
        let list = looker.look().unwrap().unwrap();
        assert_eq!(list[0]["why"], "nvme0n1");
        assert!(list[1]["why"].as_str().unwrap().contains("crashed"));
        assert_eq!(Drives::new(&temp_dir()).look(), Ok(None));
    }

    #[test]
    fn health_is_told_in_plain_words() {
        let ata = |bad: u64| {
            json!({ "smart_status": { "passed": true }, "temperature": { "current": 34 },
                "power_on_time": { "hours": 1200 }, "ata_smart_attributes": { "table": [
                    { "id": 5, "raw": { "value": bad } }, { "id": 9, "raw": { "value": 1200 } },
                    { "id": 197, "raw": { "value": 0x5_0000_0000_u64 } } ] } })
        };
        let good = health(&ata(0));
        assert_eq!((good.state, good.why), ("healthy", None));
        assert_eq!(
            (good.temperature, good.hours, good.worn),
            (Some(34), Some(1200), None)
        );
        let bad = health(&ata(8));
        assert_eq!(
            (bad.state, bad.why.as_deref()),
            ("warning", Some("8 bad sectors"))
        );
        let failing = health(&json!({ "smart_status": { "passed": false } }));
        assert_eq!((failing.state, failing.temperature), ("failing", None));

        let nvme = |used: u64, warning: u64, errors: u64| {
            health(&json!({ "smart_status": { "passed": true },
                "nvme_smart_health_information_log": { "percentage_used": used,
                    "critical_warning": warning, "media_errors": errors } }))
        };
        assert_eq!(
            (nvme(89, 0, 0).state, nvme(89, 0, 0).worn),
            ("healthy", Some(89))
        );
        assert_eq!(nvme(90, 0, 0).state, "warning");
        assert_eq!(nvme(1, 0, 2).why.unwrap(), "2 reading errors");
        assert_eq!(nvme(1, 4, 0).state, "failing");
        assert_eq!(nvme(1, 6, 0).state, "failing");
        let hot = nvme(1, 2, 0);
        assert_eq!(
            (hot.state, hot.why.unwrap().as_str()),
            ("warning", "it is too hot")
        );

        let said =
            |text: &str| health(&json!({ "smartctl": { "messages": [{ "string": text }] } }));
        assert_eq!(said("Device is in STANDBY mode, exit(2)").state, "asleep");
        let unknown = said("/dev/sda: Unknown USB bridge");
        assert_eq!(
            (unknown.state, unknown.why.as_deref()),
            ("unknown", Some("/dev/sda: Unknown USB bridge"))
        );
        assert_eq!(health(&json!({})).state, "unknown");
    }
}
