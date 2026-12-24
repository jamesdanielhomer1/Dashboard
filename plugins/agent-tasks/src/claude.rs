//! Starts Claude's own command-line program: where it is, and what it is started with.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use serde_json::json;

use crate::{
    files::Files,
    local::{self, Local},
    record::Choice,
    settings::{ABOUT_THE_PAGE, SLOW_ANSWER_MS},
};

/// The name of our own tools in Claude's program.
pub const TOOLS: &str = "mcp__dashboard__";
/// How long Claude's program waits for a model to start answering, and to go on.
const SLOW_ANSWERS: [&str; 4] = [
    "API_TIMEOUT_MS",
    "CLAUDE_STREAM_FIRST_BYTE_TIMEOUT_MS",
    "CLAUDE_STREAM_IDLE_TIMEOUT_MS",
    "CLAUDE_BYTE_STREAM_IDLE_TIMEOUT_MS",
];
pub const INSTALL: &str = "https://code.claude.com/docs/en/setup";

/// The folders with programs that the person has when they sign in in a terminal. A service
/// gets a much shorter list, without the tools an agent needs for their projects.
pub fn persons_path(home: &Path) -> String {
    let shell = env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let (send, receive) = mpsc::channel();
    // Someone's profile can hang, and then the short list has to do
    thread::spawn(move || {
        let output = Command::new(shell)
            .args(["-lc", "printf '\\n%s' \"$PATH\""])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let _ = send.send(output);
    });
    let output = receive
        .recv_timeout(Duration::from_secs(5))
        .ok()
        .and_then(Result::ok);
    let text = output.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let path = text
        .as_deref()
        .and_then(|t| t.lines().last())
        .filter(|p| p.contains('/'));
    let mut path = path.map_or_else(|| env::var("PATH").unwrap_or_default(), String::from);
    let own = home.join(".local/bin");
    if !env::split_paths(&path).any(|p| p == own) {
        path = format!("{path}:{}", own.display());
    }
    path
}

pub fn find(path: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let runs = |p: &PathBuf| {
        fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    env::split_paths(path).map(|p| p.join("claude")).find(runs)
}

/// What one run is started with.
pub struct Run<'a> {
    pub with: &'a Choice,
    pub session: &'a str,
    pub resume: bool,
    /// Whether the project's own rules and tools are loaded.
    pub trusted: bool,
    /// Whether it may change files in its folder without asking.
    pub own_copy: bool,
    /// US dollars left.
    pub left: f64,
    pub tools: &'a Path,
}

fn is_local(with: &Choice) -> Option<&str> {
    with.model.strip_prefix(local::PREFIX)
}

pub fn args(run: &Run) -> Vec<String> {
    let mut args = output_args();
    let mut add = |name: &str, value: &str| args.extend([name.to_string(), value.to_string()]);
    match is_local(run.with) {
        Some(name) => add("--model", name),
        None => {
            add("--model", &run.with.model);
            add("--effort", &run.with.effort);
            add("--max-budget-usd", &format!("{:.4}", run.left));
        }
    }
    add(
        if run.resume {
            "--resume"
        } else {
            "--session-id"
        },
        run.session,
    );
    add(
        "--setting-sources",
        if run.trusted {
            "user,project,local"
        } else {
            "user"
        },
    );
    add(
        "--permission-mode",
        if run.own_copy {
            "acceptEdits"
        } else {
            "default"
        },
    );
    add("--permission-prompt-tool", &format!("{TOOLS}approve"));
    add("--mcp-config", &run.tools.to_string_lossy());
    add(
        "--allowedTools",
        &["plan", "progress", "step_done", "finish"]
            .map(|t| format!("{TOOLS}{t}"))
            .join(","),
    );
    add("--append-system-prompt", ABOUT_THE_PAGE);
    if !run.trusted {
        args.push("--strict-mcp-config".into());
    }
    args
}

pub fn output_args() -> Vec<String> {
    let args = [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
    ];
    args.map(String::from).to_vec()
}

/// What the program must not take over from this one: other accounts, and systemd's sockets.
fn stays_out(variable: &str) -> bool {
    let starts = ["CLAUDE", "ANTHROPIC", "LISTEN_"];
    starts.iter().any(|start| variable.starts_with(start))
}

/// Claude's program with a clean environment and the right account: the person's key, or
/// their own server for a local model.
pub fn command(
    program: &Path,
    path: &str,
    files: &Files,
    with: &Choice,
    locals: &[Local],
) -> Result<Command, String> {
    let mut command = Command::new(program);
    for (name, _) in env::vars_os() {
        if stays_out(&name.to_string_lossy()) {
            command.env_remove(&name);
        }
    }
    command
        .env("PATH", path)
        .env("HOME", &files.home)
        .env("DISABLE_AUTOUPDATER", "1")
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
        // A person may take their time to answer
        .env("MCP_TOOL_TIMEOUT", "3600000")
        .env("CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS", "0");
    // Claude deletes conversations after 30 days unless told otherwise
    let mut settings = json!({ "cleanupPeriodDays": 3650 });
    if let Some(name) = is_local(with) {
        let model = locals.iter().find(|m| m.name == name);
        let model =
            model.ok_or_else(|| format!("The local model {name} is no longer in the list"))?;
        command
            .env("ANTHROPIC_BASE_URL", local::address(model)?)
            .env("ANTHROPIC_AUTH_TOKEN", "local")
            .env("ANTHROPIC_DEFAULT_HAIKU_MODEL", name)
            .env("ANTHROPIC_DEFAULT_SONNET_MODEL", name)
            .env("ANTHROPIC_DEFAULT_OPUS_MODEL", name);
        // Without a graphics card, a model can take many minutes to read the instructions
        for name in SLOW_ANSWERS {
            command.env(name, SLOW_ANSWER_MS);
        }
        if !(model.think && with.thinking) {
            command.env("MAX_THINKING_TOKENS", "0");
        }
    } else {
        files
            .key()
            .ok_or("There is no Anthropic API key yet. Add one under More")?;
        // The program reads the key itself. In its environment, every command that an agent
        // runs would see it.
        let file = files.key_file().to_string_lossy().replace('\'', r"'\''");
        settings["apiKeyHelper"] = format!("cat '{file}'").into();
    }
    command.args(["--settings", &settings.to_string()]);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{files::tests::files, record::tests::agent};

    fn run(with: &Choice) -> Run<'_> {
        Run {
            with,
            session: "S",
            resume: false,
            trusted: false,
            own_copy: false,
            left: 1.5,
            tools: Path::new("/x/mcp.json"),
        }
    }

    fn has(args: &[String], name: &str, value: &str) -> bool {
        args.windows(2).any(|w| w == [name, value])
    }

    fn set(command: &Command, name: &str) -> Option<String> {
        let mut envs = command.get_envs();
        let value = envs.find(|(n, _)| *n == name)?.1?;
        Some(value.to_string_lossy().into_owned())
    }

    #[test]
    fn a_project_is_not_trusted_unless_a_person_said_so() {
        let with = agent().with;
        let first = args(&run(&with));
        assert!(has(&first, "--session-id", "S") && has(&first, "--setting-sources", "user"));
        assert!(has(&first, "--effort", "medium") && has(&first, "--max-budget-usd", "1.5000"));
        assert!(has(&first, "--permission-mode", "default"));
        assert!(first.contains(&"--strict-mcp-config".to_string()));
        let later = args(&Run {
            resume: true,
            trusted: true,
            own_copy: true,
            ..run(&with)
        });
        assert!(has(&later, "--resume", "S") && has(&later, "--permission-mode", "acceptEdits"));
        assert!(has(&later, "--setting-sources", "user,project,local"));
        assert!(!later.contains(&"--strict-mcp-config".to_string()));
    }

    #[test]
    fn a_local_model_never_gets_the_key() {
        let files = files();
        let mut with = agent().with;
        let make = |with: &Choice, locals: &[Local]| {
            command(Path::new("claude"), "/bin", &files, with, locals)
        };
        assert!(make(&with, &[]).unwrap_err().contains("API key"));
        files.set_key("sk-test").unwrap();
        let words = |command: &Command| {
            let args = command.get_args().map(|a| a.to_string_lossy().into_owned());
            args.collect::<Vec<_>>().join(" ")
        };
        let claude = make(&with, &[]).unwrap();
        assert!(words(&claude).contains("apiKeyHelper") && !words(&claude).contains("sk-test"));
        assert_eq!(set(&claude, "ANTHROPIC_API_KEY"), None);

        with.model = "local:qwen3:8b".into();
        assert!(make(&with, &[]).is_err());
        let mut model = Local {
            name: "qwen3:8b".into(),
            via: String::new(),
            url: "http://127.0.0.1:11434".into(),
            think: true,
        };
        let local = make(&with, std::slice::from_ref(&model)).unwrap();
        assert!(!words(&local).contains("apiKeyHelper"));
        assert_eq!(
            set(&local, "ANTHROPIC_BASE_URL").unwrap(),
            "http://127.0.0.1:11434"
        );
        for name in SLOW_ANSWERS {
            assert_eq!(set(&local, name).as_deref(), Some(SLOW_ANSWER_MS));
            assert_eq!(set(&claude, name), None);
        }
        assert_eq!(set(&local, "MAX_THINKING_TOKENS"), None);
        with.thinking = false;
        let quiet = make(&with, std::slice::from_ref(&model)).unwrap();
        assert_eq!(set(&quiet, "MAX_THINKING_TOKENS").as_deref(), Some("0"));
        model.url = "http://8.8.8.8".into();
        assert!(make(&with, &[model]).is_err());
        let args = args(&run(&with));
        assert!(has(&args, "--model", "qwen3:8b"));
        assert!(
            !args
                .iter()
                .any(|a| a == "--effort" || a == "--max-budget-usd")
        );
    }

    #[test]
    fn the_program_is_found_on_the_persons_path() {
        let dir = crate::testing::temp_dir();
        fs::create_dir_all(dir.join("a/claude")).unwrap();
        fs::create_dir_all(dir.join("b")).unwrap();
        fs::write(dir.join("b/claude"), "").unwrap();
        let path = format!("{0}/a:{0}/b", dir.display());
        assert_eq!(find(&path), None);
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.join("b/claude"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find(&path), Some(dir.join("b/claude")));
        assert!(persons_path(Path::new("/home/alex")).ends_with("/home/alex/.local/bin"));
    }

    #[test]
    fn other_accounts_stay_out() {
        for name in ["ANTHROPIC_API_KEY", "CLAUDE_CODE_USE_BEDROCK", "LISTEN_FDS"] {
            assert!(stays_out(name), "{name}");
        }
        assert!(!stays_out("LANG") && !stays_out("MY_CLAUDE"));
    }
}
