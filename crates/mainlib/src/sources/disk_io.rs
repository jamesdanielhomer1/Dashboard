//! Drive reads and writes in bytes per second, from /proc/diskstats.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use serde_json::Value;

use super::{Rates, Reading, Source, names_in, read_text};

/// /proc/diskstats always counts in units of 512 bytes, whatever the drive uses.
const SECTOR: u64 = 512;

pub struct DiskIo {
    root: PathBuf,
    rates: Rates,
    counted: Vec<String>,
}

impl DiskIo {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            rates: Rates::new(),
            counted: Vec::new(),
        }
    }

    /// Whole real drives. Partitions, RAID and loop devices would count the same data twice.
    fn drives(&self) -> Vec<String> {
        let folder = self.root.join("sys/block");
        let mut names = names_in(folder.clone());
        names.retain(|name| folder.join(name).join("device").exists());
        names
    }
}

/// Sectors read and written by the named drives.
fn sectors(text: &str, drives: &[String]) -> Option<[u64; 2]> {
    let mut sum = [0; 2];
    for line in text.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        if fields
            .get(2)
            .is_some_and(|name| drives.iter().any(|d| d == name))
        {
            sum[0] += fields.get(5)?.parse::<u64>().ok()?;
            sum[1] += fields.get(9)?.parse::<u64>().ok()?;
        }
    }
    Some(sum)
}

impl Source for DiskIo {
    fn name(&self) -> &'static str {
        "disk_io"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &["rd", "wr"]
    }

    fn read(&mut self) -> Result<Reading, String> {
        let drives = self.drives();
        if drives.is_empty() {
            return Ok(Reading::Absent);
        }
        let text = read_text(&self.root.join("proc/diskstats"))?;
        let counts = sectors(&text, &drives).ok_or("could not understand /proc/diskstats")?;
        if self.counted != drives {
            self.rates = Rates::new();
            self.counted = drives;
        }
        Ok(
            match self.rates.next(Instant::now(), counts.map(|c| c * SECTOR)) {
                Some([rd, wr]) => Reading::Ready {
                    values: vec![("rd", rd), ("wr", wr)],
                    details: Value::Null,
                },
                None => Reading::Starting,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{put, values};
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn counts_whole_drives_once() {
        let text = "   8       0 sda 10 0 200 5 20 0 400 9 0 0 0\n   \
                    8       1 sda1 10 0 200 5 20 0 400 9 0 0 0\n   \
                    8      16 sdb 1 0 7 5 2 0 9 9 0 0 0\n";
        let drives = ["sda".to_string(), "sdb".to_string()];
        assert_eq!(sectors(text, &drives), Some([207, 409]));
        assert_eq!(sectors("8 0 sda 10 0\n", &drives), None);

        let root = temp_dir();
        let mut io = DiskIo::new(&root);
        put(&root, "sys/block/loop0/size", "1");
        assert_eq!(io.read(), Ok(Reading::Absent));
        put(&root, "sys/block/sda/device/model", "x");
        put(&root, "proc/diskstats", text);
        assert_eq!(io.read(), Ok(Reading::Starting));
        put(
            &root,
            "proc/diskstats",
            &text.replace("sda 10 0 200", "sda 10 0 900"),
        );
        let rates = values(io.read().unwrap());
        assert!(rates[0].1 > 0.0);
        assert_eq!(rates[1], ("wr", 0.0));
        put(&root, "sys/block/sdb/device/model", "x");
        assert_eq!(io.read(), Ok(Reading::Starting));
    }
}
