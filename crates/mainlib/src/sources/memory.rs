//! Memory use, from /proc/meminfo. "Used" is what programs could not get back, like `free`.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Reading, Source, read_text};

pub struct Memory {
    file: PathBuf,
}

impl Memory {
    pub fn new(root: &Path) -> Self {
        Self {
            file: root.join("proc/meminfo"),
        }
    }
}

fn bytes(text: &str, name: &str) -> Option<u64> {
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))?;
    let kib: u64 = line.trim().trim_end_matches(" kB").parse().ok()?;
    Some(kib * 1024)
}

impl Source for Memory {
    fn name(&self) -> &'static str {
        "memory"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &["memp"]
    }

    fn read(&mut self) -> Result<Reading, String> {
        let text = read_text(&self.file)?;
        let (Some(total @ 1..), Some(free)) =
            (bytes(&text, "MemTotal"), bytes(&text, "MemAvailable"))
        else {
            return Err("could not understand /proc/meminfo".into());
        };
        let used = total.saturating_sub(free);
        Ok(Reading::Ready {
            values: vec![("memp", used as f64 / total as f64 * 100.0)],
            details: json!({ "total": total }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::put;
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn used_is_total_without_available() {
        let root = temp_dir();
        let text = "MemTotal:        8000 kB\nMemFree:  100 kB\nMemAvailable:    6000 kB\n";
        put(&root, "proc/meminfo", text);
        let expected = Reading::Ready {
            values: vec![("memp", 25.0)],
            details: json!({ "total": 8_192_000 }),
        };
        assert_eq!(Memory::new(&root).read(), Ok(expected));
        put(
            &root,
            "proc/meminfo",
            "MemTotal: 0 kB\nMemAvailable: 0 kB\n",
        );
        assert!(Memory::new(&root).read().is_err());
    }
}
