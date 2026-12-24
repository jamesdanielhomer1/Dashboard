//! Health of ZFS, Btrfs and Linux RAID. Linux tells about the last two in `/sys`; ZFS needs
//! its own program.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use nix::sys::statvfs::statvfs;
use serde::Serialize;
use serde_json::{Value, json};

use super::Looker;
use crate::{command, defaults, runs::times, sources::filesystems::on_devices};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Pool {
    pub name: String,
    pub kind: &'static str,
    pub level: String,
    /// healthy, errors, degraded, failed or unknown.
    pub state: &'static str,
    pub why: Option<String>,
    pub size: Option<u64>,
    pub used: Option<u64>,
    pub free: Option<u64>,
    /// The check of all data that is running, or the last one.
    pub check: Option<Check>,
    /// What can be done with a check of all data now: scrub, pause, resume, cancel.
    pub can: Vec<&'static str>,
    /// Where it is mounted, for the kinds that are known by that.
    #[serde(skip)]
    pub place: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Check {
    /// What is being done: check, repair or rebuild. Nothing if it is over.
    pub doing: Option<&'static str>,
    /// It waits until someone lets it go on.
    pub paused: bool,
    /// The last one filled a new drive, and did not check everything.
    pub rebuilt: bool,
    pub percent: Option<f64>,
    /// When it ended, or began if it is running.
    pub at: Option<u64>,
    /// What it found, in the program's own words.
    pub found: Option<String>,
}

pub struct Pools {
    root: PathBuf,
}

impl Pools {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }
}

impl Pools {
    /// Every pool, in the order of their names.
    pub fn all(&self) -> Vec<Pool> {
        let mut pools = raids(&self.root);
        pools.extend(btrfs(&self.root));
        if self.root.join("proc/spl/kstat/zfs").exists() {
            // Without an answer from ZFS the others still show.
            pools.extend(zfs().unwrap_or_else(|why| {
                vec![Pool {
                    name: "ZFS".into(),
                    kind: "ZFS",
                    state: "unknown",
                    why: Some(why),
                    ..Pool::default()
                }]
            }));
        }
        pools.sort_by(|a, b| a.name.cmp(&b.name));
        pools
    }
}

impl Looker for Pools {
    fn look(&mut self) -> Result<Option<Value>, String> {
        let pools = self.all();
        Ok((!pools.is_empty()).then(|| json!(pools)))
    }
}

fn text(file: PathBuf) -> Option<String> {
    Some(fs::read_to_string(file).ok()?.trim().to_string())
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

/// Sizes in `/sys/block` are always in pieces of 512 bytes.
pub fn size_of(device: &Path) -> Option<u64> {
    Some(text(device.join("size"))?.parse::<u64>().ok()? * 512)
}

/// `Sun Dec 13 00:24:02 2026`
fn date(text: &str) -> Option<u64> {
    let words: Vec<_> = text.split_whitespace().collect();
    let [_, month, day, clock, year] = words[..] else {
        return None;
    };
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let month = MONTHS.find(month).filter(|at| at % 3 == 0)? / 3 + 1;
    times::moment(&format!("- {year}-{month}-{day} {clock}"))
}

/* ----- Linux RAID ----- */

fn raids(root: &Path) -> Vec<Pool> {
    let blocks = root.join("sys/block");
    let names = names(&blocks).into_iter().filter(|n| n.starts_with("md"));
    let spaces = on_devices(root);
    names
        .filter_map(|name| {
            let device = blocks.join(&name);
            // Known if there is one file system right on it.
            let place = format!("/dev/{name}");
            let space = spaces.iter().find(|(device, _, _)| *device == place);
            let md = device.join("md");
            let read = |file: &str| text(md.join(file));
            let array = read("array_state")?;
            // Intel and DDF firmware: this one only holds the description of the real arrays.
            let format = read("metadata_version").unwrap_or_default();
            if format
                .strip_prefix("external:")
                .is_some_and(|rest| !rest.starts_with('/'))
            {
                return None;
            }
            let missing: u64 = read("degraded").and_then(|n| n.parse().ok()).unwrap_or(0);
            let doing = match read("sync_action").as_deref() {
                Some("check") => Some("check"),
                Some("repair" | "resync") => Some("repair"),
                Some("recover" | "reshape") => Some("rebuild"),
                _ => None,
            };
            let percent = read("sync_completed").and_then(|text| {
                let (done, all) = text.split_once(" / ")?;
                let (done, all): (f64, f64) = (done.parse().ok()?, all.parse().ok()?);
                (all > 0.0).then_some(done / all * 100.0)
            });
            let differences: u64 = read("mismatch_cnt")
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
            let (state, why) = if matches!(array.as_str(), "inactive" | "clear" | "broken") {
                ("failed", Some("it is not running".to_string()))
            } else if missing > 0 {
                let drives = if missing == 1 {
                    "drive is"
                } else {
                    "drives are"
                };
                (
                    "degraded",
                    Some(format!("{missing} {drives} missing or broken")),
                )
            } else {
                ("healthy", None)
            };
            // The other levels have no second copy to compare with.
            let copies = read("sync_action").is_some();
            let can = match read("sync_action").as_deref() {
                Some("idle") if state == "healthy" && copies => vec!["scrub"],
                Some("check") => vec!["cancel"],
                _ => vec![],
            };
            Some(Pool {
                name,
                can,
                kind: "Linux RAID",
                level: read("level").unwrap_or_default(),
                state,
                why,
                size: size_of(&device),
                used: space.map(|(_, used, _)| *used),
                free: space.map(|(_, _, free)| *free),
                check: (doing.is_some() || differences > 0).then(|| Check {
                    doing,
                    paused: false,
                    rebuilt: false,
                    percent: percent.filter(|_| doing.is_some()),
                    at: None,
                    found: (differences > 0).then(|| format!("{differences} differences")),
                }),
                ..Pool::default()
            })
        })
        .collect()
}

/* ----- Btrfs ----- */

/// Where a device is mounted, from `/proc/self/mountinfo`.
fn mounted(mounts: &str, devices: &HashSet<String>) -> Option<String> {
    let places = mounts.lines().filter_map(|line| {
        let (before, after) = line.split_once(" - ")?;
        let mut after = after.split(' ');
        let kind = after.next()?;
        let device = after.next()?.rsplit('/').next()?;
        let place = before.split(' ').nth(4)?;
        (kind == "btrfs" && devices.contains(device)).then(|| place.replace("\\040", " "))
    });
    places.min_by_key(String::len)
}

fn btrfs(root: &Path) -> Vec<Pool> {
    let folder = root.join("sys/fs/btrfs");
    let mounts = fs::read_to_string(root.join("proc/self/mountinfo")).unwrap_or_default();
    let all = names(&folder).into_iter().filter(|name| name.contains('-'));
    all.map(|id| {
        let one = folder.join(id);
        let devices: HashSet<String> = names(&one.join("devices")).into_iter().collect();
        // Behind encryption or LVM the mount names another device than `/sys` does.
        let place = mounted(&mounts, &devices);
        let (mut errors, mut missing) = (0, 0);
        for number in names(&one.join("devinfo")) {
            let info = one.join("devinfo").join(number);
            missing += u64::from(text(info.join("missing")).as_deref() == Some("1"));
            let counts = text(info.join("error_stats")).unwrap_or_default();
            let counts = counts
                .lines()
                .filter_map(|l| l.split(' ').nth(1)?.parse::<u64>().ok());
            errors += counts.sum::<u64>();
        }
        let level = names(&one.join("allocation/data"));
        let level = level
            .iter()
            .find(|n| one.join("allocation/data").join(n).is_dir());
        let (state, why) = match (missing, errors) {
            (0, 0) => ("healthy", None),
            (0, n) => (
                "errors",
                Some(format!("{n} errors since they were last reset")),
            ),
            (1, _) => ("degraded", Some("1 drive is missing".into())),
            (n, _) => ("degraded", Some(format!("{n} drives are missing"))),
        };
        let space = place.as_deref().and_then(|place| statvfs(place).ok());
        let space = space.map(|s| {
            let unit = s.fragment_size();
            (
                s.blocks() * unit,
                (s.blocks() - s.blocks_free()) * unit,
                s.blocks_available() * unit,
            )
        });
        let label = text(one.join("label")).filter(|label| !label.is_empty());
        let sizes = devices
            .iter()
            .map(|d| size_of(&one.join("devices").join(d)).unwrap_or(0));
        let check = place.as_ref().and_then(|place| {
            let args = ["scrub", "status", place];
            let output = command::run("btrfs", &args, defaults::COMMAND_TIME);
            scrub(&output.ok()??.text)
        });
        Pool {
            can: match &check {
                _ if place.is_none() => vec![],
                Some(check) if check.paused => vec!["resume", "scrub"],
                Some(check) if check.doing.is_some() => vec!["pause"],
                _ => vec!["scrub"],
            },
            check,
            place: place.clone(),
            name: label.or(place).unwrap_or("Btrfs".into()),
            kind: "Btrfs",
            level: level.cloned().unwrap_or_default(),
            state,
            why,
            // Drives hold more than one copy, so what fits is less than they add up to.
            size: space
                .map(|(size, _, _)| size)
                .or(Some(sizes.sum()))
                .filter(|size| *size > 0),
            used: space.map(|(_, used, _)| used),
            free: space.map(|(_, _, free)| free),
        }
    })
    .collect()
}

/// The answer of `btrfs scrub status`.
fn scrub(text: &str) -> Option<Check> {
    let get = |name: &str| {
        let line = text
            .lines()
            .find_map(|l| l.trim().strip_prefix(name)?.strip_prefix(':'));
        line.map(str::trim)
    };
    let status = get("Status")?;
    let percent = get("Bytes scrubbed").and_then(|text| {
        let (_, percent) = text.split_once('(')?;
        percent.split_once('%')?.0.parse().ok()
    });
    // Btrfs keeps the place where it was cancelled, so that is a pause.
    let paused = matches!(status, "aborted" | "interrupted");
    let running = status == "running" || paused;
    Some(Check {
        doing: running.then_some("check"),
        paused,
        rebuilt: false,
        percent: percent.filter(|_| running),
        at: get("Scrub started").or(get("Scrub resumed")).and_then(date),
        found: match (status, get("Error summary")) {
            ("finished" | "running", found) => found.map(str::to_string),
            (other, _) => Some(other.into()),
        },
    })
}

/* ----- ZFS ----- */

fn zfs() -> Result<Vec<Pool>, String> {
    let zpool = |args: &[&str]| match command::run("zpool", args, defaults::COMMAND_TIME)? {
        Some(output) => output.good("zpool"),
        None => Err("zpool is missing; install the ZFS tools".into()),
    };
    let list = zpool(&["list", "-Hp", "-o", "name,size,allocated,free,health"])?;
    Ok(read_zfs(&list, &zpool(&["status"])?))
}

fn read_zfs(list: &str, status: &str) -> Vec<Pool> {
    let pools = list.lines().filter_map(|line| {
        let words: Vec<_> = line.split('\t').collect();
        let [name, size, used, free, health] = words[..] else {
            return None;
        };
        let about = status
            .split("  pool: ")
            .find(|part| part.lines().next() == Some(name));
        let about = about.unwrap_or_default();
        // A value goes on over the next lines, which start with a tab.
        let get = |name: &str| {
            let start = format!("{name}: ");
            let mut lines = about.lines().map(str::trim_end);
            let first = lines.find_map(|line| line.trim_start().strip_prefix(&start))?;
            let more = lines.take_while(|line| line.starts_with('\t'));
            let all: Vec<_> = [first].into_iter().chain(more.map(str::trim)).collect();
            Some(all.join(" "))
        };
        let errors = get("errors").filter(|text| text != "No known data errors");
        let state = match health {
            "ONLINE" if errors.is_some() || get("status").is_some_and(|s| s.contains("error")) => {
                "errors"
            }
            "ONLINE" => "healthy",
            "DEGRADED" => "degraded",
            _ => "failed",
        };
        let level = about.lines().find_map(|line| {
            let name = line.split_whitespace().next()?;
            let kinds = ["mirror", "raidz", "draid"];
            let kind = kinds.iter().any(|kind| name.starts_with(kind));
            kind.then(|| name.split('-').next().unwrap_or(name).to_string())
        });
        let check = get("scan").and_then(|scan| zfs_scan(&scan));
        Some(Pool {
            name: name.into(),
            can: match &check {
                _ if state == "failed" => vec![],
                Some(check) if check.paused => vec!["resume", "cancel"],
                Some(check) if check.doing == Some("check") => vec!["pause", "cancel"],
                Some(check) if check.doing.is_some() => vec![],
                _ => vec!["scrub"],
            },
            check,
            place: None,
            kind: "ZFS",
            level: level.unwrap_or("single".into()),
            state,
            why: (state != "healthy")
                .then(|| get("status").or(errors).unwrap_or(health.to_lowercase())),
            size: size.parse().ok(),
            used: used.parse().ok(),
            free: free.parse().ok(),
        })
    });
    pools.collect()
}

fn zfs_scan(scan: &str) -> Option<Check> {
    let rebuild = scan.starts_with("resilver");
    let paused = scan.contains(" paused since ");
    let since = scan.split_once(" in progress since ");
    if let Some((_, since)) = since.or(scan.split_once("started on ").filter(|_| paused)) {
        let since: Vec<_> = since.split(' ').filter(|w| !w.is_empty()).take(5).collect();
        let percent = scan
            .split_once("% done")
            .and_then(|(before, _)| before.rsplit(' ').next()?.parse().ok());
        return Some(Check {
            doing: Some(if rebuild { "rebuild" } else { "check" }),
            paused,
            rebuilt: false,
            percent,
            at: date(&since.join(" ")),
            found: None,
        });
    }
    let (found, at) = scan.rsplit_once(" on ").or(scan.rsplit_once(" since "))?;
    let errors = found.rsplit_once(" with ").map(|(_, errors)| errors);
    Some(Check {
        doing: None,
        paused: false,
        rebuilt: rebuild,
        percent: None,
        at: date(at),
        found: errors.or(Some(found)).map(str::to_string),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    fn put(root: &Path, path: &str, text: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    #[test]
    fn a_server_without_pools_has_none() {
        let root = temp_dir();
        put(&root, "sys/block/sda/size", "100\n");
        put(&root, "sys/fs/btrfs/features/raid1c34", "0\n");
        assert_eq!(Pools::new(&root).look(), Ok(None));
    }

    #[test]
    fn linux_raid_tells_about_missing_drives_and_rebuilding() {
        let root = temp_dir();
        put(&root, "sys/block/md0/size", "2048\n");
        for (file, text) in [
            ("array_state", "clean"),
            ("level", "raid1"),
            ("degraded", "0"),
            ("sync_action", "idle"),
            ("sync_completed", "none"),
            ("mismatch_cnt", "0"),
        ] {
            put(&root, &format!("sys/block/md0/md/{file}"), text);
        }
        let look = || raids(&root).remove(0);
        let pool = look();
        assert_eq!(
            (&*pool.name, &*pool.level, pool.state),
            ("md0", "raid1", "healthy")
        );
        assert_eq!((pool.size, pool.check), (Some(1_048_576), None));
        assert_eq!(raids(&root)[0].used, None);
        let mount = format!("36 35 9:0 / {} rw - ext4 /dev/md0 rw", root.display());
        put(&root, "proc/self/mountinfo", &mount);
        let pool = raids(&root).remove(0);
        assert!(pool.used > Some(0) && pool.free > Some(0));
        put(&root, "sys/block/md0/md/degraded", "1\n");
        put(&root, "sys/block/md0/md/sync_action", "recover\n");
        put(&root, "sys/block/md0/md/sync_completed", "25 / 200\n");
        let pool = look();
        assert_eq!(pool.state, "degraded");
        assert_eq!(pool.why.unwrap(), "1 drive is missing or broken");
        let check = pool.check.unwrap();
        assert_eq!((check.doing, check.percent), (Some("rebuild"), Some(12.5)));
        put(&root, "sys/block/md0/md/array_state", "inactive\n");
        assert_eq!(look().state, "failed");
        put(
            &root,
            "sys/block/md0/md/metadata_version",
            "external:/md127/0",
        );
        assert_eq!(raids(&root).len(), 1);
        put(&root, "sys/block/md0/md/metadata_version", "external:imsm");
        assert_eq!(raids(&root), [], "a description is not an array");
    }

    #[test]
    fn a_problem_with_zfs_leaves_the_others() {
        let root = temp_dir();
        put(&root, "proc/spl/kstat/zfs/arcstats", "");
        put(&root, "sys/block/md0/md/array_state", "clean");
        let pools = Pools::new(&root).look().unwrap().unwrap();
        assert!(pools.as_array().unwrap().iter().any(|p| p["name"] == "md0"));
        // Whoever runs this test has no pools, and most often no zpool either.
        if let Some(zfs) = pools
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "ZFS")
        {
            assert_eq!(zfs["state"], "unknown");
        }
    }

    #[test]
    fn btrfs_adds_up_errors_and_missing_drives() {
        let root = temp_dir();
        let one = "sys/fs/btrfs/1234-ab";
        put(&root, &format!("{one}/label"), "photos\n");
        put(&root, &format!("{one}/devices/sdb/size"), "2048\n");
        put(&root, &format!("{one}/devices/sdc/size"), "2048\n");
        put(
            &root,
            &format!("{one}/allocation/data/raid1/total_bytes"),
            "1\n",
        );
        put(&root, &format!("{one}/allocation/data/total_bytes"), "1\n");
        put(&root, &format!("{one}/devinfo/1/missing"), "0\n");
        put(
            &root,
            &format!("{one}/devinfo/1/error_stats"),
            "write_errs 0\nread_errs 0\n",
        );
        let look = || btrfs(&root).remove(0);
        let pool = look();
        assert_eq!(
            (&*pool.name, &*pool.level, pool.state),
            ("photos", "raid1", "healthy")
        );
        assert_eq!((pool.size, pool.used), (Some(2_097_152), None));
        put(
            &root,
            &format!("{one}/devinfo/1/error_stats"),
            "write_errs 2\nread_errs 3\n",
        );
        assert_eq!(
            (look().state, look().why.unwrap()),
            ("errors", "5 errors since they were last reset".into())
        );
        put(&root, &format!("{one}/devinfo/2/missing"), "1\n");
        assert_eq!(
            (look().state, look().why.unwrap()),
            ("degraded", "1 drive is missing".into())
        );
    }

    #[test]
    fn a_mount_is_found_by_its_device() {
        let mounts = "29 1 0:26 /sub /srv/my\\040data/long rw - btrfs /dev/sdb rw\n\
             30 1 0:26 / /srv/my\\040data rw shared:1 - btrfs /dev/sdb rw\n\
             31 1 8:1 / / rw - ext4 /dev/sda1 rw\n";
        let of = |name: &str| mounted(mounts, &HashSet::from([name.to_string()]));
        assert_eq!(of("sdb").unwrap(), "/srv/my data");
        assert_eq!(of("sda1"), None);
    }

    #[test]
    fn btrfs_checks_are_read() {
        let text = "UUID:             1234\nScrub started:    Sun Dec 13 00:24:02 2026\n\
             Status:           finished\nDuration:         0:10:00\n\
             Bytes scrubbed:   1.00GiB  (100.00%)\nError summary:    no errors found\n";
        let check = scrub(text).unwrap();
        assert_eq!((check.doing, check.percent), (None, None));
        assert_eq!(check.at, Some(1_797_121_442_000));
        assert_eq!(check.found.unwrap(), "no errors found");
        let running = text
            .replace("finished", "running")
            .replace("100.00", "41.50");
        let check = scrub(&running).unwrap();
        assert_eq!((check.doing, check.percent), (Some("check"), Some(41.5)));
        let stopped = scrub(&text.replace("finished", "aborted")).unwrap();
        assert_eq!(stopped.found.unwrap(), "aborted");
        assert!(stopped.paused && !check.paused);
        assert_eq!(stopped.doing, Some("check"));
        assert_eq!(scrub("UUID: 1\n\tno stats available\n"), None);
    }

    const STATUS: &str = "  pool: tank
 state: ONLINE
  scan: scrub repaired 0B in 00:10:01 with 0 errors on Sun Dec 13 00:24:02 2026
config:

\tNAME        STATE     READ WRITE CKSUM
\ttank        ONLINE       0     0     0
\t  mirror-0  ONLINE       0     0     0
\t    sda     ONLINE       0     0     0

errors: No known data errors

  pool: tank2
 state: DEGRADED
status: One or more devices could not be used because the label is missing or
\tinvalid.  Sufficient replicas exist for the pool to continue
\tfunctioning in a degraded state.
action: Replace the device using 'zpool replace'.
  scan: resilver in progress since Thu Dec 24 03:00:00 2026
\t1.20T scanned at 1.10G/s, 800G issued at 700M/s, 2.00T total
\t400G resilvered, 39.06% done, 00:30:00 to go
config:

\tNAME        STATE     READ WRITE CKSUM
\ttank2       DEGRADED     0     0     0
\t  raidz1-0  DEGRADED     0     0     0

errors: No known data errors
";

    #[test]
    fn zfs_pools_are_read() {
        let list = "tank\t1000\t400\t600\tONLINE\ntank2\t2000\t100\t1900\tDEGRADED\n";
        let pools = read_zfs(list, STATUS);
        let (one, two) = (&pools[0], &pools[1]);
        assert_eq!(
            (&*one.name, &*one.level, one.state),
            ("tank", "mirror", "healthy")
        );
        assert_eq!(
            (one.size, one.used, one.free),
            (Some(1000), Some(400), Some(600))
        );
        let check = one.check.clone().unwrap();
        assert_eq!((check.doing, check.at), (None, Some(1_797_121_442_000)));
        assert_eq!(
            (check.found.as_deref(), &one.why),
            (Some("0 errors"), &None)
        );
        assert_eq!((&*two.level, two.state), ("raidz1", "degraded"));
        let why = two.why.clone().unwrap();
        assert!(
            why.starts_with("One or more") && why.ends_with("degraded state."),
            "{why}"
        );
        let check = two.check.clone().unwrap();
        assert_eq!((check.doing, check.percent), (Some("rebuild"), Some(39.06)));
        assert_eq!(check.at, Some(1_798_081_200_000));

        let bad = STATUS.replacen(
            "No known data errors",
            "3 data errors, use '-v' for a list",
            1,
        );
        let pool = read_zfs(list, &bad).remove(0);
        assert_eq!(pool.state, "errors");
        assert!(pool.why.unwrap().starts_with("3 data errors"));
        assert_eq!(
            read_zfs("a\t1\t1\t1\tFAULTED\n", "")[0].why.as_deref(),
            Some("faulted")
        );
        assert_eq!(zfs_scan("none requested"), None);
    }

    #[test]
    fn a_check_can_be_started_paused_and_cancelled() {
        let list = "tank\t1000\t400\t600\tONLINE\n";
        let with = |scan: &str| {
            let status = format!("  pool: tank\n state: ONLINE\n  scan: {scan}\nconfig:\n");
            read_zfs(list, &status).remove(0)
        };
        assert_eq!(with("none requested").can, ["scrub"]);
        let running = with(
            "scrub in progress since Thu Dec 24 03:00:00 2026\n\t1G scanned, 40.00% done, 1 days to go",
        );
        assert_eq!(running.can, ["pause", "cancel"]);
        assert!(!running.check.unwrap().paused);
        let paused = with(
            "scrub paused since Thu Dec 24 04:00:00 2026\n\tscrub started on Thu Dec 24 03:00:00 2026\n\t1G scanned, 40.00% done",
        );
        assert_eq!(paused.can, ["resume", "cancel"]);
        let check = paused.check.unwrap();
        assert_eq!(
            (check.paused, check.percent, check.at),
            (true, Some(40.0), Some(1_798_081_200_000))
        );
        let rebuild = with("resilver in progress since Thu Dec 24 03:00:00 2026\n\t1.00% done");
        assert!(rebuild.can.is_empty());
        let after = with("resilvered 400G in 02:10:00 with 0 errors on Sun Dec 20 03:00:00 2026");
        assert!(after.check.unwrap().rebuilt);
        let after = with("scrub repaired 0B in 02:10:00 with 0 errors on Sun Dec 20 03:00:00 2026");
        assert!(!after.check.unwrap().rebuilt);

        let root = temp_dir();
        put(&root, "sys/block/md0/md/array_state", "clean");
        assert!(raids(&root)[0].can.is_empty(), "nothing to compare with");
        for (now, can) in [
            ("idle", vec!["scrub"]),
            ("check", vec!["cancel"]),
            ("recover", vec![]),
        ] {
            put(&root, "sys/block/md0/md/sync_action", now);
            assert_eq!(raids(&root)[0].can, can);
        }
        put(&root, "sys/block/md0/md/degraded", "1");
        put(&root, "sys/block/md0/md/sync_action", "idle");
        assert!(raids(&root)[0].can.is_empty(), "a drive is missing");
    }
}
