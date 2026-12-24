//! Agent keys. `/etc/mainlib/agents.yaml` says who each agent works for and what it may do. The
//! secret itself is only shown once; a hash of it is kept in a folder that only root can
//! read, so the web service cannot sign an agent in by itself.

use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
};

use rules::agents::{Level, is_agent_name};
use serde::{Deserialize, Serialize};

use crate::{actions, config::from_yaml, sessions::random_hex};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Rights {
    Look,
    #[default]
    Ask,
    Change,
}

impl Rights {
    pub fn level(self) -> Level {
        match self {
            Self::Look => Level::Look,
            Self::Ask => Level::Ask,
            Self::Change => Level::Change,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    pub name: String,
    /// The person it works for. It uses their rights and their dashboards.
    pub user: String,
    #[serde(default)]
    pub rights: Rights,
    /// With `rights: change`, the actions that do not wait for a person.
    #[serde(default)]
    pub may: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    #[serde(default)]
    agents: Option<Vec<Agent>>,
}

pub(crate) fn parse(text: &str) -> Result<Vec<Agent>, String> {
    let file: File = from_yaml(text)?;
    if file.version != 1 {
        return Err(format!("version: {} is not known; use 1", file.version));
    }
    let agents = file.agents.unwrap_or_default();
    for (i, agent) in agents.iter().enumerate() {
        let name = &agent.name;
        if !is_agent_name(name) {
            return Err(format!(
                "name: {name:?} is not a name; use small letters, digits and dashes, at most 30"
            ));
        }
        if agents[..i].iter().any(|other| other.name == *name) {
            return Err(format!("there are two agents with the name {name}"));
        }
        if !rules::is_user_name(&agent.user) {
            return Err(format!("{name}: {:?} is not a Linux user name", agent.user));
        }
        if !agent.may.is_empty() && agent.rights != Rights::Change {
            return Err(format!("{name}: may needs rights: change"));
        }
        for action in &agent.may {
            match actions::find(action) {
                None => return Err(format!("{name}: there is no action {action:?}")),
                Some(op) if op.is_grave() => {
                    return Err(format!("{name}: a person always has to allow {action}"));
                }
                _ => {}
            }
        }
    }
    Ok(agents)
}

/// A hash is enough to check a key, because a key is a long random number.
pub fn hash(key: &str) -> String {
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, key.as_bytes());
    hash.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The agents of this server and their keys.
pub struct Agents {
    pub file: PathBuf,
    pub keys: PathBuf,
}

const HEAD: &str = "\
# Agents that may use the dashboard, each with its own key. A change takes effect within a minute.
# Add one with: sudo mainlib agent add NAME
#
#   user     the person it works for; it never gets more rights than they have
#   rights   look:   only look
#            ask:    change dashboards, and ask you before anything happens to the server
#            change: the same, but the actions under \"may\" do not wait for you
#   may      such as [container.restart, service.restart]
version: 1
agents:
";

impl Agents {
    fn key_file(&self, name: &str) -> PathBuf {
        self.keys.join(name)
    }

    fn read(&self) -> Result<String, String> {
        match fs::read_to_string(&self.file) {
            Ok(text) => Ok(text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(HEAD.into()),
            Err(error) => Err(self.wrong(&error)),
        }
    }

    fn wrong(&self, error: &dyn std::fmt::Display) -> String {
        format!("{}: {error}", self.file.display())
    }

    pub fn all(&self) -> Result<Vec<Agent>, String> {
        parse(&self.read()?).map_err(|error| self.wrong(&error))
    }

    /// The agent with this key.
    pub fn check(&self, key: &str) -> Result<Agent, String> {
        let hash = hash(key);
        let agents = self.all()?;
        let mut mine = agents.into_iter().filter(|agent| {
            fs::read_to_string(self.key_file(&agent.name)).is_ok_and(|kept| kept.trim() == hash)
        });
        mine.next().ok_or("no agent has this key".into())
    }

    /// Makes a new key, which ends the old one.
    pub fn new_key(&self, name: &str) -> Result<String, String> {
        if !self.all()?.iter().any(|agent| agent.name == name) {
            return Err(format!("there is no agent called {name}"));
        }
        let key = format!("mainlib_{}", random_hex(32));
        let write = || -> io::Result<()> {
            if !self.keys.is_dir() {
                fs::DirBuilder::new().mode(0o700).create(&self.keys)?;
            }
            let new = self.keys.join(format!(".{name}.new"));
            let _ = fs::remove_file(&new);
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&new)?;
            io::Write::write_all(&mut file, hash(&key).as_bytes())?;
            fs::rename(new, self.key_file(name))
        };
        write().map_err(|error| format!("{}: {error}", self.keys.display()))?;
        Ok(key)
    }

    /// Writes a new agent at the end of the file and gives it a key.
    pub fn add(&self, name: &str, user: &str, rights: Rights) -> Result<String, String> {
        let old = self.read()?;
        let agents = parse(&old).map_err(|error| self.wrong(&error))?;
        if agents.iter().any(|agent| agent.name == name) {
            return Err(format!(
                "there already is an agent called {name}; for a new key: mainlib agent key {name}"
            ));
        }
        let rights = match rights {
            Rights::Look => "look",
            Rights::Ask => "ask",
            Rights::Change => "change",
        };
        let entry = format!("  - name: {name}\n    user: {user}\n    rights: {rights}\n");
        let mut text = old.replace("agents: []", "agents:");
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&entry);
        let added = parse(&text).map_err(|error| {
            format!("{error}. Nothing was changed. This is what would be added:\n{entry}")
        })?;
        if added.len() != agents.len() + 1 {
            return Err(format!(
                "agents must be the last part of {}; add this there yourself:\n{entry}",
                self.file.display()
            ));
        }
        let new = self.file.with_extension("new");
        fs::write(&new, text)
            .and_then(|()| fs::rename(&new, &self.file))
            .map_err(|error| self.wrong(&error))?;
        self.new_key(name)
    }

    /// Ends the key. The entry in the file stays, with whatever else is written there.
    pub fn remove_key(&self, name: &str) -> Result<(), String> {
        if !is_agent_name(name) {
            return Err(format!("{name:?} is not a name of an agent"));
        }
        match fs::remove_file(self.key_file(name)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(format!("{name} has no key"))
            }
            other => other.map_err(|error| format!("{}: {error}", self.keys.display())),
        }
    }

    fn list(&self) -> Result<String, String> {
        let agents = self.all()?;
        if agents.is_empty() {
            return Ok("There are no agents. Add one with: sudo mainlib agent add NAME".into());
        }
        let lines = agents.iter().map(|agent| {
            let key = if self.key_file(&agent.name).exists() {
                ""
            } else {
                ", has no key"
            };
            let rights = format!("{:?}", agent.rights).to_lowercase();
            format!("{}: works for {}, {rights}{key}", agent.name, agent.user)
        });
        Ok(lines.collect::<Vec<_>>().join("\n"))
    }
}

/// `mainlib agent …`, for root in a terminal. Gives what to print.
pub fn tool(
    agents: &Agents,
    words: &[String],
    user: Option<&str>,
    rights: Option<&str>,
    is_user: impl Fn(&str) -> bool,
) -> Result<String, String> {
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    let shown = |name: &str, key: String| {
        format!(
            "The key of {name}, shown only this once:\n\n  {key}\n\n\
             The agent uses it as MAINLIB_KEY, for example:\n  \
             MAINLIB_KEY=… mainlib run state\n  \
             MAINLIB_KEY=… mainlib mcp      (for agents that speak MCP)"
        )
    };
    match words[..] {
        ["add", name] => {
            let user = user.ok_or("say who it works for: --user NAME")?;
            if !is_user(user) {
                return Err(format!("there is no Linux user called {user}"));
            }
            let rights = match rights {
                None | Some("ask") => Rights::Ask,
                Some("look") => Rights::Look,
                Some("change") => Rights::Change,
                Some(_) => return Err("--rights: use look, ask or change".into()),
            };
            Ok(shown(name, agents.add(name, user, rights)?))
        }
        ["key", name] => Ok(shown(name, agents.new_key(name)?)),
        ["remove", name] => {
            agents.remove_key(name)?;
            Ok(format!(
                "The key of {name} no longer works. Its entry is still in {}.",
                agents.file.display()
            ))
        }
        ["list"] | [] => agents.list(),
        _ => Err("use: mainlib agent list, add NAME, key NAME or remove NAME".into()),
    }
}

#[cfg(test)]
mod tests {
    use std::{os::unix::fs::PermissionsExt, path::Path};

    use super::*;
    use crate::testing::temp_dir;

    fn agents() -> Agents {
        let dir = temp_dir();
        Agents {
            file: dir.join("agents.yaml"),
            keys: dir.join("agent-keys"),
        }
    }

    #[test]
    fn a_new_agent_has_to_ask_and_only_its_key_works() {
        let agents = agents();
        assert_eq!(agents.all(), Ok(vec![]));
        let key = agents.add("helper", "alex", Rights::Ask).unwrap();
        assert!(key.len() > 60);
        let helper = agents.check(&key).unwrap();
        assert_eq!((&*helper.name, &*helper.user), ("helper", "alex"));
        assert_eq!((helper.rights, helper.may), (Rights::Ask, vec![]));
        let other = agents.add("other", "sam", Rights::Look).unwrap();
        assert_eq!(agents.check(&other).unwrap().name, "other");
        assert_eq!(agents.check(&key).unwrap().name, "helper");
        for wrong in ["", "mainlib_", &key[1..], &hash(&key)] {
            assert!(agents.check(wrong).is_err());
        }
        let kept = fs::read_to_string(agents.keys.join("helper")).unwrap();
        assert_eq!(kept, hash(&key));
        let mode = |file: &Path| fs::metadata(file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&agents.keys), 0o700);
        assert_eq!(mode(&agents.keys.join("helper")), 0o600);
        // A new key ends the old one, and without a key nothing works.
        let new = agents.new_key("helper").unwrap();
        assert!(agents.check(&key).is_err() && agents.check(&new).is_ok());
        agents.remove_key("helper").unwrap();
        assert!(agents.check(&new).is_err());
        assert!(agents.remove_key("helper").unwrap_err().contains("no key"));
        assert!(agents.remove_key("../agents.yaml").is_err());
        assert!(agents.new_key("nobody").is_err());
    }

    #[test]
    fn what_a_person_wrote_in_the_file_stays() {
        let agents = agents();
        fs::write(&agents.file, "# mine\nversion: 1\nagents: []").unwrap();
        agents.add("a", "alex", Rights::Change).unwrap();
        let text = fs::read_to_string(&agents.file).unwrap();
        assert!(text.starts_with("# mine\nversion: 1\nagents:\n  - name: a\n"));
        assert!(
            agents
                .add("a", "alex", Rights::Ask)
                .unwrap_err()
                .contains("already")
        );
        assert!(
            agents
                .add("A b", "alex", Rights::Ask)
                .unwrap_err()
                .contains("Nothing was changed")
        );
        let other = "version: 1\nagents:\n- name: a\n  user: b\n";
        fs::write(&agents.file, other).unwrap();
        assert!(agents.add("c", "alex", Rights::Ask).is_err());
        assert_eq!(fs::read_to_string(&agents.file).unwrap(), other);
    }

    #[test]
    fn mistakes_are_named() {
        let good = "version: 1\nagents:\n  - {name: a, user: b, rights: change, may: [container.restart]}\n";
        assert_eq!(parse(good).unwrap()[0].may, ["container.restart"]);
        assert_eq!(parse("version: 1\nagents:\n"), Ok(vec![]));
        for (entry, words) in [
            (
                "{name: a, user: b, may: [container.restart]}",
                "may needs rights",
            ),
            (
                "{name: a, user: b, rights: change, may: [run]}",
                "no action \"run\"",
            ),
            (
                "{name: a, user: b, rights: change, may: [server.reboot]}",
                "a person always",
            ),
            ("{name: a, user: '-b'}", "not a Linux user"),
            ("{name: a, user: b, rights: root}", "`change`"),
            ("{name: a, user: b, key: x}", "key"),
            ("{name: A, user: b}", "small letters"),
        ] {
            let error = parse(&format!("version: 1\nagents:\n  - {entry}\n")).unwrap_err();
            assert!(error.contains(words), "{error:?} lacks {words:?}");
        }
        let twice = "version: 1\nagents:\n  - {name: a, user: b}\n  - {name: a, user: c}\n";
        assert!(parse(twice).unwrap_err().contains("two agents"));
        assert!(parse("version: 2\n").unwrap_err().contains("version"));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_an_empty_one() {
        let agents = agents();
        assert_eq!(agents.all(), Ok(vec![]));
        fs::create_dir(&agents.file).unwrap();
        let error = agents.all().unwrap_err();
        assert!(error.starts_with(agents.file.to_str().unwrap()), "{error}");
        fs::create_dir_all(agents.key_file("helper")).unwrap();
        let error = agents.remove_key("helper").unwrap_err();
        assert!(!error.contains("no key"), "{error}");
    }

    #[test]
    fn the_tool_shows_a_key_once() {
        let agents = agents();
        let run = |words: &str, user, rights| {
            let words: Vec<_> = words.split_whitespace().map(str::to_string).collect();
            tool(&agents, &words, user, rights, |name| name == "alex")
        };
        assert!(run("list", None, None).unwrap().contains("no agents"));
        let said = run("add helper", Some("alex"), None).unwrap();
        assert!(said.contains("mainlib_") && said.contains("only this once"));
        assert_eq!(run("", None, None).unwrap(), "helper: works for alex, ask");
        assert!(run("key helper", None, None).unwrap().contains("mainlib_"));
        run("add eye", Some("alex"), Some("look")).unwrap();
        run("remove eye", None, None).unwrap();
        assert!(
            run("list", None, None)
                .unwrap()
                .ends_with("eye: works for alex, look, has no key")
        );
        assert!(run("add b", None, None).unwrap_err().contains("--user"));
        assert!(
            run("add b", Some("sam"), None)
                .unwrap_err()
                .contains("no Linux user")
        );
        assert!(
            run("add b", Some("alex"), Some("all"))
                .unwrap_err()
                .contains("look, ask")
        );
        assert!(run("explode", None, None).is_err());
    }
}
