//! Health of the drives, asked from `smartctl`. A sleeping drive is left asleep.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Instant, SystemTime},
};

use serde::Serialize;
use serde_json::{Value, json};

use super::{Looker, pools::size_of};
use crate::{command, defaults, sources::filesystems::on_devices};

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
    /// What can be done with it now: short and long are tests of its own, and sleep and wake.
    pub can: Vec<&'static str>,
    /// How full it is, in percent, by the file systems and pools on it.
    pub used: Option<f64>,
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
    /// Bad sectors that were replaced, and those that still wait for it.
    pub moved: Option<u64>,
    pub waiting: Option<u64>,
    /// Mistakes on the way between the drive and the server, often a bad cable.
    pub crc: Option<u64>,
    /// How far a test of its own is, in percent, while one runs.
    pub test: Option<u64>,
    /// The tests before, the newest first.
    pub tests: Vec<Test>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Test {
    /// In the words of the drive, such as "Short offline".
    pub name: String,
    pub result: String,
    pub good: bool,
    /// How many hours the drive had been on then.
    pub hours: Option<u64>,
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
pub fn drives(root: &Path) -> Vec<Drive> {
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
                can: Vec::new(),
                used: None,
                health: Health::default(),
            })
        })
        .collect();
    drives.sort_by(|a, b| a.name.cmp(&b.name));
    drives
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
    names.collect()
}

/// The drives under a device, through encryption, LVM, RAID and Btrfs with several drives.
fn under(root: &Path, device: &str, found: &mut HashSet<String>) {
    let folder = root.join("sys/class/block").join(device);
    let parts = names(&folder.join("slaves"));
    if !parts.is_empty() {
        parts.iter().for_each(|part| under(root, part, found));
        return;
    }
    let whole = folder.join("partition").exists().then(|| {
        // The folder of a partition is in the one of its drive.
        let real = folder.canonicalize().ok()?;
        Some(real.parent()?.file_name()?.to_str()?.to_string())
    });
    found.insert(whole.flatten().unwrap_or(device.into()));
}

/// The answer of `zpool list -vHPLp`: used, free and the devices of each pool.
fn zfs_devices(list: &str) -> Vec<(Vec<String>, u64, u64)> {
    let mut pools: Vec<(Vec<String>, u64, u64)> = Vec::new();
    for line in list.lines() {
        let words: Vec<_> = line.split('\t').collect();
        if let [_, _, used, free, ..] = words[..]
            && !line.starts_with('\t')
        {
            let number = |word: &str| word.parse().unwrap_or(0);
            pools.push((Vec::new(), number(used), number(free)));
        } else if let Some(device) = words.iter().find(|word| word.starts_with("/dev/"))
            && let Some(pool) = pools.last_mut()
        {
            pool.0.push(device.to_string());
        }
    }
    pools
}

/// How full each drive is.
fn fullness(root: &Path) -> HashMap<String, f64> {
    let mut spaces: Vec<_> = on_devices(root)
        .into_iter()
        .map(|(device, used, free)| (vec![device], used, free))
        .collect();
    if root.join("proc/spl/kstat/zfs").exists()
        && let Ok(Some(list)) = command::run("zpool", &["list", "-vHPLp"], defaults::COMMAND_TIME)
    {
        spaces.extend(zfs_devices(&list.text));
    }
    let btrfs = root.join("sys/fs/btrfs");
    let groups: Vec<_> = names(&btrfs)
        .iter()
        .map(|id| names(&btrfs.join(id).join("devices")))
        .collect();
    let mut sums: HashMap<String, (u64, u64)> = HashMap::new();
    for (devices, used, free) in spaces {
        let mut on = HashSet::new();
        for device in devices {
            // `/dev/mapper/NAME` is a link to the name that Linux uses.
            let real = Path::new(&device).canonicalize().unwrap_or(device.into());
            let name = real
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            match groups.iter().find(|group| group.contains(&name)) {
                Some(group) => group.iter().for_each(|one| under(root, one, &mut on)),
                None => under(root, &name, &mut on),
            }
        }
        for drive in on {
            let sum = sums.entry(drive).or_default();
            *sum = (sum.0 + used, sum.1 + free);
        }
    }
    let share = |(used, free): (u64, u64)| used as f64 / (used + free).max(1) as f64 * 100.0;
    sums.into_iter()
        .map(|(name, sum)| (name, share(sum)))
        .collect()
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
    let one = |id: u64| table.map(|_| count(&[id]));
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
        moved: one(5),
        waiting: one(197),
        crc: one(199),
        test: test(answer),
        tests: tests(answer),
    }
}

/// How far the test is that runs now.
fn test(answer: &Value) -> Option<u64> {
    let ata = &answer["ata_smart_data"]["self_test"]["status"];
    // The upper half says how it is, and 15 means that it runs.
    if ata["value"].as_u64().is_some_and(|value| value >> 4 == 15) {
        let left = ata["remaining_percent"].as_u64().unwrap_or(100);
        return Some(100_u64.saturating_sub(left));
    }
    let nvme = &answer["nvme_self_test_log"];
    let runs = nvme["current_self_test_operation"]["value"].as_u64()? > 0;
    runs.then(|| {
        nvme["current_self_test_completion_percent"]
            .as_u64()
            .unwrap_or(0)
    })
}

fn tests(answer: &Value) -> Vec<Test> {
    let text = |value: &Value| value["string"].as_str().unwrap_or("unknown").to_string();
    let ata = answer["ata_smart_self_test_log"]["standard"]["table"].as_array();
    let ata = ata.into_iter().flatten().map(|row| Test {
        name: text(&row["type"]),
        result: text(&row["status"]),
        // Without "passed" it was stopped, which says nothing about the drive.
        good: row["status"]["passed"] != false,
        hours: row["lifetime_hours"].as_u64(),
    });
    let nvme = answer["nvme_self_test_log"]["table"].as_array();
    let nvme = nvme.into_iter().flatten().map(|row| Test {
        name: text(&row["self_test_code"]),
        result: text(&row["self_test_result"]),
        // 5 to 7 are the ways in which it can fail.
        good: !matches!(row["self_test_result"]["value"].as_u64(), Some(5..=7)),
        hours: row["power_on_hours"].as_u64(),
    });
    ata.chain(nvme).take(defaults::MOST_TESTS).collect()
}

/// What makes sense for a drive now.
fn can(kind: &str, health: &Health) -> Vec<&'static str> {
    let tests = ["short", "long"].into_iter();
    let tests = tests.filter(|_| health.test.is_none() && health.state != "unknown");
    let rest = match (health.state, kind) {
        ("asleep", _) => Some("wake"),
        // A drive that tests itself would stop doing that.
        (_, "hard disk") if health.test.is_none() => Some("sleep"),
        _ => None,
    };
    tests.chain(rest).collect()
}

fn ask(name: &str) -> Health {
    let device = format!("/dev/{name}");
    let args = [
        "--json",
        "--health",
        "--attributes",
        "--capabilities",
        "--log=selftest",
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
    /// When something was last done to a drive.
    changed: (PathBuf, Option<SystemTime>),
}

impl Drives {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            ask,
            asked: HashMap::new(),
            changed: (root.join(&defaults::DRIVES_CHANGED[1..]), None),
        }
    }
}

impl Looker for Drives {
    fn look(&mut self) -> Result<Option<Value>, String> {
        let mut drives = drives(&self.root);
        let changed = fs::metadata(&self.changed.0).and_then(|about| about.modified());
        if self.changed.1 != changed.as_ref().ok().copied() {
            self.changed.1 = changed.ok();
            self.asked.clear();
        }
        self.asked.retain(|name, (at, health)| {
            let every = match health.test {
                Some(_) => defaults::TESTED_DRIVES_ASKED_EVERY,
                None => defaults::DRIVES_ASKED_EVERY,
            };
            at.elapsed() < every && drives.iter().any(|d| d.name == *name)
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
        let full = fullness(&self.root);
        for drive in &mut drives {
            drive.used = full.get(&drive.name).copied();
            drive.health = self.asked[&drive.name].1.clone();
            drive.can = can(drive.kind, &drive.health);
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
        // Until something was done to one of them
        fs::create_dir(root.join("run")).unwrap();
        fs::write(root.join("run/mainlib-drives"), "").unwrap();
        looker.ask = |_| Health {
            state: "healthy",
            ..Health::default()
        };
        let again = looker.look().unwrap().unwrap();
        assert_eq!(again[0]["can"], json!(["short", "long"]));
        assert_eq!(again[1]["can"], json!(["short", "long", "sleep"]));
        fs::remove_file(root.join("run/mainlib-drives")).unwrap();
        looker.ask = |name| Health::unknown(name);
        looker.look().unwrap();
        looker.ask = |_| panic!("asked again");
        // A drive that crashes the reading only says so for itself
        fs::rename(root.join("sys/block/sda"), root.join("sys/block/sdc")).unwrap();
        let list = looker.look().unwrap().unwrap();
        assert_eq!(list[0]["why"], "nvme0n1");
        assert!(list[1]["why"].as_str().unwrap().contains("crashed"));
        assert_eq!(Drives::new(&temp_dir()).look(), Ok(None));
    }

    #[test]
    fn a_drive_is_as_full_as_what_is_on_it() {
        let root = temp_dir();
        let block = root.join("sys/class/block");
        for path in ["real/sda/sda1", "real/sda/sda2", "real/sdb/sdb1"] {
            fs::create_dir_all(root.join(path)).unwrap();
            fs::write(root.join(path).join("partition"), "1").unwrap();
        }
        fs::create_dir_all(&block).unwrap();
        for (name, to) in [
            ("sda1", "sda/sda1"),
            ("sda2", "sda/sda2"),
            ("sdb1", "sdb/sdb1"),
            ("sdb", "sdb"),
        ] {
            std::os::unix::fs::symlink(root.join("real").join(to), block.join(name)).unwrap();
        }
        for part in ["dm-0/slaves/md0", "md0/slaves/sda2", "md0/slaves/sdb1"] {
            fs::create_dir_all(block.join(part)).unwrap();
        }
        let on = |device: &str| {
            let mut found = HashSet::new();
            under(&root, device, &mut found);
            let mut found: Vec<_> = found.into_iter().collect();
            found.sort();
            found
        };
        assert_eq!(on("sda1"), ["sda"]);
        assert_eq!(on("sdb"), ["sdb"]);
        assert_eq!(on("dm-0"), ["sda", "sdb"]);

        let list = "tank\t1000\t250\t750\t-\n\tmirror\t1000\t250\t750\n\t/dev/sda1\t-\t-\n\t/dev/sdb1\t-\t-\n\
            fast\t10\t5\t5\n\t/dev/nvme0n1p1\t10\t5\t5\n";
        let pools = zfs_devices(list);
        assert_eq!(
            pools[0],
            (vec!["/dev/sda1".into(), "/dev/sdb1".into()], 250, 750)
        );
        assert_eq!(pools[1], (vec!["/dev/nvme0n1p1".into()], 5, 5));

        // The folder this test runs in is on some device, whatever that is here.
        for (name, used) in fullness(Path::new("/")) {
            assert!((0.0..=100.0).contains(&used), "{name}: {used}");
        }
    }

    #[test]
    fn tests_of_the_drive_itself_are_read() {
        let ata = |value: u64| {
            health(&json!({ "smart_status": { "passed": true },
                "ata_smart_data": { "self_test": { "status": {
                    "value": value, "remaining_percent": 30 } } },
                "ata_smart_attributes": { "table": [
                    { "id": 5, "raw": { "value": 8 } }, { "id": 199, "raw": { "value": 2 } } ] },
                "ata_smart_self_test_log": { "standard": { "table": [
                    { "type": { "string": "Short offline" }, "lifetime_hours": 90,
                      "status": { "string": "Completed without error", "passed": true } },
                    { "type": { "string": "Extended offline" }, "lifetime_hours": 80,
                      "status": { "string": "Completed: read failure", "passed": false } },
                    { "type": { "string": "Short offline" },
                      "status": { "string": "Aborted by host" } } ] } } }))
        };
        let running = ata(249);
        assert_eq!(running.test, Some(70));
        assert_eq!(
            (running.moved, running.waiting, running.crc),
            (Some(8), Some(0), Some(2))
        );
        assert!(can("hard disk", &running).is_empty());
        let over = ata(0);
        assert_eq!(over.test, None);
        assert_eq!(
            over.tests.iter().map(|t| t.good).collect::<Vec<_>>(),
            [true, false, true]
        );
        assert_eq!(
            (&*over.tests[0].name, over.tests[0].hours),
            ("Short offline", Some(90))
        );
        assert_eq!(over.tests[1].result, "Completed: read failure");

        let nvme = |value: u64| {
            health(
                &json!({ "smart_status": { "passed": true }, "nvme_self_test_log": {
                "current_self_test_operation": { "value": value },
                "current_self_test_completion_percent": 12,
                "table": [ { "self_test_code": { "string": "Short" }, "power_on_hours": 7,
                    "self_test_result": { "value": 7, "string": "Completed: failed segments" } } ] } }),
            )
        };
        assert_eq!((nvme(1).test, nvme(0).test), (Some(12), None));
        assert_eq!(
            (nvme(0).tests[0].good, nvme(0).tests[0].hours),
            (false, Some(7))
        );
        assert_eq!(nvme(0).moved, None, "it does not count these");

        let asleep = Health {
            state: "asleep",
            ..Health::default()
        };
        assert_eq!(can("hard disk", &asleep), ["short", "long", "wake"]);
        assert!(can("SSD", &Health::unknown("no answer")).is_empty());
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
