//! Network traffic in bytes per second, from /sys/class/net.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use serde_json::json;

use super::{Rates, Reading, Source, names_in, read_text};

pub struct Network {
    folder: PathBuf,
    rates: Rates,
    /// Rates restart when a network card appears or goes away.
    counted: Vec<String>,
}

impl Network {
    pub fn new(root: &Path) -> Self {
        Self {
            folder: root.join("sys/class/net"),
            rates: Rates::new(),
            counted: Vec::new(),
        }
    }

    /// Real network cards. Bridges and container links would count the same traffic twice.
    /// Where nothing is marked as real, such as inside a container, everything but loopback.
    fn cards(&self) -> Vec<String> {
        let mut all = names_in(self.folder.clone());
        all.retain(|name| name != "lo" && self.folder.join(name).join("statistics").exists());
        let real: Vec<_> = all
            .iter()
            .filter(|name| self.folder.join(name).join("device").exists())
            .cloned()
            .collect();
        if real.is_empty() { all } else { real }
    }

    fn count(&self, card: &str, name: &str) -> Result<u64, String> {
        let file = self.folder.join(card).join("statistics").join(name);
        let text = read_text(&file)?;
        text.trim()
            .parse()
            .map_err(|_| format!("could not understand {}", file.display()))
    }
}

impl Source for Network {
    fn name(&self) -> &'static str {
        "network"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &["rx", "tx"]
    }

    fn read(&mut self) -> Result<Reading, String> {
        let cards = self.cards();
        if cards.is_empty() {
            return Ok(Reading::Absent);
        }
        let mut counts = [0; 2];
        for card in &cards {
            counts[0] += self.count(card, "rx_bytes")?;
            counts[1] += self.count(card, "tx_bytes")?;
        }
        if self.counted != cards {
            self.rates = Rates::new();
            self.counted = cards;
        }
        Ok(match self.rates.next(Instant::now(), counts) {
            Some([rx, tx]) => Reading::Ready {
                values: vec![("rx", rx), ("tx", tx)],
                details: json!({ "cards": self.counted }),
            },
            None => Reading::Starting,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::put;
    use super::*;
    use crate::testing::temp_dir;

    fn card(root: &Path, name: &str, rx: u64, tx: u64) {
        put(
            root,
            &format!("sys/class/net/{name}/statistics/rx_bytes"),
            &format!("{rx}\n"),
        );
        put(
            root,
            &format!("sys/class/net/{name}/statistics/tx_bytes"),
            &format!("{tx}\n"),
        );
    }

    #[test]
    fn counts_real_cards_only_when_there_are_any() {
        let root = temp_dir();
        let mut network = Network::new(&root);
        assert_eq!(network.read(), Ok(Reading::Absent));
        card(&root, "lo", 5, 5);
        assert_eq!(network.read(), Ok(Reading::Absent));
        card(&root, "veth1", 5, 5);
        assert_eq!(network.cards(), ["veth1"]);
        assert_eq!(network.read(), Ok(Reading::Starting));
        card(&root, "eth0", 100, 100);
        put(&root, "sys/class/net/eth0/device/vendor", "x");
        assert_eq!(network.cards(), ["eth0"]);
        assert_eq!(
            network.read(),
            Ok(Reading::Starting),
            "a new set of cards starts again"
        );
        card(&root, "eth0", 1100, 100);
        match network.read().unwrap() {
            Reading::Ready { values, details } => {
                assert_eq!(values[0].0, "rx");
                assert!(values[0].1 > 0.0);
                assert_eq!(values[1], ("tx", 0.0));
                assert_eq!(details, json!({ "cards": ["eth0"] }));
            }
            other => panic!("{other:?}"),
        }
    }
}
