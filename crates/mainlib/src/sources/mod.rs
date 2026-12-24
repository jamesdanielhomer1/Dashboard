//! Where readings come from. Each source has its own file and runs on its own thread (see
//! `hub.rs`), so one that hangs or crashes affects only its own tiles.
//!
//! To add one: copy a file, implement `Source`, and add a line to `all`.

mod cpu;
mod disk_io;
pub mod filesystems;
mod load;
mod memory;
mod network;
mod temperature;
mod ups;

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::defaults;

/// Every metric that can be charted, by the name used in YAML, commands and the page.
pub const METRICS: [&str; 13] = [
    "cpu", "memp", "disk", "temp", "load", "rx", "tx", "rd", "wr", "gpu", "gput", "upsb", "upsl",
];

/// One answer from a source.
#[derive(Debug, PartialEq)]
pub enum Reading {
    Ready {
        values: Vec<(&'static str, f64)>,
        /// Anything more than numbers, for tiles that show it. `Null` if there is none.
        details: Value,
    },
    /// Rates need two looks before there is anything to show.
    Starting,
    /// This server does not have the hardware.
    Absent,
}

pub trait Source: Send {
    fn name(&self) -> &'static str;
    fn metrics(&self) -> &'static [&'static str];
    /// Time between two looks.
    fn every(&self) -> Duration {
        defaults::READ_EVERY
    }
    /// The longest wait between two looks while it keeps failing.
    fn retry(&self) -> Duration {
        defaults::LONGEST_RETRY
    }
    /// How long one look may take before the page says that there is no answer.
    fn patience(&self) -> Duration {
        defaults::STALE_AFTER
    }
    /// Something was just changed, so the next look must not reuse an earlier one.
    fn hurry(&mut self) {}
    /// Reads once. An error is one plain sentence for the person looking at the tile.
    fn read(&mut self) -> Result<Reading, String>;
}

/// All sources, reading from `root`, which is `/` except in tests.
pub fn all(root: &Path) -> Vec<Box<dyn Source>> {
    vec![
        Box::new(cpu::Cpu::new(root)),
        Box::new(memory::Memory::new(root)),
        Box::new(load::Load::new(root)),
        Box::new(temperature::Temperature::new(root)),
        Box::new(network::Network::new(root)),
        Box::new(disk_io::DiskIo::new(root)),
        Box::new(filesystems::Filesystems::new(root)),
        Box::new(ups::UpsSource::new()),
    ]
}

fn read_text(file: &Path) -> Result<String, String> {
    fs::read_to_string(file).map_err(|e| format!("could not read {}: {e}", file.display()))
}

/// Names in a folder, sorted. A folder that is not there counts as empty.
fn names_in(folder: PathBuf) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// Turns two growing byte counters into bytes per second.
struct Rates {
    last: Option<(Instant, [u64; 2])>,
}

impl Rates {
    fn new() -> Self {
        Self { last: None }
    }

    /// `None` on the first look, and after a counter went backwards.
    fn next(&mut self, now: Instant, counts: [u64; 2]) -> Option<[f64; 2]> {
        let (then, old) = self.last.replace((now, counts))?;
        let seconds = now.duration_since(then).as_secs_f64();
        if seconds <= 0.0 || counts[0] < old[0] || counts[1] < old[1] {
            return None;
        }
        Some([0, 1].map(|i| (counts[i] - old[i]) as f64 / seconds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes `text` to `path` under a test's own root folder.
    pub fn put(root: &Path, path: &str, text: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    pub fn values(reading: Reading) -> Vec<(&'static str, f64)> {
        match reading {
            Reading::Ready { values, .. } => values,
            other => panic!("not ready: {other:?}"),
        }
    }

    #[test]
    fn rates_need_two_looks_and_survive_a_reset() {
        let mut rates = Rates::new();
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        assert_eq!(rates.next(at(0), [100, 0]), None);
        assert_eq!(rates.next(at(2), [300, 10]), Some([100.0, 5.0]));
        assert_eq!(rates.next(at(2), [300, 10]), None);
        assert_eq!(rates.next(at(4), [5, 20]), None);
        assert_eq!(rates.next(at(6), [5, 10]), None);
        assert_eq!(rates.next(at(8), [5, 10]), Some([0.0, 0.0]));
    }

    #[test]
    fn sources_have_the_names_the_api_uses() {
        let names: Vec<_> = all(Path::new("/")).iter().map(|s| s.name()).collect();
        let expected = [
            "cpu",
            "memory",
            "load",
            "temperature",
            "network",
            "disk_io",
            "filesystems",
            "ups",
        ];
        assert_eq!(names, expected);
    }

    #[test]
    fn every_metric_has_one_source() {
        let (root, none) = (Path::new("/"), Path::new("/nonexistent"));
        let mut names: Vec<_> = all(root)
            .iter()
            .chain(&crate::runs::all(root, none, none, || false))
            .flat_map(|s| s.metrics().to_vec())
            .collect();
        let mut expected = METRICS.to_vec();
        names.sort();
        expected.sort();
        assert_eq!(names, expected);
    }

    #[test]
    fn real_files_of_this_computer_can_be_read() {
        for mut source in all(Path::new("/")) {
            let first = source.read();
            assert!(first.is_ok(), "{}: {first:?}", source.name());
        }
    }
}
