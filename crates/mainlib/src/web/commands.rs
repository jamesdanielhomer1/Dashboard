//! Commands: short text that people type and agents send, answered in JSON. Everything goes
//! through the same functions as the buttons of the page, so a command is never a way around
//! a check. To add one, add it to `COMMANDS` and to `answer`.

pub use boards::undo_button;

mod boards;
mod look;
mod server;

use std::fmt::Write;

use rules::agents::{Level, may_change_dashboards};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
};

use super::{actions::Asker, *};

/// What a command touches. An agent may need more rights for it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Touches {
    /// Only looks.
    Nothing,
    /// Shows something to the person.
    Person,
    Dashboards,
    Server,
}

struct Command {
    /// The words after the name, as `help` shows them.
    usage: &'static str,
    about: &'static str,
    touches: Touches,
}

use Touches::{Dashboards, Nothing, Person, Server};

const fn command(usage: &'static str, about: &'static str, touches: Touches) -> Command {
    Command {
        usage,
        about,
        touches,
    }
}

#[rustfmt::skip]
const COMMANDS: [Command; 33] = [
    command("help [COMMAND]", "What can be said here", Nothing),
    command("state", "How the server is now: readings, problems, who you are", Nothing),
    command("list KIND", "All containers, services, timers, pools, drives, filesystems, processes, shares, vms, gpus, updates, or your services with launcher", Nothing),
    command("get KIND NAME", "Everything about one thing, and what can be done to it", Nothing),
    command("logs KIND NAME [lines=100]", "The last lines of a log. KIND alone can be all or kernel", Nothing),
    command("history METRIC [hours=1]", "One reading over time, up to 720 hours", Nothing),
    command("actions [KIND NAME]", "What can be done to the server, or to one thing now", Nothing),
    command("audit [lines=50]", "Who did what, newest first", Nothing),
    command("alerts", "What needs attention now, and the rules for it", Nothing),
    command("live [ADDRESS]", "Live tiles, or what one of them has now, such as the answer to a question", Nothing),
    command("requests", "What agents asked for, and what came of it", Nothing),
    command("request ID", "One of them", Nothing),
    command("tabs", "Your dashboards", Nothing),
    command("tiles DASHBOARD", "The tiles of a dashboard, with their numbers", Nothing),
    command("tile-types", "Every kind of tile and its settings", Nothing),
    command("yaml DASHBOARD", "A dashboard as text", Nothing),
    command("changes", "What agents changed on dashboards", Nothing),
    command("do ACTION [NAME] [why=\"…\"] [confirm=yes]", "Do something to the server. An agent asks a person first, so say why", Server),
    command("cancel ID", "Take back a request that still waits", Server),
    command("apply DASHBOARD", "Replace a dashboard with the YAML on the lines after", Dashboards),
    command("add-tile DASHBOARD", "Add the tile that is on the lines after, as YAML", Dashboards),
    command("remove-tile DASHBOARD NUMBER", "Remove a tile, by its number in tiles", Dashboards),
    command("new-dashboard NAME", "Make a dashboard. Its layout can follow on the lines after", Dashboards),
    command("remove-dashboard DASHBOARD", "Delete a dashboard", Dashboards),
    command("move-tab DASHBOARD PLACE", "Move a tab. 1 is the first place", Dashboards),
    command("theme [THEME]", "Use one of your themes, or the usual look without a name", Dashboards),
    command("undo ID", "Take back a change that an agent made", Dashboards),
    command("push ADDRESS [style=table] [replace=yes]", "Send an update to a live tile, as JSON on the lines after. A style makes one that is not there", Dashboards),
    command("forget ADDRESS", "Throw away what a live tile has, and its token", Dashboards),
    command("acknowledge KEY", "Mark an alert as seen, by its key in alerts. The person is told", Person),
    command("alert-rule RULE [on|off] [above=90]", "Change a rule for alerts, by its id in alerts. The person is told", Person),
    command("open NAME", "Offer to open the web page of a service, or a dashboard", Person),
    command("notify TEXT", "Show a short note to the person", Person),
];

/// What only a person can do, on the page or in a terminal.
const PERSON_ONLY: [&str; 7] = [
    "install updates, in a terminal",
    "allow or decline a request",
    "use the terminal",
    "sign in and end sessions",
    "enter a password",
    "change settings of the server, and who may use it",
    "take back a change that a person made",
];

const NOTES: [&str; 5] = [
    "Put a name or text with spaces in quotes.",
    "Commands that need YAML or JSON take it on the lines after the first one.",
    "Every answer has ok. If it is false, error says what is wrong and hint what to do.",
    "Times are milliseconds since 1970, sizes are bytes.",
    "A request does nothing until a person allows it. Ask again with: request ID",
];

fn name_of(command: &Command) -> &'static str {
    command.usage.split(' ').next().unwrap_or_default()
}

/// Who sends a command.
pub struct Caller {
    pub asker: Asker,
    /// Nothing for a person.
    pub agent: Option<crate::agents::Agent>,
}

impl Caller {
    pub fn agent(known: keys::Known, address: &str) -> Self {
        Self {
            asker: Asker {
                user: known.agent.user.clone(),
                uid: known.uid,
                address: address.into(),
                agent: Some(known.agent.name.clone()),
                alone: true,
            },
            agent: Some(known.agent),
        }
    }

    fn name(&self) -> Option<&str> {
        self.agent.as_ref().map(|agent| &*agent.name)
    }
}

/// A command, taken apart.
#[derive(Debug, Default, PartialEq)]
struct Line {
    name: String,
    words: Vec<String>,
    settings: Vec<(String, String)>,
    /// The lines after the first one.
    body: String,
}

fn wrong(words: &str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, words)
}

fn parse(text: &str) -> Result<Line, ApiError> {
    let text = text.trim_start();
    let (first, body) = text.split_once('\n').unwrap_or((text, ""));
    let mut line = Line {
        body: body.into(),
        ..Line::default()
    };
    let mut letters = first.trim().chars().peekable();
    while letters.peek().is_some() {
        let mut word = String::new();
        // Where the word had an = outside quotes.
        let mut equals = None;
        let mut quoted = false;
        while let Some(letter) = letters.next() {
            match letter {
                '"' => quoted = !quoted,
                '\\' if quoted => word.extend(letters.next()),
                ' ' | '\t' if !quoted => break,
                '=' if !quoted && equals.is_none() => {
                    equals = Some(word.len());
                    word.push('=');
                }
                other => word.push(other),
            }
        }
        if quoted {
            return Err(wrong("A quote is not closed.").hint("End the text with \"."));
        }
        while letters.next_if(|c| c.is_whitespace()).is_some() {}
        match equals {
            Some(at) if at > 0 => line
                .settings
                .push((word[..at].into(), word[at + 1..].into())),
            _ if line.name.is_empty() => line.name = word.to_lowercase(),
            _ => line.words.push(word),
        }
    }
    Ok(line)
}

impl Line {
    fn setting(&self, name: &str) -> Option<&str> {
        let mut settings = self.settings.iter().rev();
        settings.find(|(n, _)| n == name).map(|(_, value)| &**value)
    }

    fn number(&self, name: &str, usual: u64, most: u64) -> Result<u64, ApiError> {
        let Some(text) = self.setting(name) else {
            return Ok(usual);
        };
        let number = text.parse().ok().filter(|n| (1..=most).contains(n));
        number
            .ok_or_else(|| wrong(&format!("{name} must be a number from 1 to {most}.")).field(name))
    }

    /// Refuses settings and words that would otherwise be passed over in silence.
    fn check(&self, usage: &str) -> Result<(), ApiError> {
        let known = |name: &str| usage.contains(&format!("{name}="));
        let unknown = self.settings.iter().find(|(name, _)| !known(name));
        let most = usage
            .split(' ')
            .skip(1)
            .filter(|w| !w.contains('='))
            .count();
        // A note may be written without quotes.
        let words = usage.ends_with("TEXT") || self.words.len() <= most;
        let least = usage
            .split(' ')
            .skip(1)
            .filter(|w| !w.contains(['[', ']', '=']))
            .count();
        let hint = format!("Use: {usage}");
        if let Some((name, _)) = unknown {
            return Err(wrong(&format!("There is no {name}= here."))
                .field(name)
                .hint(&hint));
        }
        if !words {
            return Err(wrong("There are too many words.")
                .hint(&format!("{hint}. Put a name with spaces in quotes.")));
        }
        // `logs all` and `actions` get along with fewer; they say so themselves.
        if self.words.len() < least && !usage.starts_with("logs") {
            return Err(wrong("Something is missing.").hint(&hint));
        }
        Ok(())
    }

    fn word(&self, at: usize) -> &str {
        self.words.get(at).map_or("", |word| &**word)
    }
}

type Answer = Result<Value, ApiError>;

/// Runs one command. `look` is set for tools that promise to change nothing.
pub async fn answer(app: &Arc<App>, caller: &Caller, text: &str, look: bool) -> Answer {
    let line = parse(text)?;
    let Some(command) = COMMANDS.iter().find(|c| name_of(c) == line.name) else {
        return Err(
            ApiError::new(StatusCode::NOT_FOUND, "There is no such command.")
                .hint("Send help to see them all."),
        );
    };
    line.check(command.usage)?;
    if look && command.touches != Nothing {
        return Err(
            ApiError::new(StatusCode::FORBIDDEN, "This command changes something.")
                .hint("Send it with the tool that makes changes."),
        );
    }
    let level = caller.agent.as_ref().map(|agent| agent.rights.level());
    let enough = match (command.touches, level) {
        (Nothing, _) | (_, None) => true,
        (Dashboards | Person, Some(level)) => may_change_dashboards(level),
        (Server, Some(level)) => level != Level::Look,
    };
    if !enough {
        return Err(
            ApiError::new(StatusCode::FORBIDDEN, "This key may only look.")
                .hint("A person can change its rights in /etc/mainlib/agents.yaml."),
        );
    }
    let mut answer = match &*line.name {
        "help" => help(&line),
        "state" => look::state(app, caller),
        "list" => look::list(app, &line),
        "get" => look::get(app, caller, &line).await,
        "logs" => look::logs(app, caller, &line).await,
        "history" => look::history(app, &line).await,
        "audit" => look::audit(app, caller, &line).await,
        "actions" => server::actions(app, caller, &line).await,
        "do" => server::act(app, caller, &line).await,
        "requests" => Ok(server::requests(app, caller)),
        "request" => server::request(app, caller, line.word(0)),
        "cancel" => server::cancel(app, caller, line.word(0)),
        "open" => look::open(app, caller, line.word(0)).await,
        "notify" => look::notify(app, caller, &line),
        "alerts" => Ok(app.alerts.view(&caller.asker.user)),
        "live" => app.lives.read(&caller.asker.user, line.word(0)),
        "push" => look::push(app, caller, &line).await,
        "forget" => {
            live::forget(app, &caller.asker.user, line.word(0)).await?;
            Ok(json!({}))
        }
        "acknowledge" => look::acknowledge(app, caller, line.word(0)).await,
        "alert-rule" => look::alert_rule(app, caller, &line).await,
        _ => boards::answer(app, caller, &line).await,
    }?;
    answer["ok"] = true.into();
    Ok(answer)
}

fn help(line: &Line) -> Answer {
    let one = |command: &Command| {
        json!({ "use": command.usage, "about": command.about,
            "changes": match command.touches {
                Nothing => Value::Null,
                Person => "what the person sees".into(),
                Dashboards => "dashboards".into(),
                Server => "the server".into(),
            } })
    };
    if let Some(name) = line.words.first() {
        let found = COMMANDS.iter().find(|c| name_of(c) == name);
        let found = found.ok_or_else(|| wrong("There is no such command."))?;
        return Ok(json!({ "command": one(found) }));
    }
    let commands: Vec<_> = COMMANDS.iter().map(one).collect();
    Ok(json!({ "commands": commands, "person_only": PERSON_ONLY, "notes": NOTES }))
}

/// The same as text, for programs that show an agent what a tool can do.
pub fn help_text(changes: bool) -> String {
    let mut text = String::new();
    for command in &COMMANDS {
        if (command.touches != Nothing) == changes {
            let _ = writeln!(text, "{}: {}", command.usage, command.about);
        }
    }
    for note in NOTES {
        let _ = writeln!(text, "{note}");
    }
    text
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sent {
    text: String,
}

/// `POST /api/commands`, for a person on the page or for an agent with a key.
pub async fn send(
    State(app): State<Arc<App>>,
    connection: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(sent): Json<Sent>,
) -> Result<Json<Value>, ApiError> {
    let address = address_of(connection);
    let caller = match keys::key_of(&headers) {
        Some(key) => {
            let known = keys::agent(&app, key, &address.to_string()).await?;
            Caller::agent(known, &address.to_string())
        }
        None => {
            let (_, session) = app.session(&headers, true)?;
            Caller {
                asker: Asker::person(&session, &address),
                agent: None,
            }
        }
    };
    answer(&app, &caller, &sent.text, false).await.map(Json)
}

/// What the command line tool sends to the local socket.
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Local {
    pub key: String,
    pub text: String,
    #[serde(default)]
    pub look: bool,
}

/// Answers the command line tool. Everyone on the server can connect, and needs a key. Each
/// account has its own room and its own limit on wrong keys, so none can shut out the others.
pub async fn serve_local(app: Arc<App>, listener: UnixListener) {
    let mut rooms = HashMap::<u32, Arc<Semaphore>>::new();
    loop {
        let Ok((mut stream, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let Ok(uid) = stream.peer_cred().map(|who| who.uid()) else {
            continue;
        };
        rooms.retain(|_, room| Arc::strong_count(room) > 1);
        let room = rooms
            .entry(uid)
            .or_insert_with(|| Arc::new(Semaphore::new(defaults::COMMANDS_AT_ONCE)));
        let place = room.clone().try_acquire_owned();
        let app = app.clone();
        tokio::spawn(async move {
            let Ok(_place) = place else {
                let error = ApiError::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "Too many commands at once from this account.",
                )
                .hint("Wait until some of them ended.");
                // Closing before it was read would take the answer away too.
                let mut sent = [0; 4096];
                let _ = tokio::time::timeout(Duration::from_secs(1), stream.read(&mut sent)).await;
                let _ = stream.write_all(error.body.to_string().as_bytes()).await;
                return;
            };
            // A command may wait for an action, but not for ever.
            let limit = defaults::ACTION_TIME + defaults::SESSION_ANSWER_TIME;
            let _ = tokio::time::timeout(limit, one_local(&app, stream, uid)).await;
        });
    }
}

async fn one_local(app: &Arc<App>, mut stream: UnixStream, uid: u32) -> std::io::Result<()> {
    let mut line = String::new();
    let mut reader = BufReader::new(&mut stream).take(defaults::MAX_FILE_REQUEST as u64);
    let read = tokio::time::timeout(defaults::SESSION_ANSWER_TIME, reader.read_line(&mut line));
    read.await??;
    let answer = match serde_json::from_str::<Local>(&line) {
        Err(_) => Err(wrong("The request could not be read.")),
        Ok(sent) => match keys::agent(app, &sent.key, &format!("user {uid}")).await {
            Err(error) => Err(error),
            Ok(known) => {
                let caller = Caller::agent(known, "this server");
                answer(app, &caller, &sent.text, sent.look).await
            }
        },
    };
    let answer = answer.unwrap_or_else(|error| error.body);
    stream.write_all(answer.to_string().as_bytes()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Line {
        parse(text).ok().unwrap()
    }

    #[test]
    fn a_command_is_words_settings_and_lines() {
        let one = line("do container.restart jellyfin why=\"It leaks \\\"memory\\\"\"");
        assert_eq!(one.name, "do");
        assert_eq!(one.words, ["container.restart", "jellyfin"]);
        assert_eq!(one.setting("why"), Some("It leaks \"memory\""));
        let two = line("  Add-Tile overview  \ntype: stat\nmetric: cpu\n");
        assert_eq!(
            (&*two.name, &two.words[..]),
            ("add-tile", &["overview".to_string()][..])
        );
        assert_eq!(two.body, "type: stat\nmetric: cpu\n");
        assert_eq!(line("notify \"a = b\" c").words, ["a = b", "c"]);
        assert_eq!(line("new-dashboard \"My server\"").words, ["My server"]);
        assert_eq!(line(""), Line::default());
        assert!(parse("notify \"open").is_err());
    }

    #[test]
    fn what_does_not_belong_is_refused() {
        let check = |text: &str, usage| line(text).check(usage).is_ok();
        assert!(check("history cpu hours=3", "history METRIC [hours=1]"));
        assert!(!check("history cpu days=3", "history METRIC [hours=1]"));
        assert!(!check("history", "history METRIC [hours=1]"));
        assert!(!check("history cpu temp", "history METRIC [hours=1]"));
        assert!(check("notify many words here", "notify TEXT"));
        assert!(!check("notify", "notify TEXT"));
        assert!(check("logs all", "logs KIND NAME [lines=100]"));
        assert!(check("help", "help [COMMAND]"));
        assert_eq!(line("a n=5").number("n", 1, 9).ok(), Some(5));
        assert_eq!(line("a").number("n", 1, 9).ok(), Some(1));
        for bad in ["a n=0", "a n=10", "a n=x"] {
            assert!(line(bad).number("n", 1, 9).is_err());
        }
    }

    #[test]
    fn help_keeps_looking_apart_from_changing() {
        let look = help_text(false);
        let change = help_text(true);
        assert!(look.contains("list KIND") && !look.contains("do ACTION"));
        assert!(change.contains("do ACTION") && !change.contains("list KIND"));
    }
}
