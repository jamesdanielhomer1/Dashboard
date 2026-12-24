//! Where everything is kept, in the home folder of the person: plain JSON files. A chat is a
//! file with one message on each line, so that it only ever grows at its end.

use std::{
    env, fs,
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::record::{Agent, Choice, LogLine, Time};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Text,
    Thinking,
    Tool,
    /// Something that went wrong, or why it stopped.
    Problem,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Part {
    pub kind: PartKind,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Message {
    pub id: String,
    pub t: Time,
    pub from: crate::record::From,
    pub parts: Vec<Part>,
    /// The model and effort that were used, for an answer.
    pub with: Option<Choice>,
    /// Milliseconds it took.
    pub took: Time,
}

/// What the list of past chats needs to know about one.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Chat {
    pub id: String,
    /// The agent it was with, which may be gone.
    pub agent: String,
    pub title: String,
    pub folder: String,
    pub with: Choice,
    /// Claude's own name for the conversation.
    pub session: String,
    /// What that conversation has cost so far, in US dollars.
    pub spent: f64,
    pub created: Time,
    pub changed: Time,
}

#[derive(Clone)]
pub struct Files {
    pub state: PathBuf,
    pub home: PathBuf,
    /// The YAML file with a person's local models.
    pub settings: PathBuf,
}

pub fn now() -> Time {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_millis() as Time)
}

fn random(bytes: &mut [u8]) {
    let read = fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(bytes));
    read.expect("this system has no random numbers");
}

/// A short name that nothing else has.
pub fn new_id(start: char) -> String {
    let mut bytes = [0; 6];
    random(&mut bytes);
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{start}{hex}")
}

/// A name in the form that Claude's program wants for a conversation.
pub fn new_session() -> String {
    let mut b = [0; 16];
    random(&mut b);
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Writes a file only its owner can read. It is complete or it is not there.
pub fn write(file: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
    }
    let new = file.with_extension("new");
    let mut options = fs::OpenOptions::new();
    let mut out = options
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)?;
    out.write_all(text.as_bytes())?;
    fs::rename(new, file)
}

fn read<T: DeserializeOwned>(file: &Path) -> Option<T> {
    let text = fs::read_to_string(file).ok()?;
    match serde_json::from_str(&text) {
        Ok(value) => Some(value),
        Err(error) => {
            eprintln!("{} cannot be read: {error}", file.display());
            None
        }
    }
}

fn append(file: &Path, value: &impl Serialize) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    let mut out = options.append(true).create(true).mode(0o600).open(file)?;
    out.write_all(format!("{}\n", serde_json::to_string(value)?).as_bytes())
}

/// Every line that can be read. A half line, from a full disk, is left out.
fn lines<T: DeserializeOwned>(file: &Path) -> Vec<T> {
    let text = fs::read_to_string(file).unwrap_or_default();
    text.lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

impl Files {
    pub fn of_this_person() -> Result<Self, String> {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or("HOME is not set")?;
        let place = |name: &str, usual: &str| {
            let set = env::var_os(name)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute());
            set.unwrap_or_else(|| home.join(usual)).join("mainlib")
        };
        Ok(Self {
            state: place("XDG_STATE_HOME", ".local/state").join("agent-tasks"),
            settings: place("XDG_CONFIG_HOME", ".config").join("agents.yaml"),
            home,
        })
    }

    pub fn socket(&self) -> PathBuf {
        self.state.join("run.sock")
    }

    pub fn folder_of(&self, agent: &str) -> PathBuf {
        self.state.join("agents").join(agent)
    }

    pub fn tree_of(&self, agent: &str) -> PathBuf {
        self.state.join("trees").join(agent)
    }

    pub fn agents(&self) -> Vec<Agent> {
        let folders = fs::read_dir(self.state.join("agents"))
            .into_iter()
            .flatten()
            .flatten();
        let agents = folders.filter_map(|f| read(&f.path().join("agent.json")));
        agents.collect()
    }

    pub fn save(&self, agent: &Agent) -> io::Result<()> {
        write(
            &self.folder_of(&agent.id).join("agent.json"),
            &serde_json::to_string(agent)?,
        )
    }

    pub fn log(&self, agent: &str, line: &LogLine) -> io::Result<()> {
        append(&self.folder_of(agent).join("log.jsonl"), line)
    }

    pub fn whole_log(&self, agent: &str) -> Vec<LogLine> {
        lines(&self.folder_of(agent).join("log.jsonl"))
    }

    pub fn forget(&self, agent: &str) -> io::Result<()> {
        fs::remove_dir_all(self.folder_of(agent))
    }

    fn chat_file(&self, id: &str, kind: &str) -> PathBuf {
        self.state.join("chats").join(format!("{id}.{kind}"))
    }

    pub fn save_chat(&self, chat: &Chat) -> io::Result<()> {
        write(
            &self.chat_file(&chat.id, "json"),
            &serde_json::to_string(chat)?,
        )
    }

    pub fn chat(&self, id: &str) -> Option<Chat> {
        is_id(id).then(|| read(&self.chat_file(id, "json")))?
    }

    pub fn say(&self, chat: &str, message: &Message) -> io::Result<()> {
        append(&self.chat_file(chat, "jsonl"), message)
    }

    pub fn messages(&self, chat: &str) -> Vec<Message> {
        match is_id(chat) {
            true => lines(&self.chat_file(chat, "jsonl")),
            false => Vec::new(),
        }
    }

    /// Every chat, newest first.
    pub fn chats(&self) -> Vec<Chat> {
        let files = fs::read_dir(self.state.join("chats"))
            .into_iter()
            .flatten()
            .flatten();
        let files = files
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"));
        let mut chats: Vec<Chat> = files.filter_map(|f| read(&f)).collect();
        chats.sort_by_key(|c| std::cmp::Reverse(c.changed));
        chats
    }

    /// Deletes a chat, and Claude's own copy of the conversation if no other chat uses it.
    pub fn delete_chat(&self, chat: &Chat) -> io::Result<()> {
        fs::remove_file(self.chat_file(&chat.id, "json"))?;
        let _ = fs::remove_file(self.chat_file(&chat.id, "jsonl"));
        if self.chats().iter().all(|c| c.session != chat.session)
            && let Some(file) = self.conversation(&chat.session)
        {
            let _ = fs::remove_dir_all(file.with_extension(""));
            fs::remove_file(file)?;
        }
        Ok(())
    }

    /// Claude's own file for a conversation, if it is still there.
    pub fn conversation(&self, session: &str) -> Option<PathBuf> {
        if !is_id(session) {
            return None;
        }
        let projects = fs::read_dir(self.home.join(".claude/projects"))
            .ok()?
            .flatten();
        let mut files = projects.map(|p| p.path().join(format!("{session}.jsonl")));
        files.find(|f| f.is_file())
    }

    pub fn key_file(&self) -> PathBuf {
        self.state.join("key")
    }

    /// The Anthropic API key. Only Claude's program gets it, by reading this file.
    pub fn key(&self) -> Option<String> {
        let key = fs::read_to_string(self.key_file()).ok()?;
        Some(key.trim().to_string()).filter(|k| !k.is_empty())
    }

    pub fn set_key(&self, key: &str) -> io::Result<()> {
        match key.is_empty() {
            true => fs::remove_file(self.key_file()),
            false => write(&self.key_file(), key),
        }
    }

    /// Project folders whose own rules a person allowed.
    pub fn trusted(&self) -> Vec<String> {
        read(&self.state.join("trusted.json")).unwrap_or_default()
    }

    pub fn trust(&self, folder: &str, on: bool) -> io::Result<()> {
        let mut all = self.trusted();
        all.retain(|f| f != folder);
        if on {
            all.push(folder.to_string());
        }
        write(
            &self.state.join("trusted.json"),
            &serde_json::to_string(&all)?,
        )
    }
}

#[cfg(test)]
pub mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::{record::tests::agent, testing::temp_dir};

    pub fn files() -> Files {
        let dir = temp_dir();
        Files {
            state: dir.join("state"),
            settings: dir.join("config/agents.yaml"),
            home: dir,
        }
    }

    pub fn chat(id: &str, session: &str, changed: Time) -> Chat {
        Chat {
            id: id.into(),
            agent: "a1".into(),
            title: "Fix the login".into(),
            folder: "/home/alex/app".into(),
            with: agent().with,
            session: session.into(),
            spent: 0.0,
            created: 1,
            changed,
        }
    }

    #[test]
    fn an_agent_comes_back_as_it_was_saved() {
        let files = files();
        assert!(files.agents().is_empty());
        let one = agent();
        files.save(&one).unwrap();
        fs::create_dir_all(files.folder_of("broken")).unwrap();
        fs::write(files.folder_of("broken").join("agent.json"), "{").unwrap();
        assert_eq!(files.agents(), [one]);
        files.forget("a1").unwrap();
        assert!(files.agents().is_empty());
    }

    #[test]
    fn each_agent_has_its_own_log() {
        let files = files();
        let line = |text: &str| LogLine {
            t: 5,
            level: crate::record::Level::Info,
            text: text.into(),
        };
        for id in ["a1", "a2"] {
            let id = id.to_string();
            files.save(&Agent { id, ..agent() }).unwrap();
        }
        files.log("a1", &line("one")).unwrap();
        files.log("a2", &line("other")).unwrap();
        files.log("a1", &line("two")).unwrap();
        assert_eq!(files.whole_log("a1"), [line("one"), line("two")]);
    }

    #[test]
    fn the_key_and_records_are_private() {
        let files = files();
        assert_eq!(files.key(), None);
        files.set_key("sk-one").unwrap();
        files.set_key("sk-two").unwrap();
        assert_eq!(files.key().as_deref(), Some("sk-two"));
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&files.key_file()), 0o600);
        assert_eq!(mode(&files.state), 0o700);
        files.set_key("").unwrap();
        assert_eq!(files.key(), None);
    }

    #[test]
    fn a_chat_grows_and_is_deleted_with_claudes_copy() {
        let files = files();
        let message = Message {
            id: "m1".into(),
            t: 5,
            from: crate::record::From::Person,
            parts: vec![Part {
                kind: PartKind::Text,
                text: "Hi\nthere".into(),
            }],
            with: None,
            took: 0,
        };
        for (id, session, changed) in [("c1", "s1", 5), ("c2", "s1", 9), ("c3", "s3", 7)] {
            files.save_chat(&chat(id, session, changed)).unwrap();
        }
        files.say("c1", &message).unwrap();
        append(&files.chat_file("c1", "jsonl"), &"odd").unwrap();
        files.say("c1", &message).unwrap();
        assert_eq!(files.messages("c1"), [message.clone(), message]);
        let ids = |files: &Files| {
            files
                .chats()
                .iter()
                .map(|c| c.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&files), ["c2", "c3", "c1"]);

        let own = files.home.join(".claude/projects/-app/s1.jsonl");
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(&own, "").unwrap();
        assert_eq!(files.conversation("s1"), Some(own.clone()));
        assert_eq!(files.conversation("../s1"), None);
        files.delete_chat(&chat("c1", "s1", 5)).unwrap();
        assert!(own.exists(), "another chat still uses it");
        assert!(files.messages("c1").is_empty());
        files.delete_chat(&chat("c2", "s1", 9)).unwrap();
        assert!(!own.exists());
        assert_eq!(ids(&files), ["c3"]);
        assert!(files.chat("../chats/c3").is_none() && files.chat("c3").is_some());
    }

    #[test]
    fn trust_is_kept_for_each_folder() {
        let files = files();
        files.trust("/a", true).unwrap();
        files.trust("/a", true).unwrap();
        files.trust("/b", true).unwrap();
        files.trust("/a", false).unwrap();
        assert_eq!(files.trusted(), ["/b"]);
    }

    #[test]
    fn names_are_new_each_time() {
        assert_ne!(new_id('a'), new_id('a'));
        for _ in 0..100 {
            let session = new_session();
            assert_eq!(session.len(), 36);
            assert_eq!(session.as_bytes()[14], b'4');
            assert!(b"89ab".contains(&session.as_bytes()[19]));
        }
    }
}
