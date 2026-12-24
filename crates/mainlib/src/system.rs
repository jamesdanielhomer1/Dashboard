//! Facts about the server that do not change while it runs.

use std::{fs, path::Path};

use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct System {
    pub hostname: String,
    pub os: String,
    pub kernel: String,
    pub processor: String,
    pub cores: usize,
    /// When the server started, in milliseconds since 1970. 0 if unknown.
    pub started: u64,
}

/// Reads the facts from `root`, which is `/` except in tests. Anything missing stays empty.
pub fn read(root: &Path) -> System {
    let text = |path: &str| fs::read_to_string(root.join(path)).unwrap_or_default();
    let field = |text: &str, name: &str, split: char| {
        text.lines()
            .filter_map(|line| line.split_once(split))
            .find(|(key, _)| key.trim() == name)
            .map(|(_, value)| value.trim().trim_matches('"').to_string())
            .unwrap_or_default()
    };
    let cpuinfo = text("proc/cpuinfo");
    let started = field(&text("proc/stat"), "btime", ' ');
    System {
        hostname: text("proc/sys/kernel/hostname").trim().to_string(),
        os: field(&text("etc/os-release"), "PRETTY_NAME", '='),
        kernel: text("proc/sys/kernel/osrelease").trim().to_string(),
        processor: field(&cpuinfo, "model name", ':'),
        cores: cpuinfo
            .lines()
            .filter(|l| l.starts_with("processor"))
            .count(),
        started: started.parse::<u64>().unwrap_or(0) * 1000,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn reads_what_is_there() {
        let root = temp_dir();
        assert_eq!(read(&root), System::default());
        for folder in ["proc/sys/kernel", "etc"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        for (file, text) in [
            ("proc/sys/kernel/hostname", "box\n"),
            ("proc/sys/kernel/osrelease", "6.1.0\n"),
            (
                "etc/os-release",
                "NAME=\"X\"\nPRETTY_NAME=\"Example Linux 1\"\n",
            ),
            (
                "proc/cpuinfo",
                "processor\t: 0\nmodel name\t: Chip\n\nprocessor\t: 1\nmodel name\t: Chip\n",
            ),
            ("proc/stat", "cpu  1 2\nbtime 1700000000\n"),
        ] {
            fs::write(root.join(file), text).unwrap();
        }
        let expected = System {
            hostname: "box".into(),
            os: "Example Linux 1".into(),
            kernel: "6.1.0".into(),
            processor: "Chip".into(),
            cores: 2,
            started: 1_700_000_000_000,
        };
        assert_eq!(read(&root), expected);
    }
}
