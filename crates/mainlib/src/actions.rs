//! What can be done to the server: the one list of actions, the command behind each, and what
//! people are told before it runs. To add one, add it to `OPS`.

use serde::Serialize;

use crate::{defaults::SESSION_MINUTES_CHOICES, logs::is_name};

/// What an action is done to.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Container,
    Service,
    /// A virtual machine of libvirt.
    Vm,
    Timer,
    Pool,
    Drive,
    Server,
    /// `COMMAND:PID`, as `runs/processes.rs` names it.
    Process,
    /// A plugin of the dashboard, by its id.
    Plugin,
    /// Someone who may sign in to the dashboard, or not.
    Person,
    /// A setting of the dashboard. The target is what it becomes.
    Setting,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Op {
    /// `container.restart`: the same name in the YAML, the API, the commands and the log.
    pub name: &'static str,
    pub kind: Kind,
    pub label: &'static str,
    /// `films is already being restarted.`
    #[serde(skip)]
    pub doing: &'static str,
    /// The program and its words. The target comes last.
    #[serde(skip)]
    command: &'static [&'static str],
    /// States in which it does something, or an empty list for all of them.
    #[serde(skip)]
    fits: &'static [&'static str],
    /// Whether something stops working. Then a person has to confirm it.
    pub disruptive: bool,
}

const OFF: &[&str] = &["stopped", "finished", "failed"];
/// A service that finished did its work and still counts as on.
const SERVICE_OFF: &[&str] = &["stopped", "failed"];
const SERVICE_ON: &[&str] = &["running", "starting", "restarting", "stopping", "finished"];
const ON: &[&str] = &[
    "running",
    "starting",
    "restarting",
    "unhealthy",
    "paused",
    "stopping",
];
const AWAKE: &[&str] = &["running", "unhealthy", "starting"];

/// What a virtual machine can be, beside running and paused.
const VM_OFF: &[&str] = &["shut off", "crashed"];
const VM_ON: &[&str] = &["running", "paused", "shutting down", "asleep"];

const fn op(
    name: &'static str,
    kind: Kind,
    [label, doing]: [&'static str; 2],
    command: &'static [&'static str],
    fits: &'static [&'static str],
    disruptive: bool,
) -> Op {
    Op {
        name,
        kind,
        label,
        doing,
        command,
        fits,
        disruptive,
    }
}

use Kind::{Container, Drive, Person, Plugin, Pool, Process, Server, Service, Setting, Timer, Vm};

/// With its path, because sudo looks for programs in its own places.
const MAINLIB: &str = "/usr/local/bin/mainlib";
/// The machines of the whole server, and not those of one person.
pub const LIBVIRT: &str = "qemu:///system";

#[rustfmt::skip]
pub const OPS: [Op; 34] = [
    op("container.start", Container, ["Start", "started"], &["docker", "start"], OFF, false),
    op("container.stop", Container, ["Stop", "stopped"], &["docker", "stop"], ON, true),
    op("container.restart", Container, ["Restart", "restarted"], &["docker", "restart"], ON, true),
    op("container.pause", Container, ["Pause", "paused"], &["docker", "pause"], AWAKE, true),
    op("container.unpause", Container, ["Go on", "woken up"], &["docker", "unpause"], &["paused"], false),
    op("service.start", Service, ["Start", "started"], &["systemctl", "start"], SERVICE_OFF, false),
    op("service.stop", Service, ["Stop", "stopped"], &["systemctl", "stop"], SERVICE_ON, true),
    op("service.restart", Service, ["Restart", "restarted"], &["systemctl", "restart"], SERVICE_ON, true),
    op("service.enable", Service, ["Start with the server", "switched on"], &["systemctl", "enable"], &["disabled"], false),
    op("service.disable", Service, ["Do not start with the server", "switched off"], &["systemctl", "disable"], &["enabled"], true),
    op("vm.start", Vm, ["Start", "started"], &["virsh", "-c", LIBVIRT, "start"], VM_OFF, false),
    op("vm.shutdown", Vm, ["Shut down", "asked to shut down"], &["virsh", "-c", LIBVIRT, "shutdown"], &["running"], true),
    op("vm.reboot", Vm, ["Reboot", "asked to restart"], &["virsh", "-c", LIBVIRT, "reboot"], &["running"], true),
    op("vm.kill", Vm, ["Force stop", "stopped by force"], &["virsh", "-c", LIBVIRT, "destroy"], VM_ON, true),
    // The work can take hours, so nothing waits for its end.
    op("timer.run", Timer, ["Run now", "started"], &["systemctl", "start", "--no-block"], &[], false),
    op("pool.scrub", Pool, ["Scrub", "checked"], &[MAINLIB, "pool", "scrub"], &[], true),
    op("pool.pause", Pool, ["Pause scrub", "paused"], &[MAINLIB, "pool", "pause"], &[], false),
    op("pool.resume", Pool, ["Resume scrub", "checked"], &[MAINLIB, "pool", "resume"], &[], false),
    op("pool.cancel", Pool, ["Cancel scrub", "left alone"], &[MAINLIB, "pool", "cancel"], &[], true),
    op("drive.short", Drive, ["Short SMART test", "tested"], &[MAINLIB, "drive", "short"], &[], false),
    op("drive.long", Drive, ["Long SMART test", "tested"], &[MAINLIB, "drive", "long"], &[], false),
    op("drive.sleep", Drive, ["Spin down", "put to sleep"], &[MAINLIB, "drive", "sleep"], &[], true),
    op("drive.wake", Drive, ["Wake", "woken up"], &[MAINLIB, "drive", "wake"], &[], false),
    op("server.reboot", Server, ["Restart the server", "restarted"], &["systemctl", "reboot"], &[], true),
    op("server.shutdown", Server, ["Shut down", "shut down"], &["systemctl", "poweroff"], &[], true),
    op("process.kill", Process, ["Kill", "ended"], &[MAINLIB, "end"], &[], true),
    op("plugin.add", Plugin, ["Add plugin", "added"], &[MAINLIB, "plugin", "add"], &[], false),
    op("plugin.on", Plugin, ["Switch on", "switched on"], &[MAINLIB, "plugin", "on"], &[], false),
    op("plugin.off", Plugin, ["Switch off", "switched off"], &[MAINLIB, "plugin", "off"], &[], true),
    op("plugin.remove", Plugin, ["Remove", "removed"], &[MAINLIB, "plugin", "remove"], &[], true),
    op("person.allow", Person, ["Let sign in", "allowed to sign in"], &[MAINLIB, "set", "allow"], &[], false),
    op("person.refuse", Person, ["Do not let sign in", "refused"], &[MAINLIB, "set", "refuse"], &[], true),
    op("setting.terminal", Setting, ["Terminal", "saved"], &[MAINLIB, "set", "terminal"], &[], false),
    op("setting.timeout", Setting, ["Sign out after", "saved"], &[MAINLIB, "set", "timeout"], &[], false),
];

const UNITS: [&str; 6] = [".target", ".socket", ".mount", ".path", ".slice", ".swap"];

/// The ones that a dashboard may have.
pub fn for_dashboards() -> impl Iterator<Item = &'static Op> {
    OPS.iter().filter(|op| op.in_dashboards())
}

pub fn find(name: &str) -> Option<&'static Op> {
    OPS.iter().find(|op| op.name == name)
}

/// A name that people chose freely, with spaces and the letters of any language.
fn is_free_name(name: &str) -> bool {
    (1..=255).contains(&name.len()) && !name.starts_with('-') && !name.chars().any(char::is_control)
}

impl Op {
    /// Turns the server off, if only for a moment, or changes the dashboard for everyone.
    /// A person always decides this.
    pub fn is_grave(&self) -> bool {
        !matches!(self.kind, Container | Service | Vm | Timer | Pool | Drive)
    }

    /// Whether a dashboard may have it behind a button or a click. Who may sign in is not for
    /// a button that someone else can have put there under another name.
    pub fn in_dashboards(&self) -> bool {
        self.kind == Server || !self.is_grave()
    }

    /// The word after the dot, such as "scrub".
    pub fn verb(&self) -> &'static str {
        self.name
            .split_once('.')
            .map_or(self.name, |(_, verb)| verb)
    }

    /// What there is to say when it went well, for what goes on after the command ended.
    pub fn done(&self, target: &str) -> Option<String> {
        Some(match self.name {
            "pool.scrub" => format!("The scrub of {target} has started."),
            "pool.pause" => format!("The scrub of {target} waits."),
            "pool.resume" => format!("The scrub of {target} goes on."),
            "pool.cancel" => format!("The scrub of {target} was cancelled."),
            "drive.short" | "drive.long" => format!("The test of {target} has started."),
            "drive.sleep" => format!("{target} spins down."),
            "drive.wake" => format!("{target} is awake."),
            // The machine does it by itself, and takes its time.
            "plugin.add" => "The plugin was added.".into(),
            "vm.shutdown" => format!("{target} was asked to shut down."),
            "vm.reboot" => format!("{target} was asked to restart."),
            _ => return None,
        })
    }

    /// What to say about it in a chart later. Nothing for what changes nothing there.
    pub fn happened(&self, target: &str) -> Option<String> {
        let done = self.doing;
        match (self.kind, self.verb()) {
            (Container | Service, "enable" | "disable") => None,
            (Container | Service | Vm | Timer, _) => Some(format!("{target} {done}")),
            (Pool, _) => Some(self.done(target)?.trim_end_matches('.').into()),
            (Server, _) => Some(format!("The server was {done}")),
            _ => None,
        }
    }

    /// Whether `target` could be the name of such a thing. The server alone has none.
    pub fn takes(&self, target: &str) -> bool {
        match self.kind {
            Server => target.is_empty(),
            Person => rules::is_user_name(target),
            Plugin if self.name == "plugin.add" => {
                let short = target.len() <= 1000 && !target.chars().any(char::is_control);
                target.starts_with('/') && short
            }
            // Btrfs pools are called what people like, or where they are mounted.
            Pool => is_free_name(target),
            // A number would mean another machine to virsh: the one it started as that number.
            Vm => is_free_name(target) && !target.bytes().all(|c| c.is_ascii_digit()),
            Process => {
                let short = target.len() <= 255 && !target.chars().any(char::is_control);
                let number = target.rsplit_once(':').map(|(_, number)| number);
                short && number.is_some_and(|n| n.parse::<u64>().is_ok())
            }
            Setting if self.name == "setting.terminal" => matches!(target, "on" | "off"),
            Setting => target
                .parse()
                .is_ok_and(|n| SESSION_MINUTES_CHOICES.contains(&n)),
            _ => is_name(target),
        }
    }

    /// Adding a plugin needs more than its folder: who it is for, what it may do, and the mark
    /// of what the person read, each followed by a space.
    fn adding(&self, target: &str) -> Option<Vec<String>> {
        let [person, allowed, mark, folder] =
            target.splitn(4, ' ').collect::<Vec<_>>().try_into().ok()?;
        let plain = |text: &str| {
            !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == ',')
        };
        if !rules::is_user_name(person) || !plain(allowed) || !plain(mark) || !self.takes(folder) {
            return None;
        }
        let words = [
            folder,
            "--for",
            person,
            "--allow",
            allowed,
            "--reviewed",
            mark,
            "--yes",
        ];
        let all = self.command.iter().chain(&words);
        Some(all.map(|word| word.to_string()).collect())
    }

    /// The program and its arguments. Nothing for a name that is not one.
    pub fn command(&self, target: &str) -> Option<Vec<String>> {
        if self.name == "plugin.add" {
            return self.adding(target);
        }
        if !self.takes(target) {
            return None;
        }
        let mut words: Vec<_> = self.command.iter().map(|word| word.to_string()).collect();
        match self.kind {
            Server => {}
            // Here the target is the number of the process and when it started, because the
            // number alone may mean another one by now.
            Process => {
                let (number, started) = target.rsplit_once(':')?;
                number.parse::<u32>().ok()?;
                words.extend([number.into(), started.into()]);
            }
            Container | Vm | Pool | Drive | Plugin | Person | Setting => words.push(target.into()),
            // A timer can start other things than services, and those come with their full name.
            Timer if UNITS.iter().any(|kind| target.ends_with(kind)) => words.push(target.into()),
            Service | Timer => words.push(format!("{target}.service")),
        }
        Some(words)
    }

    /// Why it makes no sense now, or nothing if it does. `state` is how the thing is, and `boot`
    /// is whether a service starts with the server.
    pub fn pointless(&self, target: &str, state: &str, boot: &str) -> Option<String> {
        let own = target == "mainlib" || target.starts_with("mainlib-");
        if self.kind == Service && own && !self.name.ends_with("able") {
            return Some(
                "This is the dashboard itself, so it cannot see how this ends. Use a terminal over SSH.".into(),
            );
        }
        if self.kind == Process {
            let (command, number) = target.rsplit_once(':').unwrap_or_default();
            return match (command, number) {
                (_, "1") => Some("Everything on this server hangs on this process.".into()),
                ("mainlib", _) => Some("This is the dashboard itself.".into()),
                _ => None,
            };
        }
        if self.fits.is_empty() {
            return None;
        }
        if self.name.ends_with("able") {
            return match boot {
                boot if self.fits.contains(&boot) => None,
                "enabled" => Some("It already starts with the server.".into()),
                "disabled" => Some("It does not start with the server.".into()),
                _ => Some("Something else decides when it starts.".into()),
            };
        }
        // An unknown state is no reason to refuse.
        let known = [OFF, ON, VM_OFF, VM_ON]
            .iter()
            .any(|some| some.contains(&state));
        (known && !self.fits.contains(&state)).then(|| format!("It is {state}."))
    }

    /// What a person is told before it runs. Nothing if there is nothing to warn about.
    pub fn warning(&self, target: &str) -> Option<String> {
        if (self.name, target) == ("setting.terminal", "off") {
            return Some(
                "Every terminal that is open in this dashboard closes now, for everyone.".into(),
            );
        }
        if !self.disruptive {
            return None;
        }
        let mut words = match self.name {
            "container.stop" | "service.stop" => {
                format!("{target} stops, and stays off until someone starts it.")
            }
            "container.restart" | "service.restart" => {
                format!("{target} stops for a moment and starts again.")
            }
            "container.pause" => format!("{target} freezes until someone lets it go on."),
            "service.disable" => {
                format!("{target} keeps running now, but does not start with the server any more.")
            }
            "pool.scrub" => {
                format!("It reads every block on {target}. The drives are busier until it ends.")
            }
            "pool.cancel" => format!("What the scrub of {target} did so far is lost."),
            "drive.sleep" => format!(
                "{target} stops spinning. The next reading takes about 10 seconds while it wakes."
            ),
            "process.kill" => {
                let (command, number) = target.rsplit_once(':').unwrap_or((target, "?"));
                format!("{command} (PID {number}) ends at once. What it had not saved is lost.")
            }
            "vm.shutdown" => format!("{target} will be asked to shut down cleanly."),
            "vm.reboot" => format!("{target} will restart."),
            "vm.kill" => {
                format!("This is like pulling the plug on {target}. Unsaved data will be lost.")
            }
            "plugin.off" => format!("{target} stops for everyone on this server. Its data stays."),
            "plugin.remove" => format!(
                "{target} goes away for everyone on this server. What people made with it stays."
            ),
            "person.refuse" => format!("{target} is signed out and cannot sign in any more."),
            "server.reboot" => {
                "Everything on this server stops and starts again. This page comes back by itself."
                    .into()
            }
            _ => "Everything on this server stops. Someone has to switch it on again.".into(),
        };
        if self.kind == Service && !self.name.ends_with("able") {
            let part = |names: &[&str]| names.iter().any(|name| target.starts_with(name));
            if part(&["docker", "containerd"]) {
                words.push_str(" The containers stop with it.");
            } else if part(&[
                "ssh",
                "NetworkManager",
                "systemd-networkd",
                "networking",
                "tailscaled",
                "wg-quick",
                "openvpn",
                "wpa_supplicant",
            ]) {
                words
                    .push_str(" If you reach this server through it, you may lose the connection.");
            }
        }
        Some(words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(name: &str, target: &str) -> Option<String> {
        find(name)?.command(target).map(|words| words.join(" "))
    }

    #[test]
    fn charts_say_what_happened() {
        for (op, target, words) in [
            ("container.restart", "films", Some("films restarted")),
            ("service.stop", "web", Some("web stopped")),
            ("service.enable", "web", None),
            ("service.disable", "web", None),
            ("server.reboot", "", Some("The server was restarted")),
            ("setting.timeout", "60", None),
        ] {
            let said = find(op).and_then(|op| op.happened(target));
            assert_eq!(said.as_deref(), words, "{op}");
        }
        let scrub = find("pool.scrub").unwrap();
        let said = scrub.happened("tank").unwrap();
        assert_eq!(scrub.done("tank"), Some(format!("{said}.")));
    }

    #[test]
    fn each_action_is_one_fixed_command() {
        for (name, target, command) in [
            ("container.restart", "films", "docker restart films"),
            ("service.stop", "a@b", "systemctl stop a@b.service"),
            (
                "timer.run",
                "backup",
                "systemctl start --no-block backup.service",
            ),
            (
                "timer.run",
                "backup.target",
                "systemctl start --no-block backup.target",
            ),
            (
                "vm.kill",
                "Windows 11",
                "virsh -c qemu:///system destroy Windows 11",
            ),
            ("server.reboot", "", "systemctl reboot"),
            ("server.shutdown", "", "systemctl poweroff"),
            (
                "process.kill",
                "4821:77",
                "/usr/local/bin/mainlib end 4821 77",
            ),
            (
                "plugin.add",
                "alex tiles,notify 0ab1 /home/alex/my plugins/notes",
                "/usr/local/bin/mainlib plugin add /home/alex/my plugins/notes --for alex --allow tiles,notify --reviewed 0ab1 --yes",
            ),
            (
                "plugin.off",
                "notes",
                "/usr/local/bin/mainlib plugin off notes",
            ),
            (
                "person.allow",
                "kim",
                "/usr/local/bin/mainlib set allow kim",
            ),
            (
                "setting.terminal",
                "off",
                "/usr/local/bin/mainlib set terminal off",
            ),
            (
                "setting.timeout",
                "30",
                "/usr/local/bin/mainlib set timeout 30",
            ),
        ] {
            assert_eq!(words(name, target).as_deref(), Some(command));
        }
        for (name, target) in [
            ("container.restart", ""),
            ("container.restart", "--all"),
            ("container.restart", "a b"),
            ("service.stop", "../x"),
            ("service.stop", "a;id"),
            ("vm.start", "7"),
            ("vm.start", "--all"),
            ("vm.start", "a\nb"),
            ("vm.start", ""),
            ("server.reboot", "now"),
            ("server.explode", ""),
            ("process.kill", "4821"),
            ("process.kill", "python3 a.py:4821"),
            ("process.kill", "-1:77"),
            ("process.kill", "4821:x"),
            ("process.kill", "4821\n:7"),
            ("plugin.add", "/home/alex/notes"),
            ("plugin.add", "alex none 0ab1 notes"),
            ("plugin.add", "alex none -x /notes"),
            ("plugin.add", "alex -x 0ab1 /notes"),
            ("plugin.add", "--yes none 0ab1 /notes"),
            ("plugin.add", "alex none 0ab1 /a\nb"),
            ("plugin.off", "--all"),
            ("person.allow", "a b"),
            ("setting.terminal", "maybe"),
            ("setting.timeout", "7"),
        ] {
            assert_eq!(words(name, target), None, "{name} {target:?}");
        }
        for op in &OPS {
            assert!(
                op.name
                    .starts_with(&format!("{:?}.", op.kind).to_lowercase())
            );
        }
    }

    #[test]
    fn a_person_is_named_as_linux_names_them() {
        let allow = find("person.allow").unwrap();
        assert!(allow.takes("ann.b"));
        // A unit may be called this, a person may not.
        for name in ["a:b", "-a", ""] {
            assert!(!allow.takes(name), "{name}");
        }
    }

    #[test]
    fn what_changes_nothing_says_why() {
        let why = |name, state, boot| find(name).unwrap().pointless("films", state, boot);
        assert_eq!(why("container.start", "stopped", ""), None);
        assert_eq!(
            why("container.start", "running", "").unwrap(),
            "It is running."
        );
        assert_eq!(
            why("container.stop", "stopped", "").unwrap(),
            "It is stopped."
        );
        assert_eq!(why("container.unpause", "paused", ""), None);
        assert!(why("container.pause", "paused", "").is_some());
        assert_eq!(why("container.stop", "something new", ""), None);
        assert_eq!(why("service.enable", "running", "disabled"), None);
        assert!(
            why("service.enable", "running", "enabled")
                .unwrap()
                .contains("already")
        );
        let off = "It does not start with the server.";
        assert_eq!(
            why("service.disable", "running", "disabled").as_deref(),
            Some(off)
        );
        assert!(
            why("service.disable", "running", "static")
                .unwrap()
                .contains("Something else")
        );
        assert_eq!(why("timer.run", "", ""), None);
        for (op, state, sense) in [
            ("vm.start", "shut off", true),
            ("vm.start", "crashed", true),
            ("vm.start", "running", false),
            ("vm.shutdown", "running", true),
            ("vm.shutdown", "shut off", false),
            ("vm.reboot", "paused", false),
            ("vm.kill", "shutting down", true),
            ("vm.kill", "shut off", false),
        ] {
            assert_eq!(why(op, state, "").is_none(), sense, "{op} {state}");
        }
        assert_eq!(why("server.reboot", "", ""), None);
    }

    #[test]
    fn the_dashboard_does_not_stop_itself() {
        let own = |name, target| find(name).unwrap().pointless(target, "running", "enabled");
        assert!(own("service.restart", "mainlib").unwrap().contains("SSH"));
        assert!(own("service.stop", "mainlib-act@1000").is_some());
        assert_eq!(own("service.stop", "mainliberty"), None);
        assert_eq!(own("service.disable", "mainlib"), None);
        assert_eq!(own("container.stop", "mainlib"), None);
        assert!(own("process.kill", "mainlib:12").is_some());
        assert!(own("process.kill", "systemd:1").unwrap().contains("hangs"));
        assert_eq!(own("process.kill", "sleep:11"), None);
    }

    #[test]
    fn a_process_is_named_by_its_command_and_number() {
        let kill = find("process.kill").unwrap();
        for (target, takes) in [
            ("python3 a.py:4821", true),
            ("nginx: worker:7", true),
            ("nginx", false),
            ("nginx:x", false),
            ("a\nb:7", false),
        ] {
            assert_eq!(kill.takes(target), takes, "{target:?}");
        }
        assert!(!kill.takes(&format!("{}:7", "x".repeat(254))));
        let words = kill.warning("python3 a.py:4821").unwrap();
        assert!(words.starts_with("python3 a.py (PID 4821) ends"));
        assert!(kill.is_grave() && !kill.in_dashboards());
    }

    #[test]
    fn people_hear_what_stops() {
        let warning = |name, target| find(name).unwrap().warning(target);
        for op in &OPS {
            assert_eq!(op.warning("x").is_some(), op.disruptive, "{}", op.name);
        }
        assert!(
            warning("service.stop", "docker")
                .unwrap()
                .contains("containers stop")
        );
        assert!(
            warning("service.restart", "sshd")
                .unwrap()
                .contains("lose the connection")
        );
        assert!(
            !warning("service.disable", "docker")
                .unwrap()
                .contains("containers")
        );
        assert!(
            !warning("container.stop", "docker")
                .unwrap()
                .contains("containers")
        );
        for (op, words) in [
            ("container.stop", "stays off"),
            ("service.stop", "stays off"),
            ("container.pause", "freezes"),
            ("service.disable", "keeps running now"),
            ("server.reboot", "comes back"),
            ("pool.scrub", "reads every block"),
            ("pool.cancel", "so far is lost"),
            ("drive.sleep", "stops spinning"),
            ("vm.shutdown", "asked to shut down cleanly"),
            ("vm.reboot", "will restart"),
            ("vm.kill", "pulling the plug"),
            ("plugin.off", "stops for everyone"),
            ("plugin.remove", "goes away for everyone"),
            ("person.refuse", "is signed out"),
        ] {
            assert!(warning(op, "x").unwrap().contains(words), "{op}");
        }
        assert!(
            warning("server.shutdown", "")
                .unwrap()
                .contains("switch it on")
        );
        assert!(find("server.shutdown").unwrap().is_grave());
        assert!(!find("service.stop").unwrap().is_grave());
        assert!(find("person.allow").unwrap().is_grave());
        let terminal = find("setting.terminal").unwrap();
        assert!(terminal.warning("off").unwrap().contains("closes now"));
        assert_eq!(terminal.warning("on"), None);
    }

    #[test]
    fn what_goes_on_after_the_command_is_told() {
        let said = |name: &str| find(name).unwrap().done("sda");
        for (name, expected) in [
            ("pool.scrub", "The scrub of sda has started."),
            ("pool.pause", "The scrub of sda waits."),
            ("pool.resume", "The scrub of sda goes on."),
            ("pool.cancel", "The scrub of sda was cancelled."),
            ("drive.short", "The test of sda has started."),
            ("drive.long", "The test of sda has started."),
            ("drive.sleep", "sda spins down."),
            ("drive.wake", "sda is awake."),
        ] {
            assert_eq!(said(name).as_deref(), Some(expected));
        }
        assert_eq!(said("container.stop"), None);
    }
}
