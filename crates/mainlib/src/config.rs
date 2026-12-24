//! The settings file. A file with a mistake is never used: the last good one stays in force,
//! and the page says which line is wrong.

use std::{
    fs, io,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
    time::SystemTime,
};

use serde::Deserialize;

use crate::defaults;

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Format number of this file.
    pub version: u32,
    /// Addresses and ports to listen on.
    pub listen: Vec<SocketAddr>,
    /// Linux users who may sign in.
    pub allowed_users: Vec<String>,
    /// Minutes without activity before a session ends.
    #[serde(default = "session_minutes")]
    pub session_timeout_minutes: u64,
    /// Other names people use to open the dashboard, such as `dash.example.com`.
    #[serde(default)]
    pub names: Vec<String>,
    /// Whether people can open a terminal.
    #[serde(default = "yes")]
    pub terminal: bool,
    /// Whether to ask Docker Hub and others now and then if there are newer images.
    #[serde(default = "yes")]
    pub check_images: bool,
}

fn yes() -> bool {
    true
}

fn session_minutes() -> u64 {
    defaults::SESSION_MINUTES
}

impl Config {
    /// Reads and checks YAML text. The error is one plain sentence, with the line if known.
    pub fn parse(text: &str) -> Result<Self, String> {
        let config: Self = from_yaml(text)?;
        config.check()?;
        Ok(config)
    }

    fn check(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("version: {} is not known; use 1", self.version));
        }
        if self.listen.is_empty() {
            return Err("listen: add at least one address, such as 127.0.0.1:8443".into());
        }
        // The web service has no special rights, and Linux keeps lower ports for programs that do.
        if let Some(low) = self.listen.iter().find(|a| a.port() < 1024) {
            return Err(format!("listen: {low} needs a port of 1024 or higher"));
        }
        for (i, one) in self.listen.iter().enumerate() {
            if let Some(other) = self.listen[i + 1..].iter().find(|o| overlap(one, o)) {
                return Err(format!(
                    "listen: {one} and {other} cover the same address; keep one of them"
                ));
            }
        }
        if self.allowed_users.is_empty() {
            return Err("allowed_users: add at least one Linux user".into());
        }
        if let Some(bad) = self.allowed_users.iter().find(|n| !rules::is_user_name(n)) {
            return Err(format!("allowed_users: {bad:?} is not a Linux user name"));
        }
        if !defaults::SESSION_MINUTES_CHOICES.contains(&self.session_timeout_minutes) {
            return Err(format!(
                "session_timeout_minutes: {} is not a choice; use 5, 15, 30 or 60",
                self.session_timeout_minutes
            ));
        }
        Ok(())
    }
}

/// Reads YAML text. The error is one plain sentence, with the line if known.
pub fn from_yaml<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_saphyr::from_str(text).map_err(|error| {
        let error = error.without_snippet();
        let message = error.to_string();
        let message = message.lines().next().unwrap_or_default();
        match error.location() {
            Some(at) if !message.contains("line ") => format!("Line {}: {message}", at.line()),
            _ => message.to_string(),
        }
    })
}

/// Whether Linux refuses to open both. `0.0.0.0` is every IPv4 address, `[::]` every address.
fn overlap(a: &SocketAddr, b: &SocketAddr) -> bool {
    let covers =
        |a: IpAddr, b: IpAddr| a == b || a.is_unspecified() && (a.is_ipv6() || b.is_ipv4());
    a.port() == b.port() && (covers(a.ip(), b.ip()) || covers(b.ip(), a.ip()))
}

/// The settings in use, kept up to date with the file.
pub struct LiveConfig {
    file: PathBuf,
    last_good_file: PathBuf,
    state: RwLock<State>,
}

struct State {
    config: Arc<Config>,
    problem: Option<String>,
    seen: Stamp,
}

pub type Stamp = Option<(SystemTime, u64)>;

pub fn stamp(file: &Path) -> Stamp {
    let meta = fs::metadata(file).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn read(file: &Path) -> Result<(String, Config), String> {
    let text = fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let config = Config::parse(&text)?;
    Ok((text, config))
}

/// Writes beside the target and renames, so a crash never leaves half a file.
pub fn save(file: &Path, text: &str) -> io::Result<()> {
    if fs::read_to_string(file).is_ok_and(|old| old == text) {
        return Ok(());
    }
    let new = file.with_extension("new");
    fs::write(&new, text)?;
    fs::rename(new, file)
}

impl LiveConfig {
    /// Loads the file, or the last good copy kept in `data_dir`. With neither, it refuses.
    pub fn load(file: &Path, data_dir: &Path) -> Result<Self, String> {
        let last_good_file = data_dir.join("config.last-good.yaml");
        let seen = stamp(file);
        let (config, problem) = match read(file) {
            Ok((text, config)) => {
                if let Err(error) = save(&last_good_file, &text) {
                    eprintln!("could not keep a copy of the settings: {error}");
                }
                (config, None)
            }
            Err(problem) => match read(&last_good_file) {
                Ok((_, config)) => (config, Some(problem)),
                Err(_) => return Err(format!("no working settings file: {problem}")),
            },
        };
        Ok(Self {
            file: file.to_path_buf(),
            last_good_file,
            state: RwLock::new(State {
                config: Arc::new(config),
                problem,
                seen,
            }),
        })
    }

    pub fn current(&self) -> Arc<Config> {
        self.state.read().unwrap().config.clone()
    }

    /// What is wrong with the file, if the last good settings are in use instead.
    pub fn problem(&self) -> Option<String> {
        self.state.read().unwrap().problem.clone()
    }

    /// Reads the file again if it changed.
    pub fn refresh(&self) {
        let seen = stamp(&self.file);
        if seen == self.state.read().unwrap().seen {
            return;
        }
        let result = read(&self.file);
        let mut state = self.state.write().unwrap();
        state.seen = seen;
        match result {
            Ok((text, config)) => {
                if let Err(error) = save(&self.last_good_file, &text) {
                    eprintln!("could not keep a copy of the settings: {error}");
                }
                state.config = Arc::new(config);
                state.problem = None;
                eprintln!("settings file read again");
            }
            Err(problem) => {
                eprintln!("settings file has a mistake, keeping the last good one: {problem}");
                state.problem = Some(problem);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    const GOOD: &str = "version: 1\nlisten: ['127.0.0.1:8443']\nallowed_users: [alex]\n";

    #[test]
    fn reads_a_short_file_with_defaults() {
        let config = Config::parse(GOOD).unwrap();
        assert_eq!(config.allowed_users, ["alex"]);
        assert_eq!(config.session_timeout_minutes, 15);
        assert!(config.names.is_empty());
    }

    #[test]
    fn the_example_file_is_valid() {
        let config = Config::parse(include_str!("../../../install/config.example.yaml")).unwrap();
        assert!(config.listen.iter().all(|a| a.ip().is_loopback()));
    }

    #[test]
    fn mistakes_are_named() {
        let cases = [
            (GOOD.replace("version: 1", "version: 2"), "version"),
            (GOOD.replace("['127.0.0.1:8443']", "[]"), "listen"),
            (GOOD.replace("127.0.0.1:8443", "everywhere"), "ine 2"),
            (GOOD.replace(":8443", ":1023"), "1024"),
            (
                GOOD.replace("']", "', '0.0.0.0:8443']"),
                "127.0.0.1:8443 and 0.0.0.0:8443",
            ),
            (GOOD.replace("[alex]", "[]"), "allowed_users"),
            (GOOD.replace("[alex]", "['-rf']"), "-rf"),
            (
                format!("{GOOD}session_timeout_minutes: 7\n"),
                "5, 15, 30 or 60",
            ),
            (format!("{GOOD}alowed_users: [root]\n"), "ine 4"),
            (format!("{GOOD}allowed_users: [root]\n"), "ine 4"),
            (format!("{GOOD}names: [\n"), "ine"),
        ];
        for (text, expected) in cases {
            let error = Config::parse(&text).unwrap_err();
            assert!(error.contains(expected), "{error:?} lacks {expected:?}");
            assert!(!error.contains('\n'), "{error:?}");
        }
    }

    #[test]
    fn addresses_that_cannot_both_open_are_found() {
        let overlaps = |a: &str, b: &str| {
            let (a, b) = (a.parse().unwrap(), b.parse().unwrap());
            assert_eq!(overlap(&a, &b), overlap(&b, &a));
            overlap(&a, &b)
        };
        assert!(overlaps("0.0.0.0:8443", "192.0.2.1:8443"));
        assert!(overlaps("[::]:8443", "192.0.2.1:8443"));
        assert!(overlaps("[::]:8443", "[2001:db8::1]:8443"));
        assert!(overlaps("192.0.2.1:8443", "192.0.2.1:8443"));
        assert!(!overlaps("0.0.0.0:8443", "[2001:db8::1]:8443"));
        assert!(!overlaps("0.0.0.0:8443", "192.0.2.1:8444"));
        assert!(!overlaps("127.0.0.1:8443", "192.0.2.1:8443"));
        let port = |port| Config::parse(&GOOD.replace("8443", port)).is_ok();
        assert!(port("1024"));
        assert!(!port("0"));
    }

    #[test]
    fn a_mistake_keeps_the_last_good_settings_even_after_a_restart() {
        let dir = temp_dir();
        let file = dir.join("config.yaml");
        fs::write(&file, GOOD).unwrap();
        let live = LiveConfig::load(&file, &dir).unwrap();
        assert_eq!(live.problem(), None);

        fs::write(&file, format!("{GOOD}oops: 1\n")).unwrap();
        live.refresh();
        assert_eq!(live.current().allowed_users, ["alex"]);
        assert!(live.problem().unwrap().contains("ine 4"));

        let restarted = LiveConfig::load(&file, &dir).unwrap();
        assert_eq!(restarted.current().allowed_users, ["alex"]);
        assert!(restarted.problem().is_some());

        fs::write(&file, GOOD.replace("alex", "samantha")).unwrap();
        live.refresh();
        assert_eq!(live.current().allowed_users, ["samantha"]);
        assert_eq!(live.problem(), None);
    }

    #[test]
    fn refuses_to_start_without_any_working_settings() {
        let dir = temp_dir();
        assert!(LiveConfig::load(&dir.join("missing.yaml"), &dir).is_err());
        fs::write(dir.join("config.yaml"), "allowed_users: [root]").unwrap();
        assert!(LiveConfig::load(&dir.join("config.yaml"), &dir).is_err());
    }

    #[test]
    fn the_line_of_a_mistake_is_named_once() {
        for text in [
            GOOD.replace("127.0.0.1:8443", "everywhere"),
            format!("{GOOD}alowed_users: [root]\n"),
            format!("{GOOD}names: [\n"),
        ] {
            let error = Config::parse(&text).unwrap_err().to_lowercase();
            assert_eq!(error.matches("line ").count(), 1, "{error}");
        }
    }

    #[test]
    fn a_line_is_named_once() {
        for text in [
            "version: 1\nnope: 2\n",
            "version: 1\nlisten: [\n",
            "version: x\n",
        ] {
            let error = Config::parse(text).unwrap_err();
            let named = error.to_lowercase().matches("line ").count();
            assert_eq!(named, 1, "{error}");
        }
    }
}
