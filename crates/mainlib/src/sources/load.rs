//! Load average over one minute, from /proc/loadavg.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Reading, Source, read_text};

pub struct Load {
    file: PathBuf,
}

impl Load {
    pub fn new(root: &Path) -> Self {
        Self {
            file: root.join("proc/loadavg"),
        }
    }
}

impl Source for Load {
    fn name(&self) -> &'static str {
        "load"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &["load"]
    }

    fn read(&mut self) -> Result<Reading, String> {
        let text = read_text(&self.file)?;
        let first = text.split_whitespace().next().and_then(|n| n.parse().ok());
        Ok(Reading::Ready {
            values: vec![("load", first.ok_or("could not understand /proc/loadavg")?)],
            details: Value::Null,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{put, values};
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn first_number_is_one_minute() {
        let root = temp_dir();
        assert!(Load::new(&root).read().unwrap_err().contains("loadavg"));
        put(&root, "proc/loadavg", "0.52 1.58 2.59 2/389 12345\n");
        assert_eq!(values(Load::new(&root).read().unwrap()), [("load", 0.52)]);
    }
}
