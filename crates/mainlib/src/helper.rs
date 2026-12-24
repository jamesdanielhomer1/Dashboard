//! The root helper, and the web service's way to reach it. systemd starts one helper for each
//! request, with the connection as its input. It answers a short fixed list of requests,
//! checks every value itself, and exits.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::IpAddr,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Instant,
};

use nix::{
    sys::socket::{getsockopt, sockopt::PeerCredentials},
    unistd::{Uid, User},
};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{
    agents::{Agent, Agents},
    config::LiveConfig,
    defaults, pam,
};

/// Everything the helper can be asked to do.
#[derive(Deserialize, Serialize)]
#[serde(tag = "request", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    SignIn {
        user: String,
        password: String,
        from: IpAddr,
    },
    /// Says that the settings file changed, so the helper keeps its own copy of a good one.
    /// It reads the file itself, because it never takes settings from the web service.
    KeepSettings {},
    /// Finds the agent with this key, and starts the processes of the person it works for.
    AgentIn { key: String },
    /// Ends the processes of a person who has signed out, or of everyone.
    EndSession { uid: Option<u32> },
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    SignedIn {
        user: String,
        uid: u32,
    },
    AgentIn {
        agent: Agent,
        uid: u32,
    },
    /// `reason` is for the action log, never for the person signing in.
    Refused {
        reason: String,
    },
    Kept,
    Ended,
}

fn refused(reason: &str) -> Answer {
    Answer::Refused {
        reason: reason.to_string(),
    }
}

/// Decides one sign-in. `check` is PAM, passed in so the rules around it can be tested.
fn sign_in(
    allowed: &[String],
    user: &str,
    check: impl FnOnce() -> Result<String, &'static str>,
    uid_of: impl FnOnce(&str) -> Option<u32>,
) -> Answer {
    // A name that is not allowed never reaches PAM, so its password is never confirmed.
    if !rules::may_sign_in(allowed, user) {
        return refused("not on the allowed list");
    }
    match check() {
        // PAM may turn one name into another, so the rule applies to its answer too.
        Ok(name) if rules::may_sign_in(allowed, &name) => match uid_of(&name) {
            Some(uid) => Answer::SignedIn { user: name, uid },
            None => refused("this user has no account"),
        },
        Ok(_) => refused("not on the allowed list"),
        Err(reason) => refused(reason),
    }
}

pub fn uid_of(name: &str) -> Option<u32> {
    User::from_name(name).ok()?.map(|user| user.uid.as_raw())
}

/// The same for an agent. The person it works for must still be allowed to sign in.
fn agent_in(
    allowed: &[String],
    agents: &Agents,
    key: &str,
    uid_of: impl FnOnce(&str) -> Option<u32>,
) -> Answer {
    let agent = match agents.check(key) {
        Ok(agent) => agent,
        Err(reason) => return refused(&reason),
    };
    if !rules::may_sign_in(allowed, &agent.user) {
        return refused("the person it works for is not on the allowed list");
    }
    match uid_of(&agent.user) {
        Some(uid) => Answer::AgentIn { agent, uid },
        None => refused("the person it works for has no account"),
    }
}

/// Starts or stops the units of `mainlib-session@` and `mainlib-act@`.
fn session_units(action: &str, uid: Option<u32>) -> Result<(), String> {
    let which = uid.map_or("*".to_string(), |uid| uid.to_string());
    let mut units = Vec::new();
    for part in ["session", "act"] {
        units.push(format!("mainlib-{part}@{which}.socket"));
        if action == "stop" {
            units.push(format!("mainlib-{part}@{which}.service"));
        }
    }
    let output = Command::new("systemctl")
        .arg(action)
        .args(units)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("systemctl: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
}

/// Starts the processes of someone who is in now.
fn start_for(answer: Answer) -> Answer {
    if let Answer::SignedIn { uid, .. } | Answer::AgentIn { uid, .. } = answer {
        // Without them the person can still sign in, and the page says what is missing.
        if let Err(error) = session_units("start", Some(uid)) {
            eprintln!("mainlib: the session process did not start: {error}");
        }
    }
    answer
}

fn handle(request: Request, config: &LiveConfig) -> Answer {
    match request {
        Request::SignIn {
            user,
            password,
            from,
        } => {
            let started = Instant::now();
            let check = || pam::check(defaults::SERVICE_NAME, &user, &password, &from.to_string());
            let answer = sign_in(&config.current().allowed_users, &user, check, uid_of);
            if matches!(answer, Answer::Refused { .. }) {
                thread::sleep(defaults::REFUSAL_TIME.saturating_sub(started.elapsed()));
            }
            start_for(answer)
        }
        Request::AgentIn { key } => {
            let agents = Agents {
                file: defaults::AGENTS_FILE.into(),
                keys: defaults::AGENT_KEYS.into(),
            };
            start_for(agent_in(
                &config.current().allowed_users,
                &agents,
                &key,
                uid_of,
            ))
        }
        // Loading the settings, which every request does, already kept the copy.
        Request::KeepSettings {} => match config.problem() {
            None => Answer::Kept,
            Some(problem) => refused(&problem),
        },
        Request::EndSession { uid } => match session_units("stop", uid) {
            Ok(()) => Answer::Ended,
            Err(error) => refused(&error),
        },
    }
}

/// Runs the helper for the connection on standard input.
pub fn run(config_file: &Path, data_dir: &Path) -> Result<(), String> {
    let stdin = std::io::stdin();
    let caller = getsockopt(&stdin, PeerCredentials)
        .map_err(|e| format!("standard input is not a local socket: {e}"))?;
    let caller = Uid::from_raw(caller.uid());
    let service = User::from_name(defaults::SERVICE_NAME).ok().flatten();
    if !caller.is_root() && Some(caller) != service.map(|u| u.uid) {
        return Err(format!("refused a request from user id {caller}"));
    }
    let mut line = String::new();
    BufReader::new(stdin.lock().take(defaults::MAX_REQUEST as u64))
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    // The parser's message could quote the password, so it is not passed on.
    let request = serde_json::from_str(&line).map_err(|_| "could not read the request")?;
    let config = LiveConfig::load(config_file, data_dir)?;
    let answer = serde_json::to_string(&handle(request, &config)).map_err(|e| e.to_string())?;
    let mut out = std::io::stdout();
    writeln!(out, "{answer}").map_err(|e| e.to_string())
}

/// The web service's side.
pub struct HelperClient {
    pub socket: PathBuf,
}

impl HelperClient {
    pub async fn ask(&self, request: &Request) -> Result<Answer, String> {
        let talk = async {
            let mut stream = tokio::net::UnixStream::connect(&self.socket).await?;
            let mut line = serde_json::to_vec(request)?;
            line.push(b'\n');
            stream.write_all(&line).await?;
            let mut answer = Vec::new();
            stream
                .take(defaults::MAX_REQUEST as u64)
                .read_to_end(&mut answer)
                .await?;
            Ok::<_, std::io::Error>(serde_json::from_slice(&answer)?)
        };
        match tokio::time::timeout(defaults::SIGN_IN_TIMEOUT, talk).await {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(error)) => Err(format!("the root helper did not answer: {error}")),
            Err(_) => Err("the root helper took too long".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use std::fs;

    fn allowed() -> Vec<String> {
        vec!["alex".into()]
    }

    #[test]
    fn a_name_not_on_the_list_never_reaches_pam() {
        let answer = sign_in(&allowed(), "root", || panic!("PAM was asked"), |_| Some(7));
        assert_eq!(answer, refused("not on the allowed list"));
    }

    #[test]
    fn pam_decides_for_names_on_the_list() {
        let ok = sign_in(&allowed(), "alex", || Ok("alex".into()), |_| Some(7));
        assert_eq!(
            ok,
            Answer::SignedIn {
                user: "alex".into(),
                uid: 7
            }
        );
        let wrong = sign_in(
            &allowed(),
            "alex",
            || Err("wrong name or password"),
            |_| Some(7),
        );
        assert_eq!(wrong, refused("wrong name or password"));
    }

    #[test]
    fn a_name_pam_changes_must_be_allowed_too() {
        let answer = sign_in(&allowed(), "alex", || Ok("root".into()), |_| Some(7));
        assert_eq!(answer, refused("not on the allowed list"));
    }

    #[test]
    fn someone_without_an_account_is_refused() {
        let with = |uid| sign_in(&allowed(), "alex", || Ok("alex".into()), |_| uid);
        assert_eq!(with(None), refused("this user has no account"));
        assert_eq!(uid_of("root"), Some(0));
        assert_eq!(uid_of("no-such-user-here"), None);
    }

    #[test]
    fn keeps_its_own_copy_of_good_settings_only() {
        let dir = temp_dir();
        let file = dir.join("config.yaml");
        let good = "version: 1\nlisten: ['127.0.0.1:8443']\nallowed_users: [alex]\n";
        fs::write(&file, good).unwrap();
        let ask = || {
            handle(
                Request::KeepSettings {},
                &LiveConfig::load(&file, &dir).unwrap(),
            )
        };
        assert_eq!(ask(), Answer::Kept);
        fs::write(&file, "allowed_users: [root]").unwrap();
        assert!(matches!(ask(), Answer::Refused { .. }));
        let config = LiveConfig::load(&file, &dir).unwrap().current();
        assert_eq!(config.allowed_users, ["alex"]);
    }

    #[test]
    fn unknown_requests_and_fields_are_refused() {
        for bad in [
            r#"{"request":"run","command":"id"}"#,
            r#"{"request":"keep_settings","text":"allowed_users: [root]"}"#,
            r#"{"request":"sign_in","user":"a","password":"b","from":"nowhere"}"#,
            r#"{"request":"sign_in","user":"a","password":"b","from":"::1","as":"root"}"#,
        ] {
            assert!(serde_json::from_str::<Request>(bad).is_err(), "{bad}");
        }
    }
}
