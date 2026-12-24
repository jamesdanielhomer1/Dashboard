//! Graphics cards. NVIDIA's are asked with its own program. Linux tells about AMD and Intel in
//! `/sys`; an Intel card has no counter of its work, so the time it was not asleep stands for it.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use serde::Serialize;
use serde_json::{Value, json};

use super::Looker;
use crate::{command, defaults};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Card {
    pub name: String,
    /// How busy it is, in percent.
    pub load: Option<f64>,
    pub memory_used: Option<u64>,
    pub memory: Option<u64>,
    pub temperature: Option<f64>,
    /// In watts.
    pub power: Option<f64>,
}

/// The program is not where others are on Windows' own Linux.
const NVIDIA: [&str; 2] = ["nvidia-smi", "/usr/lib/wsl/lib/nvidia-smi"];
const ASKED: &str =
    "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw";

/// What the makers are called in `/sys`, here, and in the names of their cards.
const MAKERS: [(&str, &str); 2] = [("0x1002", "AMD"), ("0x8086", "Intel")];
const NAMES: [&str; 2] = ["usr/share/misc/pci.ids", "usr/share/hwdata/pci.ids"];

/// `NVIDIA GeForce RTX 3060, 12, 1024, 12288, 41, 35.20`
fn nvidia(text: &str) -> Vec<Card> {
    let cards = text.lines().filter_map(|line| {
        let words: Vec<_> = line.split(", ").map(str::trim).collect();
        let [name, rest @ ..] = &words[..] else {
            return None;
        };
        // What a card does not know is "[N/A]".
        let number = |i: usize| rest.get(i)?.parse::<f64>().ok();
        let bytes = |i| number(i).map(|mib| (mib * 1_048_576.0) as u64);
        (rest.len() == 5).then(|| Card {
            name: name.to_string(),
            load: number(0),
            memory_used: bytes(1),
            memory: bytes(2),
            temperature: number(3),
            power: number(4),
        })
    });
    cards.collect()
}

/// The name of a card in the list of all PCI devices, `DG2 [Arc A380]` as `Arc A380`.
fn name_in(list: &str, maker: &str, card: &str) -> Option<String> {
    let bare = |id: &str| id.trim_start_matches("0x").to_lowercase();
    let (maker, card) = (format!("{}  ", bare(maker)), format!("\t{}  ", bare(card)));
    let mut lines = list.lines().skip_while(|line| !line.starts_with(&maker));
    lines.next()?;
    let mut cards = lines.take_while(|line| line.starts_with(['\t', '#']) || line.is_empty());
    let name = cards.find_map(|line| line.strip_prefix(&card))?.trim();
    let inside = name
        .split_once('[')
        .and_then(|(_, rest)| rest.split_once(']'));
    Some(inside.map_or(name, |(inside, _)| inside).to_string())
}

fn text(file: PathBuf) -> Option<String> {
    Some(fs::read_to_string(file).ok()?.trim().to_string())
}

fn number(file: PathBuf) -> Option<f64> {
    text(file)?.parse().ok()
}

/// Folders and files in a folder whose names begin with a word.
fn inside(folder: &Path, start: &str) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found: Vec<_> = entries
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(start))
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found
}

/// How long the parts of an Intel card were asleep since the server started, in milliseconds.
fn asleep(card: &Path) -> Vec<f64> {
    let new = inside(&card.join("gt"), "gt")
        .into_iter()
        .map(|part| part.join("rc6_residency_ms"));
    let newest = inside(&card.join("device"), "tile")
        .into_iter()
        .flat_map(|tile| inside(&tile, "gt"))
        .map(|part| part.join("gtidle/idle_residency_ms"));
    // One that never slept cannot sleep, and says nothing about its work.
    let sleeps = |time: &f64| *time > 0.0;
    let times: Vec<_> = new
        .chain(newest)
        .filter_map(number)
        .filter(sleeps)
        .collect();
    if times.is_empty() {
        let all = number(card.join("power/rc6_residency_ms"));
        return all.filter(sleeps).into_iter().collect();
    }
    times
}

/// Counters that grow, as they were at the last look.
struct Counted {
    at: Instant,
    asleep: Vec<f64>,
    energy: Option<f64>,
}

pub struct Gpus {
    root: PathBuf,
    nvidia: fn() -> Option<String>,
    names: HashMap<PathBuf, String>,
    counted: HashMap<PathBuf, Counted>,
}

fn ask_nvidia() -> Option<String> {
    let args = [ASKED, "--format=csv,noheader,nounits"];
    NVIDIA.iter().find_map(|program| {
        let output = command::run(program, &args, defaults::COMMAND_TIME).ok()??;
        output.good(program).ok()
    })
}

impl Gpus {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            nvidia: ask_nvidia,
            names: HashMap::new(),
            counted: HashMap::new(),
        }
    }

    fn name(&mut self, card: &Path, maker: (&str, &str)) -> String {
        if let Some(name) = self.names.get(card) {
            return name.clone();
        }
        let id = text(card.join("device/device")).unwrap_or_default();
        let list = NAMES
            .iter()
            .find_map(|file| fs::read(self.root.join(file)).ok());
        let list = String::from_utf8_lossy(&list.unwrap_or_default()).into_owned();
        let name = name_in(&list, maker.0, &id).unwrap_or("graphics card".into());
        let name = format!("{} {name}", maker.1);
        self.names.insert(card.to_path_buf(), name.clone());
        name
    }

    /// The cards of AMD and Intel.
    fn others(&mut self, now: Instant) -> Vec<Card> {
        let mut cards = Vec::new();
        for card in inside(&self.root.join("sys/class/drm"), "card") {
            // The others are its sockets for screens, such as card0-HDMI-A-1.
            if card
                .file_name()
                .is_some_and(|name| name.to_string_lossy().contains('-'))
            {
                continue;
            }
            let id = text(card.join("device/vendor")).unwrap_or_default();
            let Some(maker) = MAKERS.into_iter().find(|(known, _)| *known == id) else {
                continue;
            };
            let device = card.join("device");
            let sensors = inside(&device.join("hwmon"), "hwmon").into_iter().next();
            let sensor = |file: &str| number(sensors.as_ref()?.join(file));
            let new = Counted {
                at: now,
                asleep: asleep(&card),
                energy: sensor("energy1_input"),
            };
            let old = self.counted.remove(&card);
            // Milliseconds, and what each counter grew by.
            let passed = old.map(|old| (now.duration_since(old.at).as_secs_f64() * 1000.0, old));
            let passed = passed.filter(|(time, _)| *time > 0.0);
            let awake = passed.as_ref().and_then(|(time, old)| {
                let parts = new.asleep.iter().zip(&old.asleep);
                let shares = parts.map(|(new, old)| 100.0 - (new - old) / time * 100.0);
                shares.reduce(f64::max).map(|share| share.clamp(0.0, 100.0))
            });
            let used = passed.as_ref().and_then(|(time, old)| {
                let grown = new.energy? - old.energy?;
                (grown >= 0.0).then_some(grown / time / 1000.0)
            });
            self.counted.insert(card.clone(), new);
            let bytes = |file: &str| number(device.join(file)).map(|n| n as u64);
            cards.push(Card {
                name: self.name(&card, maker),
                load: number(device.join("gpu_busy_percent")).or(awake),
                memory_used: bytes("mem_info_vram_used"),
                memory: bytes("mem_info_vram_total"),
                temperature: sensor("temp1_input")
                    .or_else(|| sensor("temp2_input"))
                    .map(|n| n / 1000.0),
                power: sensor("power1_average")
                    .or_else(|| sensor("power1_input"))
                    .map(|n| n / 1e6)
                    .or(used),
            });
        }
        cards
    }
}

impl Looker for Gpus {
    fn look(&mut self) -> Result<Option<Value>, String> {
        let mut cards = (self.nvidia)().map_or(Vec::new(), |text| nvidia(&text));
        cards.extend(self.others(Instant::now()));
        Ok((!cards.is_empty())
            .then(|| json!({ "cards": cards, "transcodes": transcodes(&self.root) })))
    }
}

/// Programs that turn one video into another with the help of a card, by the words they were
/// started with. The cards themselves do not count them all in the same way.
fn transcodes(root: &Path) -> usize {
    const HELP: [&str; 7] = ["vaapi", "qsv", "nvenc", "cuvid", "cuda", "amf", "vulkan"];
    let running = inside(&root.join("proc"), "").into_iter().filter(|folder| {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with(|c: char| c.is_ascii_digit())
    });
    running
        .filter_map(|folder| text(folder.join("cmdline")))
        .filter(|line| {
            let mut words = line.split('\0');
            let program = words.next().unwrap_or_default().rsplit('/').next();
            program.is_some_and(|name| name.contains("ffmpeg") || name == "Plex Transcoder")
                && words.any(|word| HELP.iter().any(|help| word.contains(help)))
        })
        .count()
}

/// The numbers to keep: those of the busiest card.
pub fn values(details: &Value) -> Vec<(&'static str, f64)> {
    let cards = details["cards"].as_array().into_iter().flatten();
    let most = |name: &str| {
        let known = cards.clone().filter_map(|card| card[name].as_f64());
        known.reduce(f64::max)
    };
    [("gpu", most("load")), ("gput", most("temperature"))]
        .into_iter()
        .filter_map(|(name, value)| Some((name, value?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::testing::temp_dir;

    fn put(root: &Path, path: &str, text: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    #[test]
    fn nvidia_leaves_out_what_it_does_not_know() {
        let cards = nvidia(
            "NVIDIA GeForce RTX 3060, 12, 1024, 12288, 41, 35.20\nTesla M40, [N/A], 0, 11448, 30, [N/A]\nrubbish\n",
        );
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].name, "NVIDIA GeForce RTX 3060");
        assert_eq!(cards[0].load, Some(12.0));
        assert_eq!(cards[0].memory_used, Some(1 << 30));
        assert_eq!(cards[0].memory, Some(12 << 30));
        assert_eq!(cards[0].temperature, Some(41.0));
        assert_eq!(cards[0].power, Some(35.2));
        assert_eq!((cards[1].load, cards[1].power), (None, None));
    }

    const IDS: &str = "1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t56a5  Wrong one\n\
        8086  Intel Corporation\n# a remark\n\t1234  Plain name\n\t56a5  DG2 [Arc A380]\n\
        \t\t1111 2222  A board\nffff  Last\n\t9999  Not theirs\n";

    #[test]
    fn a_card_has_the_name_from_the_list() {
        assert_eq!(name_in(IDS, "0x8086", "0x56A5").unwrap(), "Arc A380");
        assert_eq!(name_in(IDS, "0x8086", "0x1234").unwrap(), "Plain name");
        assert_eq!(name_in(IDS, "0x8086", "0x9999"), None);
        assert_eq!(name_in(IDS, "0x10de", "0x1234"), None);
    }

    fn gpus(root: &Path) -> Gpus {
        Gpus {
            nvidia: || None,
            ..Gpus::new(root)
        }
    }

    #[test]
    fn amd_counts_its_work_itself() {
        let root = temp_dir();
        assert_eq!(gpus(&root).look(), Ok(None));
        let card = "sys/class/drm/card0/device";
        for (file, text) in [
            ("vendor", "0x1002\n"),
            ("device", "0x73ff\n"),
            ("gpu_busy_percent", "37\n"),
            ("mem_info_vram_used", "1000\n"),
            ("mem_info_vram_total", "8000\n"),
            ("hwmon/hwmon3/temp1_input", "52000\n"),
            ("hwmon/hwmon3/power1_average", "21000000\n"),
        ] {
            put(&root, &format!("{card}/{file}"), text);
        }
        put(&root, "sys/class/drm/card0-DP-1/device/vendor", "0x1002");
        // The picture that a virtual server has is no card
        put(&root, "sys/class/drm/card1/device/vendor", "0x1234");
        let found = gpus(&root).look().unwrap().unwrap();
        assert_eq!(found["cards"].as_array().unwrap().len(), 1);
        let expected = json!({ "name": "AMD graphics card", "load": 37.0, "memory_used": 1000,
            "memory": 8000, "temperature": 52.0, "power": 21.0 });
        assert_eq!(found["cards"][0], expected);
        assert_eq!(values(&found), [("gpu", 37.0), ("gput", 52.0)]);
        assert_eq!(values(&json!({ "cards": [{ "load": null }] })), []);
    }

    #[test]
    fn intel_works_while_it_is_not_asleep() {
        let root = temp_dir();
        put(&root, "usr/share/misc/pci.ids", IDS);
        let card = "sys/class/drm/card0";
        put(&root, &format!("{card}/device/vendor"), "0x8086");
        put(&root, &format!("{card}/device/device"), "0x56a5");
        let sleep = |ms: &str| put(&root, &format!("{card}/gt/gt0/rc6_residency_ms"), ms);
        let energy = format!("{card}/device/hwmon/hwmon1/energy1_input");
        sleep("5000");
        put(&root, &energy, "1000000");
        let mut gpus = gpus(&root);
        let start = Instant::now();
        let first = gpus.others(start);
        assert_eq!(first[0].name, "Intel Arc A380");
        assert_eq!((first[0].load, first[0].power), (None, None));
        // A quarter of four seconds awake, and 40 joules
        sleep("8000");
        put(&root, &energy, "41000000");
        let second = gpus.others(start + Duration::from_secs(4));
        assert_eq!((second[0].load, second[0].power), (Some(25.0), Some(10.0)));
        // The part that works most counts, and an older Linux has only one number for all
        put(&root, &format!("{card}/gt/gt1/rc6_residency_ms"), "7");
        assert_eq!(asleep(&root.join(card)), [8000.0, 7.0]);
        fs::remove_dir_all(root.join(card).join("gt")).unwrap();
        put(&root, &format!("{card}/power/rc6_residency_ms"), "9");
        assert_eq!(asleep(&root.join(card)), [9.0]);
        put(
            &root,
            &format!("{card}/device/tile0/gt0/gtidle/idle_residency_ms"),
            "3",
        );
        assert_eq!(asleep(&root.join(card)), [3.0]);
        put(
            &root,
            &format!("{card}/device/tile0/gt0/gtidle/idle_residency_ms"),
            "0",
        );
        assert_eq!(asleep(&root.join(card)), [9.0]);
    }

    #[test]
    fn videos_that_a_card_works_on_are_counted() {
        let root = temp_dir();
        for (pid, line) in [
            (
                "10",
                "/usr/lib/jellyfin-ffmpeg/ffmpeg\0-init_hw_device\0vaapi=va:",
            ),
            ("11", "ffmpeg\0-i\0film.mkv"),
            (
                "12",
                "/usr/lib/plex/Plex Transcoder\0-hwaccel:0\0nvdec\0-codec\0h264_nvenc",
            ),
            ("13", "grep\0vaapi"),
            ("self", "ffmpeg\0-hwaccel\0qsv"),
        ] {
            put(&root, &format!("proc/{pid}/cmdline"), line);
        }
        assert_eq!(transcodes(&root), 2);
    }
}
