//! Processor use, from /proc/stat. Counted like `top`: everything except idle and waiting.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Reading, Source, read_text};

pub struct Cpu {
    file: PathBuf,
    last: Option<(u64, u64)>,
}

impl Cpu {
    pub fn new(root: &Path) -> Self {
        Self {
            file: root.join("proc/stat"),
            last: None,
        }
    }
}

/// Busy and total time so far.
fn times(text: &str) -> Option<(u64, u64)> {
    let line = text.lines().find_map(|l| l.strip_prefix("cpu "))?;
    let fields: Vec<u64> = line
        .split_whitespace()
        // The last two fields, guest time, are already part of the first two.
        .take(8)
        .map(|f| f.parse().ok())
        .collect::<Option<_>>()?;
    let total: u64 = fields.iter().sum();
    let idle = fields.get(3)? + fields.get(4)?;
    Some((total - idle, total))
}

impl Source for Cpu {
    fn name(&self) -> &'static str {
        "cpu"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &["cpu"]
    }

    fn read(&mut self) -> Result<Reading, String> {
        let (busy, total) =
            times(&read_text(&self.file)?).ok_or("could not understand /proc/stat")?;
        match self.last.replace((busy, total)) {
            // Waiting time can shrink a little, so both may move backwards.
            Some((old_busy, old_total)) if total > old_total => {
                let share = busy.saturating_sub(old_busy) as f64 / (total - old_total) as f64;
                Ok(Reading::Ready {
                    values: vec![("cpu", (share * 100.0).min(100.0))],
                    details: Value::Null,
                })
            }
            _ => Ok(Reading::Starting),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{put, values};
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn share_of_time_between_two_looks() {
        let root = temp_dir();
        put(
            &root,
            "proc/stat",
            "cpu  100 0 50 800 50 0 0 0 70 0\ncpu0 1 1 1 1\n",
        );
        let mut cpu = Cpu::new(&root);
        assert_eq!(cpu.read(), Ok(Reading::Starting));
        // 100 more in total: 20 user, 5 system, 70 idle, 5 waiting.
        put(&root, "proc/stat", "cpu  120 0 55 870 55 0 0 0 99 0\n");
        assert_eq!(values(cpu.read().unwrap()), [("cpu", 25.0)]);
        put(&root, "proc/stat", "intr 5\n");
        assert!(cpu.read().unwrap_err().contains("/proc/stat"));
    }
}
