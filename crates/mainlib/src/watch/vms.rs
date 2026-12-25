//! Virtual machines of libvirt, as its own program `virsh` tells about them. Only the
//! read-only connection is used.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::{Instant, UNIX_EPOCH},
};

use serde::Serialize;
use serde_json::{Value, json};

use super::Looker;
use crate::{command, defaults};

const VIRSH: &str = "virsh";
/// The read-only sockets of the old daemon for everything, and of the new one for machines alone.
const SOCKETS: [&str; 2] = [
    "run/libvirt/libvirt-sock-ro",
    "run/libvirt/virtqemud-sock-ro",
];
/// Where addresses are known from: those that libvirt gave out, then what the server heard.
const ADDRESSES: [&str; 2] = ["lease", "arp"];

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Machine {
    pub name: String,
    pub state: &'static str,
    /// Its share of the whole server's processors since the last look, in percent.
    pub cpu: Option<f64>,
    pub cpus: Option<u64>,
    /// What it was given, in bytes.
    pub memory: Option<u64>,
    /// What it takes from the server now, in bytes.
    pub used: Option<u64>,
    pub address: Option<String>,
    pub since: Option<u64>,
    /// How long its processors worked, in nanoseconds.
    #[serde(skip)]
    worked: Option<u64>,
}

/// What libvirt calls the states by number.
fn state(number: &str) -> &'static str {
    match number {
        "1" | "2" => "running",
        "3" => "paused",
        "4" => "shutting down",
        "5" => "shut off",
        "6" => "crashed",
        "7" => "asleep",
        _ => "unknown",
    }
}

/// `Domain: 'films'` and then lines such as `  state.state=1`.
fn machines(text: &str) -> Vec<Machine> {
    let mut all: Vec<Machine> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("Domain: '") {
            let name = name.strip_suffix('\'').unwrap_or(name).to_string();
            all.push(Machine {
                name,
                state: "unknown",
                ..Machine::default()
            });
            continue;
        }
        let (Some(machine), Some((key, value))) = (all.last_mut(), line.trim().split_once('='))
        else {
            continue;
        };
        let number = || value.parse::<u64>().ok();
        match key {
            "state.state" => machine.state = state(value),
            "cpu.time" => machine.worked = number(),
            "vcpu.current" => machine.cpus = number(),
            "balloon.current" => machine.memory = number().map(|kib| kib * 1024),
            "balloon.rss" => machine.used = number().map(|kib| kib * 1024),
            _ => {}
        }
    }
    all
}

/// The address in the table of `virsh domifaddr`, `192.168.1.21/24` at the end of a line. The
/// short kind comes first.
fn address(table: &str) -> Option<String> {
    let known = table.lines().filter_map(|line| {
        let mut words = line.split_whitespace().rev();
        let (address, _) = words.next()?.split_once('/')?;
        let kind = words.next()?;
        // These only work inside the machine, or on one cable.
        let near = address.starts_with("127.") || address.starts_with("fe80:") || address == "::1";
        (kind.starts_with("ipv") && !near).then(|| (kind != "ipv4", address.to_string()))
    });
    known
        .min_by_key(|(long, _)| *long)
        .map(|(_, address)| address)
}

type Ask = fn(&[&str]) -> Result<Option<String>, String>;

/// Runs `virsh`. Gives nothing if this server does not have it.
fn ask(args: &[&str]) -> Result<Option<String>, String> {
    let all = [&["-r", "-c", "qemu:///system"], args].concat();
    command::run(VIRSH, &all, defaults::COMMAND_TIME)?
        .map(|output| output.good(VIRSH))
        .transpose()
}

pub struct Vms {
    root: PathBuf,
    ask: Ask,
    processors: f64,
    /// Name → how long it had worked at the last look.
    worked: HashMap<String, (Instant, u64)>,
    /// Name → the address, and when it was asked for.
    addresses: HashMap<String, (Instant, Option<String>)>,
}

impl Vms {
    pub fn new(root: &Path) -> Self {
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            root: root.into(),
            ask,
            processors: processors as f64,
            worked: HashMap::new(),
            addresses: HashMap::new(),
        }
    }

    /// Libvirt writes the number of the process here when a machine starts.
    fn started(&self, name: &str) -> Option<u64> {
        let file = self.root.join(format!("run/libvirt/qemu/{name}.pid"));
        let at = fs::metadata(file).ok()?.modified().ok()?;
        Some(at.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
    }

    fn address(&mut self, name: &str) -> Option<String> {
        if let Some((at, address)) = self.addresses.get(name) {
            let good = if address.is_some() {
                defaults::VM_ADDRESS_KEPT
            } else {
                defaults::VM_ADDRESS_RETRY
            };
            if at.elapsed() < good {
                return address.clone();
            }
        }
        // Not knowing the address is no reason to hide the machine.
        let found = ADDRESSES.iter().find_map(|source| {
            let args = ["domifaddr", "--domain", name, "--source", source];
            address(&(self.ask)(&args).ok()??)
        });
        let known = (Instant::now(), found.clone());
        self.addresses.insert(name.into(), known);
        found
    }
}

impl Looker for Vms {
    fn look(&mut self) -> Result<Option<Value>, String> {
        if !SOCKETS.iter().any(|socket| self.root.join(socket).exists()) {
            return Ok(None);
        }
        let args = ["domstats", "--state", "--cpu-total", "--balloon", "--vcpu"];
        let Some(text) = (self.ask)(&args)? else {
            return Ok(None);
        };
        let now = Instant::now();
        let mut all = machines(&text);
        let mut worked = HashMap::new();
        for machine in &mut all {
            if ["shut off", "crashed"].contains(&machine.state) {
                self.addresses.remove(&machine.name);
                continue;
            }
            machine.address = self.address(&machine.name);
            machine.since = self.started(&machine.name);
            let Some(time) = machine.worked else { continue };
            if let Some((then, before)) = self.worked.get(&machine.name) {
                let passed = now.duration_since(*then).as_nanos() as f64;
                // It counts from 0 again after a new start.
                let share = time.checked_sub(*before).filter(|_| passed > 0.0);
                machine.cpu = share
                    .map(|time| (time as f64 / passed / self.processors * 100.0).clamp(0.0, 100.0));
            }
            worked.insert(machine.name.clone(), (now, time));
        }
        self.worked = worked;
        self.addresses
            .retain(|name, _| all.iter().any(|one| one.name == *name));
        Ok(Some(json!(all)))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::testing::temp_dir;

    const STATS: &str = "Domain: 'home assistant'
  state.state=1
  state.reason=1
  cpu.time=5000000000
  balloon.current=2097152
  balloon.maximum=4194304
  balloon.rss=1048576
  vcpu.current=2
  vcpu.maximum=4
  vcpu.0.time=4

Domain: 'win11'
  state.state=5
  cpu.time=270000000
  balloon.current=4194304
  vcpu.current=4

";
    const LEASE: &str = " Name       MAC address          Protocol     Address
-------------------------------------------------------------------------------
 vnet0      52:54:00:7e:f0:8b    ipv6         fd00::21/64
 -          -                    ipv4         192.168.1.21/24

";

    fn stand_in(args: &[&str]) -> Result<Option<String>, String> {
        Ok(Some(match args {
            ["domstats", ..] => STATS.into(),
            ["domifaddr", "--domain", "home assistant", "--source", "arp"] => LEASE.into(),
            ["domifaddr", "--domain", "home assistant", ..] => String::new(),
            _ => return Err("this was not to be asked".into()),
        }))
    }

    fn server() -> Vms {
        let root = temp_dir();
        fs::create_dir_all(root.join("run/libvirt/qemu")).unwrap();
        for file in [SOCKETS[1], "run/libvirt/qemu/home assistant.pid"] {
            fs::write(root.join(file), "").unwrap();
        }
        Vms {
            ask: stand_in,
            processors: 4.0,
            ..Vms::new(&root)
        }
    }

    #[test]
    fn machines_are_shown_with_what_is_known() {
        let mut vms = server();
        let list = vms.look().unwrap().unwrap();
        let since = list[0]["since"].as_u64().unwrap();
        assert!(since.abs_diff(crate::now()) < 60_000);
        assert_eq!(
            list,
            json!([
                { "name": "home assistant", "state": "running", "cpu": null, "cpus": 2,
                  "memory": 2_147_483_648_u64, "used": 1_073_741_824, "address": "192.168.1.21", "since": since },
                { "name": "win11", "state": "shut off", "cpu": null, "cpus": 4,
                  "memory": 4_294_967_296_u64, "used": null, "address": null, "since": null },
            ])
        );
    }

    #[test]
    fn the_processor_is_a_share_of_the_whole_server() {
        let mut vms = server();
        let before = |vms: &mut Vms, seconds, worked| {
            let then = Instant::now()
                .checked_sub(Duration::from_secs(seconds))
                .unwrap();
            vms.worked.insert("home assistant".into(), (then, worked));
            vms.look().unwrap().unwrap()[0]["cpu"].as_f64()
        };
        // 4 seconds of work in 10 seconds on 4 processors
        let share = before(&mut vms, 10, 1_000_000_000).unwrap();
        assert!((share - 10.0).abs() < 0.5, "{share}");
        // It started again.
        assert_eq!(before(&mut vms, 10, 6_000_000_000), None);
        assert_eq!(vms.worked.len(), 1);
    }

    #[test]
    fn an_address_is_kept_for_a_while() {
        let mut vms = server();
        let ago = |time| Instant::now().checked_sub(time).unwrap();
        let mut kept = |at, address: Option<&str>| {
            let known = (at, address.map(str::to_string));
            vms.addresses.insert("home assistant".into(), known);
            vms.address("home assistant")
        };
        let new = Some("192.168.1.21".to_string());
        assert_eq!(kept(Instant::now(), Some("old")).as_deref(), Some("old"));
        assert_eq!(kept(ago(defaults::VM_ADDRESS_KEPT), Some("old")), new);
        assert_eq!(kept(Instant::now(), None), None);
        assert_eq!(kept(ago(defaults::VM_ADDRESS_RETRY), None), new);
        // One that is gone, or off, is forgotten.
        vms.addresses.insert("gone".into(), (Instant::now(), None));
        vms.addresses.insert("win11".into(), (Instant::now(), None));
        vms.look().unwrap();
        assert_eq!(vms.addresses.len(), 1);
    }

    #[test]
    fn only_addresses_that_others_can_use_count() {
        let line = |kind, address| format!(" vnet0  52:54:00:7e:f0:8b  {kind}  {address}\n");
        let of = |lines: &[String]| address(&lines.concat());
        assert_eq!(of(&[line("ipv4", "127.0.0.1/8")]), None);
        assert_eq!(of(&[line("ipv6", "::1/128")]), None);
        assert_eq!(of(&[line("ipv6", "fe80::1/64")]), None);
        assert_eq!(of(&[line("N/A", "N/A")]), None);
        let long = line("ipv6", "fd00::2/64");
        assert_eq!(of(&[long]).as_deref(), Some("fd00::2"));
    }

    #[test]
    fn states_have_words() {
        let all = ["1", "2", "3", "4", "5", "6", "7", "0"].map(state);
        assert_eq!(
            all.join(", "),
            "running, running, paused, shutting down, shut off, crashed, asleep, unknown"
        );
    }

    #[test]
    fn a_server_without_libvirt_has_none() {
        let mut vms = server();
        vms.ask = |_| Ok(None);
        assert_eq!(vms.look(), Ok(None));
        vms.ask = |_| Err("virsh: no".into());
        assert_eq!(vms.look(), Err("virsh: no".into()));
        vms.root = temp_dir();
        assert_eq!(vms.look(), Ok(None));
    }
}
