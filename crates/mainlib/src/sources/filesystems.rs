//! Space on local file systems, counted like `df`. Network shares are left out, because one
//! that stopped answering would hold up the reading.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use nix::sys::statvfs::{Statvfs, statvfs};
use serde::Serialize;
use serde_json::json;

use super::{Reading, Source, read_text};

const LOCAL_TYPES: [&str; 9] = [
    "ext2", "ext3", "ext4", "xfs", "btrfs", "zfs", "f2fs", "bcachefs", "jfs",
];

pub struct Filesystems {
    root: PathBuf,
}

impl Filesystems {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Mount {
    path: String,
    kind: String,
    /// What is counted once: the device, or the pool for ZFS.
    device: String,
    /// Mounts of the other file systems in the same ZFS pool. They share its free space, and
    /// each one reports only its own used space.
    parts: Vec<String>,
}

#[derive(Serialize)]
struct Space {
    path: String,
    kind: String,
    used: u64,
    free: u64,
}

/// Undoes the `\040` style codes the kernel uses for spaces in paths.
fn unescape(text: &str) -> String {
    let mut out = Vec::new();
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let code = (*first == b'\\')
            .then(|| tail.get(..3))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match code {
            Some(byte) => {
                out.push(byte);
                rest = &tail[3..];
            }
            None => {
                out.push(*first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Local mounts, each device once. If there are none, the root folder alone, which is all
/// there is to see inside a container. Containers also have single files mounted from the
/// server outside, which `is_folder` keeps out.
fn mounts(text: &str, is_folder: impl Fn(&str) -> bool) -> Vec<Mount> {
    let all: Vec<(Mount, String)> = text
        .lines()
        .filter_map(|line| {
            let (before, after) = line.split_once(" - ")?;
            let path = unescape(before.split(' ').nth(4)?);
            let mut after = after.split(' ');
            let kind = after.next()?.to_string();
            let source = unescape(after.next()?);
            let device = match (kind.as_str(), source.split_once('/')) {
                ("zfs", Some((pool, _))) => pool.to_string(),
                _ => source.clone(),
            };
            let parts = Vec::new();
            let mount = Mount {
                path,
                kind,
                device,
                parts,
            };
            Some((mount, source))
        })
        .collect();
    let mut local: Vec<Mount> = Vec::new();
    let mut seen = HashSet::new();
    let mut sorted = all;
    // The shortest path is the main mount; the others are parts of it shown elsewhere.
    sorted.sort_by_key(|(m, _)| (m.path.len(), m.path.clone()));
    for (mount, source) in &sorted {
        if LOCAL_TYPES.contains(&mount.kind.as_str())
            && is_folder(&mount.path)
            && seen.insert(source)
        {
            match local.iter_mut().find(|m| m.device == mount.device) {
                Some(pool) => pool.parts.push(mount.path.clone()),
                None => local.push(mount.clone()),
            }
        }
    }
    if local.is_empty() {
        let mounts = sorted.into_iter().map(|(mount, _)| mount);
        local = mounts.filter(|m| m.path == "/").take(1).collect();
    }
    local
}

/// Share used, rounded the way `df` sees it: space only root can use counts as neither.
fn percent(used: u64, free: u64) -> f64 {
    let total = used + free;
    if total == 0 {
        return 0.0;
    }
    used as f64 / total as f64 * 100.0
}

/// How many bytes are used and free on each device with a local file system. ZFS is left out,
/// because its pools know better.
pub fn on_devices(root: &Path) -> Vec<(String, u64, u64)> {
    let text = read_text(&root.join("proc/self/mountinfo")).unwrap_or_default();
    let mounts = mounts(&text, |path| Path::new(path).is_dir()).into_iter();
    let mounts = mounts.filter(|mount| mount.kind != "zfs" && mount.device.starts_with("/dev/"));
    let spaces = mounts.filter_map(|mount| {
        let stat = statvfs(Path::new(&mount.path)).ok()?;
        let unit = stat.fragment_size();
        let used = (stat.blocks() - stat.blocks_free()) * unit;
        Some((mount.device, used, stat.blocks_available() * unit))
    });
    spaces.collect()
}

impl Source for Filesystems {
    fn name(&self) -> &'static str {
        "filesystems"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &["disk"]
    }

    fn read(&mut self) -> Result<Reading, String> {
        let text = read_text(&self.root.join("proc/self/mountinfo"))?;
        let mut spaces = Vec::new();
        for mount in mounts(&text, |path| Path::new(path).is_dir()) {
            // A mount this service may not look into is left out, not an error.
            let Ok(stat) = statvfs(Path::new(&mount.path)) else {
                continue;
            };
            let block = stat.fragment_size();
            if stat.blocks() == 0 {
                continue;
            }
            let used = |s: &Statvfs| (s.blocks() - s.blocks_free()) * s.fragment_size();
            let parts = mount
                .parts
                .iter()
                .filter_map(|p| statvfs(Path::new(p)).ok());
            spaces.push(Space {
                path: mount.path,
                kind: mount.kind,
                used: used(&stat) + parts.map(|s| used(&s)).sum::<u64>(),
                free: stat.blocks_available() * block,
            });
        }
        if spaces.is_empty() {
            return Ok(Reading::Absent);
        }
        let used = spaces.iter().map(|s| s.used).sum();
        let free = spaces.iter().map(|s| s.free).sum();
        Ok(Reading::Ready {
            values: vec![("disk", percent(used, free))],
            details: json!({ "used": used, "free": free, "list": spaces }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_device_counts_once_at_its_main_mount() {
        let text = "\
22 1 8:2 /sub /data/deep/copy rw - ext4 /dev/sda2 rw
23 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
24 1 0:5 / /proc rw - proc proc rw
25 1 0:40 / /mnt/my\\040disk rw - xfs /dev/sdb1 rw
26 1 0:41 / /tank rw - zfs tank rw
27 1 0:42 / /tank/films rw - zfs tank/films rw
28 1 0:43 / /mnt/nas rw - nfs4 nas:/films rw
29 1 0:44 / /tmp rw - tmpfs tmpfs rw
";
        let found: Vec<_> = mounts(text, |_| true)
            .into_iter()
            .map(|m| (m.path, m.device))
            .collect();
        let expected = [
            ("/", "/dev/sda2"),
            ("/tank", "tank"),
            ("/mnt/my disk", "/dev/sdb1"),
        ];
        assert_eq!(found, expected.map(|(a, b)| (a.to_string(), b.to_string())));
    }

    #[test]
    fn a_zfs_pool_adds_up_its_parts_once() {
        let text = "\
26 1 0:41 / /tank rw - zfs tank rw
27 1 0:42 / /tank/films rw - zfs tank/films rw
28 1 0:42 / /srv/shared/films rw - zfs tank/films rw
29 1 0:43 / /tank/music/live rw - zfs tank/music rw
30 1 0:44 / /other rw - zfs other rw
";
        let found = mounts(text, |_| true);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].parts, ["/tank/films", "/tank/music/live"]);
        assert!(found[1].parts.is_empty());
    }

    #[test]
    fn a_container_shows_its_root_folder() {
        let text = "1 0 0:9 / / rw - overlay overlay rw\n2 1 0:5 / /proc rw - proc proc rw\n\
                    3 1 8:2 /x/hosts /etc/hosts rw - ext4 /dev/sda2 rw\n";
        let found = mounts(text, |path| path != "/etc/hosts");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, "/");
        assert!(mounts("", |_| true).is_empty());
    }

    #[test]
    fn odd_paths_and_empty_disks() {
        assert_eq!(unescape(r"a\040b\011c\zz\04"), "a b\tc\\zz\\04");
        assert_eq!(percent(0, 0), 0.0);
        assert_eq!(percent(30, 10), 75.0);
    }

    #[test]
    fn figures_match_df() {
        let Reading::Ready { details, .. } = Filesystems::new(Path::new("/")).read().unwrap()
        else {
            panic!("no file systems");
        };
        let first = &details["list"][0];
        let out = std::process::Command::new("df")
            .args([
                "-B1",
                "--output=used,avail",
                first["path"].as_str().unwrap(),
            ])
            .output()
            .unwrap();
        let out = String::from_utf8(out.stdout).unwrap();
        let df: Vec<f64> = out
            .lines()
            .nth(1)
            .unwrap()
            .split_whitespace()
            .map(|n| n.parse().unwrap())
            .collect();
        for (ours, theirs) in [(&first["used"], df[0]), (&first["free"], df[1])] {
            let ours = ours.as_f64().unwrap();
            // Other programs write between the two looks.
            assert!(
                (ours - theirs).abs() <= theirs * 0.05 + 1e8,
                "{ours} {theirs}"
            );
        }
    }

    #[test]
    fn this_computer_has_some_space() {
        match Filesystems::new(Path::new("/")).read().unwrap() {
            Reading::Ready { values, details } => {
                assert!(values[0].1 > 0.0 && values[0].1 <= 100.0);
                assert!(details["used"].as_u64().unwrap() > 1_000_000);
                assert!(details["free"].as_u64().is_some());
            }
            other => panic!("{other:?}"),
        }
    }
}
