//! Whether the server has to restart before something that was installed is used.

use std::{cmp::Ordering, fs, path::Path};

use serde::Serialize;

use super::compare;

/// Parts that everything else uses, so only a restart brings in a new version. The same list
/// that `dnf needs-restarting` goes by, with the names that other Linuxes give them.
const PARTS: [&str; 21] = [
    "kernel",
    "kernel-core",
    "kernel-rt",
    "linux",
    "linux-lts",
    "linux-zen",
    "linux-hardened",
    "linux-firmware",
    "glibc",
    "libc6",
    "systemd",
    "dbus",
    "dbus-broker",
    "dbus-daemon",
    "dbus-daemon-units",
    "microcode_ctl",
    "intel-microcode",
    "amd64-microcode",
    "intel-ucode",
    "amd-ucode",
    "amd-ucode-firmware",
];

pub fn needs(name: &str) -> bool {
    let name = name.split(':').next().unwrap_or(name);
    PARTS.contains(&name) || name.starts_with("linux-image-")
}

/// Something that is installed and waits for a restart.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Pending {
    pub needed: bool,
    /// The kernel that starts next, if it is a newer one.
    pub kernel: Option<String>,
    /// The packages that ask for it, where the server keeps a list.
    pub packages: Vec<String>,
}

pub fn pending(root: &Path) -> Pending {
    let kernel = newer_kernel(root);
    // Debian and Ubuntu leave a note.
    let note = root.join("run/reboot-required");
    let packages = fs::read_to_string(root.join("run/reboot-required.pkgs")).unwrap_or_default();
    let mut packages: Vec<_> = packages.lines().map(str::to_string).collect();
    packages.sort();
    packages.dedup();
    packages.truncate(20);
    Pending {
        needed: kernel.is_some() || note.exists(),
        kernel,
        packages,
    }
}

/// `-generic` or `.fc.x_`: what is left of a kernel's name without its numbers. A server can
/// have several kinds of kernels, and only the same kind says something about the next start.
fn kind(release: &str) -> String {
    let letters = release.chars().filter(|c| !c.is_ascii_digit());
    letters.collect::<String>().replace('.', "")
}

fn newer_kernel(root: &Path) -> Option<String> {
    let running = fs::read_to_string(root.join("proc/sys/kernel/osrelease")).ok()?;
    let running = running.trim();
    let folders = fs::read_dir(root.join("usr/lib/modules")).ok()?;
    let installed = folders.flatten().filter_map(|entry| {
        // A kernel that was removed can leave its folder behind.
        let whole = entry.path().join("modules.dep").exists();
        entry.file_name().into_string().ok().filter(|_| whole)
    });
    let newest = installed
        .filter(|release| kind(release) == kind(running))
        .max_by(|a, b| compare(a, b))?;
    (compare(&newest, running) == Ordering::Greater).then_some(newest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn a_new_kernel_asks_for_a_restart() {
        let root = temp_dir();
        assert_eq!(pending(&root), Pending::default());
        fs::create_dir_all(root.join("proc/sys/kernel")).unwrap();
        fs::write(root.join("proc/sys/kernel/osrelease"), "6.8.0-90-generic\n").unwrap();
        let install = |release: &str, whole: bool| {
            let folder = root.join("usr/lib/modules").join(release);
            fs::create_dir_all(&folder).unwrap();
            if whole {
                fs::write(folder.join("modules.dep"), "").unwrap();
            }
        };
        assert_eq!(pending(&root), Pending::default());
        install("6.8.0-90-generic", true);
        install("6.8.0-9-generic", true);
        install("6.8.0-200-generic", false);
        install("7.0.0-1-lowlatency", true);
        assert_eq!(pending(&root), Pending::default());
        install("6.8.0-101-generic", true);
        let found = pending(&root);
        assert!(found.needed);
        assert_eq!(found.kernel.as_deref(), Some("6.8.0-101-generic"));
    }

    #[test]
    fn the_note_of_debian_counts_too() {
        let root = temp_dir();
        fs::create_dir_all(root.join("run")).unwrap();
        fs::write(root.join("run/reboot-required"), "").unwrap();
        fs::write(
            root.join("run/reboot-required.pkgs"),
            "libc6\ndbus\nlibc6\n",
        )
        .unwrap();
        let found = pending(&root);
        assert!(found.needed && found.kernel.is_none());
        assert_eq!(found.packages, ["dbus", "libc6"]);
    }

    #[test]
    fn knows_what_is_only_used_after_a_restart() {
        for name in ["linux-image-6.8.0-101-generic", "libc6:i386", "kernel"] {
            assert!(needs(name), "{name}");
        }
        for name in ["nginx", "linux-libc-dev", "kernel-tools"] {
            assert!(!needs(name), "{name}");
        }
    }
}
