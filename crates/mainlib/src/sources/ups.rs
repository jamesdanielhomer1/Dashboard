//! A battery behind the wall socket (UPS), asked from NUT or from apcupsd, whichever answers.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::json;

use super::{Reading, Source};
use crate::{command, defaults};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Ups {
    pub model: String,
    /// online, on battery, battery low or unknown.
    pub state: &'static str,
    /// How full the battery is, in percent.
    pub battery: Option<f64>,
    /// How much of what it can give is used, in percent and in watts.
    pub load: Option<f64>,
    pub watts: Option<f64>,
    /// Seconds that the battery lasts.
    pub runtime: Option<f64>,
    /// The charge in percent at which the server is shut down.
    pub ends_at: Option<f64>,
}

/// Runs a program and gives what it says. Nothing if it is missing or has no UPS to talk about.
type Ask = fn(&str, &[&str]) -> Option<String>;

fn ask(program: &str, args: &[&str]) -> Option<String> {
    let output = command::run(program, args, defaults::COMMAND_TIME).ok()??;
    output.good(program).ok()
}

/// `name: value` for each line.
fn pairs(text: &str) -> HashMap<&str, &str> {
    let lines = text.lines().filter_map(|line| line.split_once(':'));
    lines.map(|(a, b)| (a.trim(), b.trim())).collect()
}

/// The number that a text begins with, such as `27.0 Percent`.
fn number(text: Option<&&str>) -> Option<f64> {
    text?.split_whitespace().next()?.parse().ok()
}

fn state(on_battery: bool, low: bool, online: bool) -> &'static str {
    match (on_battery, low, online) {
        (true, true, _) => "battery low",
        (true, false, _) => "on battery",
        (false, _, true) => "online",
        _ => "unknown",
    }
}

/// The share of `most` watts that `load` percent is.
fn watts(load: Option<f64>, most: Option<f64>) -> Option<f64> {
    Some(load? * most? / 100.0)
}

fn nut(text: &str) -> Ups {
    let said = pairs(text);
    let get = |name: &str| number(said.get(name));
    let status = said.get("ups.status").copied().unwrap_or_default();
    let is = |word: &str| status.split(' ').any(|w| w == word);
    let maker = said.get("device.mfr").or(said.get("ups.mfr"));
    let model = said.get("device.model").or(said.get("ups.model"));
    let (maker, model) = (maker.copied(), model.copied().unwrap_or("UPS"));
    let load = get("ups.load");
    Ups {
        model: match maker {
            Some(maker) if !model.starts_with(maker) => format!("{maker} {model}"),
            _ => model.to_string(),
        },
        state: state(is("OB"), is("LB"), is("OL")),
        battery: get("battery.charge"),
        load,
        watts: get("ups.realpower").or(watts(load, get("ups.realpower.nominal"))),
        runtime: get("battery.runtime"),
        ends_at: get("battery.charge.low"),
    }
}

/// Nothing if apcupsd has lost its UPS.
fn apc(text: &str) -> Option<Ups> {
    let said = pairs(text);
    let get = |name: &str| number(said.get(name));
    let status = said.get("STATUS").copied()?;
    let is = |word: &str| status.split(' ').any(|w| w == word);
    if is("COMMLOST") {
        return None;
    }
    let load = get("LOADPCT");
    Some(Ups {
        model: said.get("MODEL").copied().unwrap_or("APC UPS").to_string(),
        state: state(is("ONBATT"), is("LOWBATT"), is("ONLINE")),
        battery: get("BCHARGE"),
        load,
        watts: watts(load, get("NOMPOWER")),
        runtime: get("TIMELEFT").map(|minutes| minutes * 60.0),
        ends_at: get("MBATTCHG"),
    })
}

pub struct UpsSource {
    ask: Ask,
    /// Whether one answered before. From then on, silence is a problem.
    seen: bool,
}

impl UpsSource {
    pub fn new() -> Self {
        Self { ask, seen: false }
    }

    fn look(&self) -> Option<Ups> {
        let names = (self.ask)("upsc", &["-l"]);
        let name = names.as_ref().and_then(|names| names.lines().next());
        let said = name.and_then(|name| (self.ask)("upsc", &[name.trim()]));
        said.map(|text| nut(&text)).or_else(|| {
            let said = (self.ask)("apcaccess", &["status"])?;
            apc(&said)
        })
    }
}

impl Source for UpsSource {
    fn name(&self) -> &'static str {
        "ups"
    }

    fn metrics(&self) -> &'static [&'static str] {
        &["upsb", "upsl"]
    }

    fn every(&self) -> std::time::Duration {
        defaults::UPS_EVERY
    }

    /// Three programs, one after the other.
    fn patience(&self) -> std::time::Duration {
        3 * defaults::COMMAND_TIME
    }

    fn read(&mut self) -> Result<Reading, String> {
        let Some(ups) = self.look() else {
            return if self.seen {
                Err("the program that watches the UPS does not answer".into())
            } else {
                Ok(Reading::Absent)
            };
        };
        self.seen = true;
        let known = [("upsb", ups.battery), ("upsl", ups.load)];
        Ok(Reading::Ready {
            values: known
                .into_iter()
                .filter_map(|(name, value)| Some((name, value?)))
                .collect(),
            details: json!(ups),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NUT: &str = "battery.charge: 97\nbattery.charge.low: 10\nbattery.runtime: 1830\n\
        device.mfr: APC\ndevice.model: Back-UPS ES 700G\nups.load: 20\n\
        ups.realpower.nominal: 405\nups.status: OL CHRG\n";
    const APC: &str = "APC      : 001,036,0869\nMODEL    : Back-UPS XS 950U \n\
        STATUS   : ONBATT LOWBATT\nLOADPCT  : 25.0 Percent\nBCHARGE  : 40.0 Percent\n\
        TIMELEFT : 12.5 Minutes\nMBATTCHG : 5 Percent\nNOMPOWER : 480 Watts\n";

    #[test]
    fn nut_and_apcupsd_say_the_same_things() {
        let ups = nut(NUT);
        assert_eq!(ups.model, "APC Back-UPS ES 700G");
        assert_eq!((ups.state, ups.battery), ("online", Some(97.0)));
        assert_eq!((ups.load, ups.watts), (Some(20.0), Some(81.0)));
        assert_eq!((ups.runtime, ups.ends_at), (Some(1830.0), Some(10.0)));
        let ups = apc(APC).unwrap();
        assert_eq!(ups.model, "Back-UPS XS 950U");
        assert_eq!((ups.state, ups.battery), ("battery low", Some(40.0)));
        assert_eq!((ups.load, ups.watts), (Some(25.0), Some(120.0)));
        assert_eq!((ups.runtime, ups.ends_at), (Some(750.0), Some(5.0)));
        assert_eq!(apc("STATUS : COMMLOST"), None);
        assert_eq!(apc("nothing"), None);
    }

    #[test]
    fn little_said_is_little_shown() {
        let ups = nut("ups.status: OB\nups.mfr: Eaton\nups.model: Eaton 5E\nups.realpower: 33\n");
        assert_eq!((&*ups.model, ups.state), ("Eaton 5E", "on battery"));
        assert_eq!((ups.battery, ups.load), (None, None));
        assert_eq!(ups.watts, Some(33.0));
        assert_eq!(nut("").state, "unknown");
        assert_eq!(nut("").model, "UPS");
    }

    #[test]
    fn silence_is_only_a_problem_once_there_was_a_ups() {
        let mut source = UpsSource {
            ask: |program, args| match (program, args) {
                ("upsc", ["-l"]) => Some("rack\nother\n".into()),
                ("upsc", ["rack"]) => Some(NUT.into()),
                _ => None,
            },
            seen: false,
        };
        let Ok(Reading::Ready { values, details }) = source.read() else {
            panic!("no answer")
        };
        assert_eq!(values, [("upsb", 97.0), ("upsl", 20.0)]);
        assert_eq!(details["state"], "online");
        source.ask = |_, _| None;
        assert!(source.read().unwrap_err().contains("does not answer"));
        source.seen = false;
        assert_eq!(source.read(), Ok(Reading::Absent));
        source.ask = |program, _| (program == "apcaccess").then(|| APC.into());
        assert!(matches!(source.read(), Ok(Reading::Ready { .. })));
    }
}
