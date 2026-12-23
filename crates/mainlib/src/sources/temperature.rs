//! Processor temperature, from the hardware monitor or the thermal zones. Many virtual
//! servers have neither, and then no temperature tile is offered.

use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Reading, Source, names_in, read_text};

/// Hardware monitors that belong to a processor, best first.
const CPU_MONITORS: [&str; 5] = [
    "coretemp",
    "k10temp",
    "zenpower",
    "cpu_thermal",
    "soc_thermal",
];
/// Thermal zones that belong to a processor, best first.
const CPU_ZONES: [&str; 4] = ["x86_pkg_temp", "cpu-thermal", "cpu_thermal", "soc-thermal"];

pub struct Temperature {
    root: PathBuf,
}

impl Temperature {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    /// The file with the reading, and the file with its limit if there is one.
    fn find(&self) -> Option<(PathBuf, PathBuf)> {
        let best = |class: &str, name_file: &str, known: &[&str]| {
            let folder = self.root.join(class);
            names_in(folder.clone())
                .into_iter()
                .filter_map(|entry| {
                    let entry = folder.join(entry);
                    let name = read_text(&entry.join(name_file)).ok()?;
                    let rank = known.iter().position(|k| *k == name.trim())?;
                    Some((rank, entry))
                })
                .min()
                .map(|(_, entry)| entry)
        };
        if let Some(monitor) = best("sys/class/hwmon", "name", &CPU_MONITORS) {
            // temp1 is the whole processor on all of these.
            return Some((monitor.join("temp1_input"), monitor.join("temp1_crit")));
        }
        let zone = best("sys/class/thermal", "type", &CPU_ZONES)?;
        Some((zone.join("temp"), zone.join("trip_point_0_temp")))
    }
}

fn degrees(file: &Path) -> Result<f64, String> {
    let text = read_text(file)?;
    let thousandths: f64 = text
        .trim()
        .parse()
        .map_err(|_| format!("could not understand {}", file.display()))?;
    Ok(thousandths / 1000.0)
}

impl Source for Temperature {
    fn name(&self) -> &'static str {
        "temperature"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &["temp"]
    }

    fn read(&mut self) -> Result<Reading, String> {
        let Some((input, limit)) = self.find() else {
            return Ok(Reading::Absent);
        };
        let limit = degrees(&limit).ok().filter(|l| (50.0..=125.0).contains(l));
        Ok(Reading::Ready {
            values: vec![("temp", degrees(&input)?)],
            details: json!({ "limit": limit }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::put;
    use super::*;
    use crate::testing::temp_dir;

    fn ready(value: f64, limit: Option<f64>) -> Result<Reading, String> {
        Ok(Reading::Ready {
            values: vec![("temp", value)],
            details: json!({ "limit": limit }),
        })
    }

    #[test]
    fn picks_the_processor_among_other_sensors() {
        let root = temp_dir();
        let mut source = Temperature::new(&root);
        put(&root, "sys/class/hwmon/hwmon0/name", "nvme\n");
        put(&root, "sys/class/hwmon/hwmon0/temp1_input", "30000\n");
        assert_eq!(source.read(), Ok(Reading::Absent));

        put(&root, "sys/class/thermal/thermal_zone0/type", "acpitz\n");
        put(
            &root,
            "sys/class/thermal/thermal_zone1/type",
            "cpu-thermal\n",
        );
        put(&root, "sys/class/thermal/thermal_zone1/temp", "41500\n");
        assert_eq!(source.read(), ready(41.5, None));

        put(&root, "sys/class/hwmon/hwmon1/name", "k10temp\n");
        put(&root, "sys/class/hwmon/hwmon1/temp1_input", "47250\n");
        put(&root, "sys/class/hwmon/hwmon1/temp1_crit", "95000\n");
        assert_eq!(source.read(), ready(47.25, Some(95.0)));

        put(&root, "sys/class/hwmon/hwmon1/temp1_crit", "0\n");
        assert_eq!(source.read(), ready(47.25, None));

        put(&root, "sys/class/hwmon/hwmon1/temp1_input", "none\n");
        assert!(source.read().unwrap_err().contains("temp1_input"));
    }
}
