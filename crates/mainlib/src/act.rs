//! The act process: does things as one person. It runs the actions of `actions.rs` and their
//! terminals with exactly the rights that the person has, and asks sudo for more. The root
//! helper starts it at sign-in and stops it at sign-out. Only the web service can connect.

use std::{
    io::{self, BufRead, BufReader, ErrorKind, Read, Write},
    os::{
        fd::AsFd,
        unix::{
            fs::MetadataExt,
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::Instant,
};

use nix::{
    sys::{
        socket::{setsockopt, sockopt::ReceiveTimeout},
        time::{TimeVal, TimeValLike},
    },
    unistd::{AccessFlags, Group, User, access, getegid, geteuid, getgroups},
};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{
    actions, command, defaults,
    plugins::{install, manifest::Manifest},
    script, terminal,
};

/// Everything an act process can be asked to do. The actions never take a command to run.
#[derive(Deserialize, Serialize)]
#[serde(tag = "request", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// What this person can do without asking anyone.
    Rights {},
    Do {
        op: String,
        target: String,
        /// For sudo. It goes straight there and is not kept.
        #[serde(default)]
        password: Option<String>,
        /// Whether an agent does this by itself. Then sudo must not remember that the person
        /// gave their password a moment ago.
        #[serde(default)]
        alone: bool,
    },
    /// A script for a tile, which the person approved.
    Script { script: String },
    /// What the plugin in a folder says about itself, read with the rights of the person.
    Plugin { folder: String },
    /// A terminal, until the connection closes.
    Terminal(terminal::Wanted),
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Rights {
    /// Is root, who needs nobody's permission.
    pub root: bool,
    /// May use Docker directly.
    pub docker: bool,
    /// May use libvirt directly, for virtual machines.
    #[serde(default)]
    pub vms: bool,
    /// Why sudo is no help, or nothing if it may be.
    pub no_sudo: Option<String>,
    /// Whether sudo said that there is something it would do. Often it wants a password first.
    #[serde(default)]
    pub sudo_is_sure: bool,
}

impl Rights {
    /// Whether they do for every thing of a kind, without sudo.
    pub fn are_enough(&self, kind: actions::Kind) -> bool {
        self.root
            || match kind {
                actions::Kind::Container => self.docker,
                actions::Kind::Vm => self.vms,
                _ => false,
            }
    }
}

/// Libvirt lets its members do everything, on every system that has it.
const LIBVIRT_GROUP: &str = "libvirt";

fn is_in(group: &str) -> bool {
    let Ok(Some(group)) = Group::from_name(group) else {
        return false;
    };
    getegid() == group.gid || getgroups().is_ok_and(|mine| mine.contains(&group.gid))
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    Rights(Rights),
    Ran(script::Ran),
    Plugin {
        /// Without `~`.
        folder: String,
        manifest: Box<Manifest>,
        /// See `install::mark`.
        mark: String,
    },
    Done {
        /// Whether sudo asked for the password and took it.
        #[serde(default)]
        password_was_right: bool,
    },
    NeedsPassword {},
    WrongPassword {},
    Failed {
        error: String,
    },
}

fn failed(error: impl Into<String>) -> Answer {
    Answer::Failed {
        error: error.into(),
    }
}

/// How sudo asks here, to tell its question apart from everything else it says.
const QUESTION: &str = "mainlib-asks";

type Run = dyn Fn(&str, &[&str], Option<&str>) -> Result<Option<command::Output>, String>;

fn run_program(
    program: &str,
    args: &[&str],
    input: Option<&str>,
) -> Result<Option<command::Output>, String> {
    command::run_with(program, args, defaults::ACTION_TIME, input)
}

/// Runs one command, with sudo if the rights are not enough. `run` is passed in for tests.
fn act(
    words: &[String],
    needs_sudo: bool,
    password: Option<&str>,
    alone: bool,
    run: &Run,
) -> Answer {
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    let (program, args) = if needs_sudo {
        let mut args = match password {
            Some(_) => vec!["-S", "-p", QUESTION],
            None if alone => vec!["-k", "-n"],
            None => vec!["-n"],
        };
        args.push("--");
        args.extend(&words);
        ("sudo", args)
    } else {
        (words[0], words[1..].to_vec())
    };
    let input = password.filter(|_| needs_sudo).map(|p| format!("{p}\n"));
    let output = match run(program, &args, input.as_deref()) {
        Ok(Some(output)) => output,
        Ok(None) => return failed(format!("{program} is not on this server")),
        Err(error) => return failed(error),
    };
    if output.code == Some(0) {
        return Answer::Done {
            password_was_right: password.is_some() && output.errors.contains(QUESTION),
        };
    }
    let said = output.errors.replace(QUESTION, "\n");
    let mut lines = said.lines().map(str::trim).filter(|line| !line.is_empty());
    if needs_sudo {
        // Asking again means that the first answer was wrong.
        let asked = output.errors.matches(QUESTION).count();
        // Some servers let sudo ask only once.
        let once = asked == 1 && (said.contains("incorrect") && said.contains("attempt"));
        if asked > 1 || once {
            return Answer::WrongPassword {};
        }
        // "a password is required", or "interactive authentication is required"
        let asks = |line: &str| line.starts_with("sudo") && line.ends_with("is required");
        if password.is_none() && lines.clone().any(asks) {
            return Answer::NeedsPassword {};
        }
    }
    // The last line has the reason; Docker, for example, starts with a general one.
    let why = lines
        .rfind(|line| !line.starts_with("[sudo") && *line != "] Password:")
        .unwrap_or("it failed and did not say why");
    failed(why.chars().take(400).collect::<String>())
}

/// Whether sudo is of any use to this person.
fn why_no_sudo(run: &Run) -> Option<String> {
    match run("sudo", &["-n", "-l"], None) {
        Ok(None) => Some("sudo is not on this server".into()),
        Ok(Some(output)) if output.errors.contains("may not run sudo") => {
            Some("you may not use sudo on this server".into())
        }
        // It may still want a password, or say no to one command.
        _ => None,
    }
}

/// What the person may do, looked up again after a while because groups and rules change.
struct Known {
    docker_socket: PathBuf,
    rights: Mutex<Option<(Instant, Rights)>>,
}

impl Known {
    fn rights(&self) -> Rights {
        let mut known = self.rights.lock().unwrap();
        if let Some((at, rights)) = &*known
            && at.elapsed() < defaults::RIGHTS_KEPT
        {
            return rights.clone();
        }
        let root = geteuid().is_root();
        let listed = if root {
            Ok(None)
        } else {
            run_program("sudo", &["-n", "-l"], None)
        };
        let rights = Rights {
            root,
            vms: is_in(LIBVIRT_GROUP),
            docker: access(&self.docker_socket, AccessFlags::W_OK).is_ok(),
            no_sudo: if root {
                None
            } else {
                let said = listed.clone();
                why_no_sudo(&move |_, _, _| said.clone())
            },
            sudo_is_sure: matches!(&listed, Ok(Some(output)) if output.code == Some(0)),
        };
        *known = Some((Instant::now(), rights.clone()));
        rights
    }
}

/// Whether this person may do it without sudo.
fn enough(op: &actions::Op, target: &str, rights: &Rights) -> bool {
    // Everyone may end what is their own.
    let own = || {
        let number = target.split(':').next().unwrap_or_default();
        let about = std::fs::metadata(Path::new("/proc").join(number));
        about.is_ok_and(|about| about.uid() == geteuid().as_raw())
    };
    rights.are_enough(op.kind) || op.kind == actions::Kind::Process && own()
}

fn look_at(folder: &str) -> Result<Answer, String> {
    let home = || {
        let me = User::from_uid(geteuid()).ok().flatten();
        me.map(|me| me.dir).ok_or("this user has no account")
    };
    let folder = match folder.trim().trim_end_matches('/').split_once("~/") {
        Some(("", rest)) => home()?.join(rest),
        _ => folder.trim().trim_end_matches('/').into(),
    };
    if !folder.is_absolute() {
        return Err("give the whole path of the folder, such as /home/you/plugins/notes".into());
    }
    let (manifest, text) = install::package(&folder)?;
    Ok(Answer::Plugin {
        folder: folder.to_string_lossy().into_owned(),
        manifest: Box::new(manifest),
        mark: install::mark(&text),
    })
}

fn answer(request: Request, known: &Known) -> Answer {
    match request {
        Request::Rights {} => Answer::Rights(known.rights()),
        Request::Do {
            op,
            target,
            password,
            alone,
        } => {
            let Some(op) = actions::find(&op) else {
                return failed("there is no such action");
            };
            let Some(words) = op.command(&target) else {
                return failed("this is not a name");
            };
            let rights = known.rights();
            act(
                &words,
                !enough(op, &target, &rights),
                password.as_deref(),
                alone,
                &run_program,
            )
        }
        Request::Script { script } => match script::run(&script) {
            Ok(ran) => Answer::Ran(ran),
            Err(error) => failed(error),
        },
        Request::Plugin { folder } => match look_at(&folder) {
            Ok(answer) => answer,
            Err(error) => failed(error),
        },
        Request::Terminal(_) => failed("a terminal is not a single answer"),
    }
}

/// Runs until systemd stops it or nothing happens for a while. The listening socket is
/// standard input.
pub fn run() -> Result<(), String> {
    let socket = io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(|e| e.to_string())?;
    let listener = UnixListener::from(socket);
    let idle = TimeVal::seconds(defaults::SESSION_IDLE_TIME.as_secs() as i64);
    setsockopt(&listener, ReceiveTimeout, &idle).map_err(|e| e.to_string())?;
    serve(&listener, Path::new("/run/docker.sock")).map_err(|e| e.to_string())
}

fn serve(listener: &UnixListener, docker_socket: &Path) -> io::Result<()> {
    let known = Arc::new(Known {
        docker_socket: docker_socket.into(),
        rights: Mutex::default(),
    });
    loop {
        match listener.accept() {
            // Each has its own thread: a terminal stays open, and an action can take a while.
            Ok((stream, _)) => {
                let known = known.clone();
                thread::spawn(move || handle(&stream, &known));
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                if Arc::strong_count(&known) == 1 {
                    return Ok(());
                }
            }
            Err(error) => return Err(error),
        }
    }
}

fn handle(mut stream: &UnixStream, known: &Known) {
    let _ = stream.set_read_timeout(Some(defaults::SESSION_ANSWER_TIME));
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let read = reader
        .by_ref()
        .take(defaults::MAX_REQUEST as u64)
        .read_line(&mut line);
    if read.is_err() {
        return;
    }
    // The parser's message could quote the password, so it is not passed on.
    match serde_json::from_str(&line) {
        Ok(Request::Terminal(wanted)) => terminal::serve(&wanted, reader, stream, known.rights()),
        Ok(request) => {
            let answer = serde_json::to_vec(&answer(request, known)).unwrap_or_default();
            let _ = stream.write_all(&answer);
        }
        Err(_) => {
            let answer = serde_json::to_vec(&failed("could not read the request"));
            let _ = stream.write_all(&answer.unwrap_or_default());
        }
    }
}

/// Where the act process of a person listens.
fn socket(folder: &Path, uid: u32) -> PathBuf {
    folder.join(format!("{uid}-act.sock"))
}

/// The web service's side.
pub struct ActClient {
    pub folder: PathBuf,
}

impl ActClient {
    pub async fn open(&self, uid: u32, request: &Request) -> io::Result<tokio::net::UnixStream> {
        let mut stream = tokio::net::UnixStream::connect(socket(&self.folder, uid)).await?;
        let mut line = serde_json::to_vec(request)?;
        line.push(b'\n');
        stream.write_all(&line).await?;
        Ok(stream)
    }

    pub async fn ask(&self, uid: u32, request: &Request) -> Result<Answer, String> {
        let talk = async {
            let stream = self.open(uid, request).await?;
            let mut answer = Vec::new();
            stream
                .take(defaults::MAX_ACT_ANSWER as u64)
                .read_to_end(&mut answer)
                .await?;
            Ok::<_, io::Error>(serde_json::from_slice(&answer)?)
        };
        // A little longer than the action itself may take.
        let limit = defaults::ACTION_TIME + defaults::SESSION_ANSWER_TIME;
        match tokio::time::timeout(limit, talk).await {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(error)) => Err(format!("your own process did not answer: {error}")),
            Err(_) => Err("your own process took too long".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::testing::temp_dir;

    fn words() -> Vec<String> {
        actions::find("service.restart")
            .unwrap()
            .command("web")
            .unwrap()
    }

    /// What comes of it when the program ends like this, and how it was started.
    fn acted(
        needs_sudo: bool,
        password: Option<&str>,
        alone: bool,
        code: i32,
        errors: &'static str,
    ) -> (Answer, String) {
        let started = Arc::new(Mutex::new(String::new()));
        let seen = started.clone();
        let run = move |program: &str, args: &[&str], input: Option<&str>| {
            *seen.lock().unwrap() = format!("{program} {} <{input:?}", args.join(" "));
            Ok(Some(command::Output {
                code: Some(code),
                text: String::new(),
                errors: errors.into(),
            }))
        };
        let answer = act(&words(), needs_sudo, password, alone, &run);
        (answer, started.lock().unwrap().clone())
    }

    #[test]
    fn sudo_is_only_used_when_it_is_needed() {
        let (answer, started) = acted(false, Some("secret"), false, 0, "");
        let done = |password_was_right| Answer::Done { password_was_right };
        assert_eq!(answer, done(false));
        assert_eq!(started, "systemctl restart web.service <None");
        let (_, started) = acted(true, None, false, 0, "");
        assert_eq!(started, "sudo -n -- systemctl restart web.service <None");
        let (_, started) = acted(true, None, true, 0, "");
        assert_eq!(started, "sudo -k -n -- systemctl restart web.service <None");
        let (_, started) = acted(true, Some("secret"), false, 0, "");
        assert_eq!(
            started,
            "sudo -S -p mainlib-asks -- systemctl restart web.service <Some(\"secret\\n\")"
        );
    }

    #[test]
    fn what_sudo_says_is_understood() {
        let needs = |errors| acted(true, None, false, 1, errors).0;
        assert_eq!(
            needs("sudo: a password is required\n"),
            Answer::NeedsPassword {}
        );
        let other = "sudo: interactive authentication is required";
        assert_eq!(needs(other), Answer::NeedsPassword {});
        let gave = |errors| acted(true, Some("x"), false, 1, errors).0;
        let again = "mainlib-asksSorry, try again.\nmainlib-asks\nsudo: no password was provided";
        assert_eq!(gave(again), Answer::WrongPassword {});
        let once = "mainlib-askssudo: 1 incorrect password attempt";
        assert_eq!(gave(once), Answer::WrongPassword {});
        // The sudo of newer Ubuntu versions says it in its own way.
        let again = "[sudo: mainlib-asks] Password: \nsudo: Authentication failed, try again.\n\
                     [sudo: mainlib-asks] Password: \nsudo: Authentication required but not attempted";
        assert_eq!(gave(again), Answer::WrongPassword {});
        assert_eq!(
            gave("[sudo: mainlib-asks] Password: \n"),
            failed("it failed and did not say why")
        );
        assert_eq!(
            gave("[sudo: mainlib-asks] Password: \nUnit web.service not found."),
            failed("Unit web.service not found.")
        );
        // Only a password that sudo asked for was checked.
        let checked = |errors| acted(true, Some("x"), false, 0, errors).0;
        for (errors, password_was_right) in [("mainlib-asks", true), ("", false)] {
            assert_eq!(checked(errors), Answer::Done { password_was_right });
        }
        let not = "mainlib-asksalex is not in the sudoers file.";
        assert_eq!(gave(not), failed("alex is not in the sudoers file."));
        let unit = "mainlib-asksJob failed.\nUnit web.service not found.";
        assert_eq!(gave(unit), failed("Unit web.service not found."));
        // The program itself may use the same words.
        let own = acted(false, None, false, 1, "a password is required").0;
        assert_eq!(own, failed("a password is required"));
        assert!(matches!(gave(""), Answer::Failed { error } if error.contains("did not say why")));
    }

    #[test]
    fn a_server_without_sudo_says_so() {
        let missing = |_: &str, _: &[&str], _: Option<&str>| Ok(None);
        let answer = act(&words(), true, None, false, &missing);
        assert_eq!(answer, failed("sudo is not on this server"));
        assert!(
            why_no_sudo(&missing)
                .unwrap()
                .contains("not on this server")
        );
        let slow = |_: &str, _: &[&str], _: Option<&str>| Err("sudo took too long".to_string());
        assert_eq!(
            act(&words(), true, None, false, &slow),
            failed("sudo took too long")
        );
        assert_eq!(why_no_sudo(&slow), None);
        let says = |errors: &'static str| {
            why_no_sudo(&move |_: &str, _: &[&str], _: Option<&str>| {
                Ok(Some(command::Output {
                    code: Some(1),
                    text: String::new(),
                    errors: errors.into(),
                }))
            })
        };
        assert!(says("Sorry, user sam may not run sudo on box.").is_some());
        assert_eq!(says("sudo: a password is required"), None);
    }

    #[test]
    fn docker_rights_are_for_containers_only() {
        let may = |op, root, docker| {
            let rights = Rights {
                root,
                docker,
                ..Rights::default()
            };
            enough(actions::find(op).unwrap(), "x", &rights)
        };
        assert!(may("container.stop", false, true));
        assert!(!may("container.stop", false, false));
        assert!(!may("service.stop", false, true));
        assert!(may("service.stop", true, false));
    }

    #[test]
    fn libvirt_rights_are_for_virtual_machines_only() {
        let rights = Rights {
            vms: true,
            ..Rights::default()
        };
        let may = |op| enough(actions::find(op).unwrap(), "x", &rights);
        assert!(may("vm.kill"));
        assert!(!may("container.stop") && !may("service.stop"));
        assert!(!Rights::default().are_enough(actions::Kind::Vm));
        let mine = Group::from_gid(getegid()).unwrap().unwrap();
        assert!(is_in(&mine.name));
        assert!(!is_in("there-is-no-such-group"));
    }

    #[test]
    fn a_plugin_is_read_before_it_is_added() {
        let folder = temp_dir();
        let path = folder.to_str().unwrap();
        assert!(look_at("plugins/notes").unwrap_err().contains("whole path"));
        assert!(look_at(path).unwrap_err().contains("plugin.yaml"));
        let text = "id: notes\nname: Notes\nabout: Keeps notes\nversion: 1.0.0\napi: 1\n";
        std::fs::write(folder.join("plugin.yaml"), text).unwrap();
        let Ok(Answer::Plugin {
            folder,
            manifest,
            mark,
        }) = look_at(&format!(" {path}/ "))
        else {
            panic!("it was not read");
        };
        assert_eq!((&*folder, &*manifest.name), (path, "Notes"));
        assert_eq!(mark, install::mark(text));
        let home = User::from_uid(geteuid()).unwrap().unwrap().dir;
        let error = look_at("~/there-is-no-such-plugin").unwrap_err();
        assert!(error.starts_with(home.to_str().unwrap()), "{error}");
    }

    #[test]
    fn everyone_may_end_what_is_their_own() {
        let end = actions::find("process.kill").unwrap();
        let may = |number: u32, rights| enough(end, &format!("{number}:1"), &rights);
        assert!(may(std::process::id(), Rights::default()));
        assert!(!may(u32::MAX, Rights::default()));
        // Tests may run as root, whose process this then is.
        let first = std::fs::metadata("/proc/1").unwrap().uid();
        let mine = first == geteuid().as_raw();
        assert_eq!(may(1, Rights::default()), mine);
    }

    #[tokio::test]
    async fn a_long_answer_arrives_whole() {
        use tokio::io::AsyncBufReadExt;
        let folder = temp_dir();
        let listener = tokio::net::UnixListener::bind(socket(&folder, 7)).unwrap();
        let ran = script::Ran {
            code: Some(0),
            text: "\u{1}".repeat(defaults::LONGEST_SCRIPT_ANSWER),
            errors: "\n".repeat(defaults::LONGEST_SCRIPT_ANSWER),
        };
        let answer = serde_json::to_vec(&Answer::Ran(ran.clone())).unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut asked = String::new();
            let mut lines = tokio::io::BufReader::new(&mut stream);
            lines.read_line(&mut asked).await.unwrap();
            stream.write_all(&answer).await.unwrap();
        });
        let client = ActClient { folder };
        let script = "true".into();
        let answer = client.ask(7, &Request::Script { script }).await.unwrap();
        assert!(matches!(answer, Answer::Ran(got) if got == ran));
    }

    #[test]
    fn a_real_program_is_started() {
        let output = run_program("sh", &["-c", "cat; exit 3"], Some("hi"));
        let output = output.unwrap().unwrap();
        assert_eq!((output.code, output.text.trim()), (Some(3), "hi"));
        assert!(
            run_program("there-is-no-such-one", &[], None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn rights_are_kept_for_a_while() {
        let known = Known {
            docker_socket: temp_dir(),
            rights: Mutex::default(),
        };
        let sure = Rights {
            no_sudo: Some("as it was".into()),
            ..Rights::default()
        };
        *known.rights.lock().unwrap() = Some((Instant::now(), sure.clone()));
        assert_eq!(known.rights(), sure);
        let old = Instant::now().checked_sub(defaults::RIGHTS_KEPT).unwrap();
        *known.rights.lock().unwrap() = Some((old, sure.clone()));
        assert_ne!(known.rights(), sure);
    }

    #[test]
    fn only_known_requests_are_answered() {
        let dir = temp_dir();
        let path = socket(&dir, 7);
        let listener = UnixListener::bind(&path).unwrap();
        thread::spawn(move || serve(&listener, &dir));
        let ask = |request: Value| -> Value {
            let mut stream = UnixStream::connect(&path).unwrap();
            writeln!(stream, "{request}").unwrap();
            serde_json::from_str(&io::read_to_string(stream).unwrap()).unwrap()
        };
        let rights = ask(json!({ "request": "rights" }));
        assert_eq!(rights["answer"], "rights");
        assert_eq!(rights["root"], geteuid().is_root());
        for (request, error) in [
            (
                json!({ "request": "run", "command": "id" }),
                "could not read the request",
            ),
            (
                json!({ "request": "do", "op": "id", "target": "" }),
                "there is no such action",
            ),
            (
                json!({ "request": "do", "op": "container.stop", "target": "-a" }),
                "this is not a name",
            ),
        ] {
            assert_eq!(ask(request), json!({ "answer": "failed", "error": error }));
        }
    }

    #[test]
    fn it_ends_when_nobody_needs_it() {
        let dir = temp_dir();
        let listener = UnixListener::bind(dir.join("a.sock")).unwrap();
        setsockopt(&listener, ReceiveTimeout, &TimeVal::seconds(1)).unwrap();
        assert!(serve(&listener, &dir).is_ok());
    }
}
