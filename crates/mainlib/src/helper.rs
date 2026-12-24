//! The root helper, and the web service's way to reach it. systemd starts one helper for each
//! request, with the connection as its input. It answers a short fixed list of requests,
//! checks every value itself, and exits.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::IpAddr,
    path::{Path, PathBuf},
    thread,
    time::Instant,
};

use nix::{
    sys::socket::{getsockopt, sockopt::PeerCredentials},
    unistd::{Uid, User},
};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{config::LiveConfig, defaults, pam};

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
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    SignedIn {
        user: String,
    },
    /// `reason` is for the action log, never for the person signing in.
    Refused {
        reason: String,
    },
    Kept,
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
) -> Answer {
    // A name that is not allowed never reaches PAM, so its password is never confirmed.
    if !rules::may_sign_in(allowed, user) {
        return refused("not on the allowed list");
    }
    match check() {
        // PAM may turn one name into another, so the rule applies to its answer too.
        Ok(name) if rules::may_sign_in(allowed, &name) => Answer::SignedIn { user: name },
        Ok(_) => refused("not on the allowed list"),
        Err(reason) => refused(reason),
    }
}

fn handle(request: Request, config: &LiveConfig) -> Answer {
    match request {
        Request::SignIn {
            user,
            password,
            from,
        } => {
            let started = Instant::now();
            let answer = sign_in(&config.current().allowed_users, &user, || {
                pam::check(defaults::SERVICE_NAME, &user, &password, &from.to_string())
            });
            if matches!(answer, Answer::Refused { .. }) {
                thread::sleep(defaults::REFUSAL_TIME.saturating_sub(started.elapsed()));
            }
            answer
        }
        // Loading the settings, which every request does, already kept the copy.
        Request::KeepSettings {} => match config.problem() {
            None => Answer::Kept,
            Some(problem) => refused(&problem),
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
        let answer = sign_in(&allowed(), "root", || panic!("PAM was asked"));
        assert_eq!(answer, refused("not on the allowed list"));
    }

    #[test]
    fn pam_decides_for_names_on_the_list() {
        let ok = sign_in(&allowed(), "alex", || Ok("alex".into()));
        assert_eq!(
            ok,
            Answer::SignedIn {
                user: "alex".into()
            }
        );
        let wrong = sign_in(&allowed(), "alex", || Err("wrong name or password"));
        assert_eq!(wrong, refused("wrong name or password"));
    }

    #[test]
    fn a_name_pam_changes_must_be_allowed_too() {
        let answer = sign_in(&allowed(), "alex", || Ok("root".into()));
        assert_eq!(answer, refused("not on the allowed list"));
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
