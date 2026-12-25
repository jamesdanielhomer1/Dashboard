//! `mainlib pool scrub NAME` and `mainlib drive short NAME`: looks after pools and drives, as root.
//! It only takes names of pools and drives that are on this server, and only does what makes
//! sense for them now.

use std::{fs, io, io::Read, os::unix::fs::OpenOptionsExt, path::Path};

use nix::libc::O_DIRECT;

use crate::{
    command, defaults,
    watch::{
        drives::{self, Drive},
        pools::{Pool, Pools},
    },
};

const POOL: &str = "Use: mainlib pool scrub|pause|resume|cancel NAME";
const DRIVE: &str = "Use: mainlib drive short|long|sleep|wake NAME";

/// The program that does it, or a file of Linux and what to write there, or a drive to read from.
#[derive(Debug, PartialEq)]
enum Step {
    Run(&'static str, Vec<String>),
    Write(String, &'static str),
    Read(String),
}

pub fn run(role: &str, args: &[String]) -> Result<(), String> {
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    let root = Path::new("/");
    let (step, help) = match (role, &words[..]) {
        ("pool", [verb, name]) => (for_pool(verb, name, &Pools::new(root).all())?, POOL),
        ("drive", [verb, name]) => (for_drive(verb, name, &drives::drives(root))?, DRIVE),
        ("pool", _) => return Err(POOL.into()),
        _ => return Err(DRIVE.into()),
    };
    take(step.ok_or(help)?)?;
    if role == "drive" {
        // So that the watcher asks the drives again. Without this it does so a little later.
        let _ = fs::write(defaults::DRIVES_CHANGED, "");
    }
    Ok(())
}

fn take(step: Step) -> Result<(), String> {
    match step {
        Step::Run(program, args) => {
            let args: Vec<_> = args.iter().map(String::as_str).collect();
            match command::run(program, &args, defaults::ACTION_TIME)? {
                Some(output) => {
                    // Some programs say what is wrong where they say everything else.
                    let said = output.text.lines().rfind(|line| !line.trim().is_empty());
                    let said = said.unwrap_or("it did not say why").trim().to_string();
                    let silent = output.errors.trim().is_empty() && output.code != Some(0);
                    if silent {
                        Err(said)
                    } else {
                        output.good(program).map(|_| ())
                    }
                }
                None => Err(format!("{program} is not on this server")),
            }
        }
        Step::Write(file, word) => fs::write(&file, word).map_err(|e| format!("{file}: {e}")),
        Step::Read(file) => read_direct(&file).map_err(|e| format!("{file}: {e}")),
    }
}

/// Reads the beginning from the drive itself and not from what Linux remembers of it. Not with
/// `dd`, because the one of Ubuntu 26.04 cannot do this.
fn read_direct(file: &str) -> io::Result<()> {
    const BLOCK: usize = 4096;
    let mut file = fs::File::options()
        .read(true)
        .custom_flags(O_DIRECT)
        .open(file)?;
    // Linux wants the place in memory to begin at a whole block as well.
    let mut room = vec![0; 2 * BLOCK];
    let start = room.as_ptr().align_offset(BLOCK);
    file.read_exact(&mut room[start..start + BLOCK])
}

/// Nothing for a word that is not known.
fn for_pool(verb: &str, name: &str, pools: &[Pool]) -> Result<Option<Step>, String> {
    let pool = pools.iter().find(|pool| pool.name == name);
    let pool = pool.ok_or("there is no such pool")?;
    if !["scrub", "pause", "resume", "cancel"].contains(&verb) {
        return Ok(None);
    }
    if !pool.can.contains(&verb) {
        return Err("this makes no sense for the pool now".into());
    }
    Ok(match (pool.kind, &pool.place) {
        ("ZFS", _) => {
            let option = match verb {
                "pause" => Some("-p"),
                "cancel" => Some("-s"),
                // Going on is starting again: ZFS knows where it was.
                _ => None,
            };
            let words = ["scrub"].into_iter().chain(option).chain([name]);
            Some(Step::Run("zpool", words.map(str::to_string).collect()))
        }
        ("Btrfs", Some(place)) => {
            let word = match verb {
                "scrub" => "start",
                "resume" => "resume",
                _ => "cancel",
            };
            Some(Step::Run(
                "btrfs",
                vec!["scrub".into(), word.into(), place.clone()],
            ))
        }
        ("Linux RAID", _) => {
            let file = format!("/sys/block/{name}/md/sync_action");
            Some(Step::Write(
                file,
                if verb == "scrub" { "check" } else { "idle" },
            ))
        }
        _ => None,
    })
}

fn for_drive(verb: &str, name: &str, drives: &[Drive]) -> Result<Option<Step>, String> {
    let drive = drives.iter().find(|drive| drive.name == name);
    let drive = drive.ok_or("there is no such drive")?;
    let device = format!("/dev/{name}");
    let smart = |words: &[&str]| {
        let words = words.iter().map(|word| word.to_string());
        Some(Step::Run(
            "smartctl",
            words.chain([device.clone()]).collect(),
        ))
    };
    Ok(match verb {
        "short" | "long" => smart(&[&format!("--test={verb}")]),
        "sleep" if drive.kind != "hard disk" => return Err("only hard disks can spin down".into()),
        "sleep" => smart(&["--set=standby,now"]),
        // Any reading wakes it.
        "wake" => Some(Step::Read(device)),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    fn pool(kind: &'static str, name: &str, can: &[&'static str]) -> Pool {
        Pool {
            name: name.into(),
            kind,
            place: Some("/data".into()),
            can: can.to_vec(),
            ..Pool::default()
        }
    }

    fn words(step: Result<Option<Step>, String>) -> String {
        match step.unwrap().unwrap() {
            Step::Run(program, args) => format!("{program} {}", args.join(" ")),
            Step::Write(file, word) => format!("{word} > {file}"),
            Step::Read(file) => format!("read {file}"),
        }
    }

    #[test]
    fn the_words_say_what_is_looked_after() {
        let said = |role, words: &[&str]| {
            let words: Vec<_> = words.iter().map(|word| word.to_string()).collect();
            run(role, &words).unwrap_err()
        };
        assert_eq!(
            said("pool", &["scrub", "not here"]),
            "there is no such pool"
        );
        assert_eq!(
            said("drive", &["short", "not here"]),
            "there is no such drive"
        );
        assert_eq!(said("pool", &["scrub"]), POOL);
        assert_eq!(said("drive", &[]), DRIVE);
    }

    #[test]
    fn each_kind_of_pool_has_its_own_way() {
        let all = ["scrub", "pause", "resume", "cancel"];
        let pools = [
            pool("ZFS", "tank", &all),
            pool("Btrfs", "my data", &all),
            pool("Linux RAID", "md0", &all),
        ];
        for (verb, name, expected) in [
            ("scrub", "tank", "zpool scrub tank"),
            ("pause", "tank", "zpool scrub -p tank"),
            ("resume", "tank", "zpool scrub tank"),
            ("cancel", "tank", "zpool scrub -s tank"),
            ("scrub", "my data", "btrfs scrub start /data"),
            ("pause", "my data", "btrfs scrub cancel /data"),
            ("resume", "my data", "btrfs scrub resume /data"),
            ("scrub", "md0", "check > /sys/block/md0/md/sync_action"),
            ("cancel", "md0", "idle > /sys/block/md0/md/sync_action"),
        ] {
            assert_eq!(words(for_pool(verb, name, &pools)), expected);
        }
        assert_eq!(for_pool("destroy", "tank", &pools), Ok(None));
        assert!(for_pool("scrub", "-a", &pools).is_err());
        let busy = [pool("ZFS", "tank", &[])];
        assert!(
            for_pool("scrub", "tank", &busy)
                .unwrap_err()
                .contains("no sense")
        );
    }

    #[test]
    fn drives_are_tested_and_put_to_sleep() {
        let drive = |name: &str, kind| Drive {
            name: name.into(),
            kind,
            ..Drive::default()
        };
        let drives = [drive("sda", "hard disk"), drive("nvme0n1", "NVMe")];
        for (verb, name, expected) in [
            ("short", "sda", "smartctl --test=short /dev/sda"),
            ("long", "nvme0n1", "smartctl --test=long /dev/nvme0n1"),
            ("sleep", "sda", "smartctl --set=standby,now /dev/sda"),
            ("wake", "sda", "read /dev/sda"),
        ] {
            assert_eq!(words(for_drive(verb, name, &drives)), expected);
        }
        assert!(for_drive("sleep", "nvme0n1", &drives).is_err());
        assert_eq!(for_drive("erase", "sda", &drives), Ok(None));
        assert!(for_drive("short", "sdb", &drives).is_err());
        assert!(for_drive("short", "../sda", &drives).is_err());
    }

    #[test]
    fn what_went_wrong_is_told() {
        let file = temp_dir().join("action");
        take(Step::Write(file.to_str().unwrap().into(), "check")).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "check");
        let run =
            |program, script: &str| take(Step::Run(program, vec!["-c".into(), script.into()]));
        assert_eq!(run("sh", "true"), Ok(()));
        assert_eq!(run("sh", "echo busy; exit 4").unwrap_err(), "busy");
        assert!(run("sh", "echo no >&2; exit 1").unwrap_err().contains("no"));
        assert!(
            run("no-such-program", "")
                .unwrap_err()
                .contains("not on this server")
        );
        // Only a disk can be read like this for certain, so this says no more than that it is tried.
        let missing = temp_dir().join("sda").to_str().unwrap().to_string();
        assert!(
            take(Step::Read(missing.clone()))
                .unwrap_err()
                .contains(&missing)
        );
        for args in [vec![], vec!["scrub".to_string()]] {
            assert_eq!(super::run("pool", &args).unwrap_err(), POOL);
            assert_eq!(super::run("drive", &args).unwrap_err(), DRIVE);
        }
    }
}
