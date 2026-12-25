//! One program, several roles. `mainlib help` lists them.

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::Duration,
};

use axum_server::tls_rustls::RustlsConfig;
use mainlib::{
    act,
    agents::{self, Agents},
    care, cert, change,
    config::{Config, LiveConfig},
    dashboards::{self, files::Kind},
    defaults, end,
    helper::{self, HelperClient},
    hub::Hub,
    people,
    plugins::{
        install,
        live::{Places, Plugins},
    },
    runs, schemas,
    session::{self, SessionClient},
    sources,
    store::Store,
    system, tool, watch,
    web::{self, App, Ways},
};

const HELP: &str = "Dashboard for one Linux server.

  mainlib web                 run the web service (systemd starts this)
  mainlib helper              answer one request as root (systemd starts this)
  mainlib watch               look at containers and drives as root (systemd starts this)
  mainlib session             look after one person's dashboards (systemd starts this)
  mainlib act                 do things as one person (systemd starts this)
  mainlib run COMMAND...      send a command, for agents; its key is in MAINLIB_KEY.
                              With - at the end, more lines come from standard input
  mainlib mcp                 the same for agents that speak MCP
  mainlib agent list          who has a key. Also, as root: add NAME, key NAME, remove NAME
  mainlib check-config        say whether the settings file is right
  mainlib addresses           list the addresses in the settings file
  mainlib make-cert NAME...   make an HTTPS certificate for these names and addresses
  mainlib fingerprint         show the certificate's fingerprint, to compare in your browser
  mainlib schema [KIND]       print a JSON Schema for text editors; KIND is dashboard, theme,
                              settings, services or agents
  mainlib theme-schema        the same for theme files
  mainlib check-dashboard FILE...  say whether dashboard files are right
  mainlib plugin              add, change or remove plugins; it explains itself
  mainlib set                 change a setting, such as who may sign in; it explains itself
  mainlib pool VERB NAME      scrub a pool, or pause, resume or cancel that, as root
  mainlib drive VERB NAME     test a drive (short, long), or send it to sleep or wake it, as root
  mainlib version

Options, all with a default:
  --config FILE  --data DIR  --tls DIR  --socket FILE  --sessions DIR  --plugins DIR
  --watcher FILE  --services FILE  --commands FILE
For agent add:
  --user NAME  --rights look|ask|change";

struct Options {
    config: PathBuf,
    data: Option<PathBuf>,
    tls: PathBuf,
    socket: PathBuf,
    sessions: PathBuf,
    plugins: Places,
    watcher: PathBuf,
    services: PathBuf,
    commands: PathBuf,
    user: Option<String>,
    rights: Option<String>,
    rest: Vec<String>,
}

fn options(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        config: defaults::CONFIG_FILE.into(),
        data: None,
        tls: defaults::TLS_DIR.into(),
        socket: defaults::HELPER_SOCKET.into(),
        sessions: defaults::SESSION_FOLDER.into(),
        plugins: Places::default(),
        watcher: defaults::WATCH_SOCKET.into(),
        services: defaults::SERVICES_FILE.into(),
        commands: defaults::COMMAND_SOCKET.into(),
        user: None,
        rights: None,
        rest: Vec::new(),
    };
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--config" => options.config = value()?.into(),
            "--data" => options.data = Some(value()?.into()),
            "--tls" => options.tls = value()?.into(),
            "--socket" => options.socket = value()?.into(),
            "--watcher" => options.watcher = value()?.into(),
            "--services" => options.services = value()?.into(),
            "--commands" => options.commands = value()?.into(),
            "--user" => options.user = Some(value()?),
            "--rights" => options.rights = Some(value()?),
            "--sessions" => options.sessions = value()?.into(),
            "--plugins" => options.plugins = Places::under(Path::new(&value()?)),
            "-" => options.rest.push(arg),
            other if other.starts_with('-') => return Err(format!("unknown option {other}")),
            _ => options.rest.push(arg),
        }
    }
    Ok(options)
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let role = args.next().unwrap_or_default();
    if role == "set" {
        let args = args.collect::<Vec<_>>();
        return finish(change::run(Path::new(defaults::CONFIG_FILE), &args));
    }
    if role == "plugin" {
        return finish(install::run(&args.collect::<Vec<_>>()));
    }
    if role == "end" {
        return finish(end::run(&args.collect::<Vec<_>>()));
    }
    if matches!(role.as_str(), "pool" | "drive") {
        return finish(care::run(&role, &args.collect::<Vec<_>>()));
    }
    let result = options(args).and_then(|options| match role.as_str() {
        "web" => run_web(options),
        "helper" => {
            let data = options.data.unwrap_or(defaults::HELPER_DATA_DIR.into());
            helper::run(&options.config, &data)
        }
        "session" => session::run(),
        "watch" => watch::run(),
        "act" => act::run(),
        "run" => run_command(&options),
        "mcp" => tool::mcp(&options.commands, &agent_key()?),
        "agent" => agent(&options),
        "schema" => {
            let kind = options.rest.first().map_or("dashboard", |kind| kind);
            let known = schemas::KINDS.iter().find(|(name, _)| *name == kind);
            let (_, schema) = known.ok_or_else(|| {
                let names = schemas::KINDS.map(|(name, _)| name).join(", ");
                format!("{kind}: there is no such kind of file; use one of {names}")
            })?;
            println!("{:#}", schema());
            Ok(())
        }
        "theme-schema" => {
            println!("{:#}", dashboards::theme::schema());
            Ok(())
        }
        "check-dashboard" => check_dashboards(&options.rest),
        "check-config" => {
            read_config(&options.config).map(|_| println!("The settings file is right."))
        }
        "addresses" => read_config(&options.config).map(|config| {
            for address in config.listen {
                println!("{address}");
            }
        }),
        "make-cert" => cert::make(&options.tls, options.rest),
        "fingerprint" => cert::fingerprint(&options.tls).map(|print| println!("{print}")),
        "version" | "--version" => {
            println!("mainlib {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "help" | "--help" | "" => {
            println!("{HELP}");
            Ok(())
        }
        other => Err(format!("unknown command {other}; try: mainlib help")),
    });
    finish(result)
}

fn finish(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mainlib: {error}");
            ExitCode::FAILURE
        }
    }
}

fn agent_key() -> Result<String, String> {
    std::env::var("MAINLIB_KEY").map_err(|_| "put the key of the agent in MAINLIB_KEY".into())
}

/// Prints the answer as JSON. The program fails if the command did.
fn run_command(options: &Options) -> Result<(), String> {
    let mut words = options.rest.clone();
    let more = words.last().is_some_and(|word| word == "-");
    if more {
        words.pop();
    }
    if words.is_empty() {
        return Err("say what to do, for example: mainlib run help".into());
    }
    let mut text = tool::line_of(&words);
    if more {
        let body = std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?;
        text = format!("{text}\n{body}");
    }
    let answer = tool::send(&options.commands, &agent_key()?, &text, false)?;
    println!("{answer:#}");
    if answer["ok"] == true {
        return Ok(());
    }
    Err("the command was not carried out".into())
}

fn agent(options: &Options) -> Result<(), String> {
    let agents = Agents {
        file: defaults::AGENTS_FILE.into(),
        keys: defaults::AGENT_KEYS.into(),
    };
    let sudo = std::env::var("SUDO_USER").ok();
    let user = options.user.clone().or(sudo);
    let said = agents::tool(
        &agents,
        &options.rest,
        user.as_deref(),
        options.rights.as_deref(),
        |name| helper::uid_of(name).is_some(),
    )?;
    println!("{said}");
    if options.rest.first().is_some_and(|word| word == "add")
        && let Some(user) = user
        && read_config(&options.config).is_ok_and(|config| !config.allowed_users.contains(&user))
    {
        println!("\n{user} may not sign in yet. Add them to allowed_users in the settings file.");
    }
    Ok(())
}

/// The socket for the command line tool. Everyone can connect; the key decides.
fn command_socket(file: &Path) -> std::io::Result<tokio::net::UnixListener> {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::remove_file(file);
    let listener = tokio::net::UnixListener::bind(file)?;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o666))?;
    Ok(listener)
}

fn read_config(file: &Path) -> Result<Config, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    Config::parse(&text)
}

fn check_dashboards(files: &[String]) -> Result<(), String> {
    if files.is_empty() {
        return Err("say which files".into());
    }
    for file in files {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        Kind::Dashboards
            .check(&text)
            .map_err(|mistake| format!("{file}: {mistake}"))?;
        println!("{file} is right.");
    }
    Ok(())
}

fn run_web(options: Options) -> Result<(), String> {
    let data = options.data.unwrap_or(defaults::DATA_DIR.into());
    let config = Arc::new(LiveConfig::load(&options.config, &data)?);
    let tls = RustlsConfig::from_config(cert::server_config(&options.tls)?);
    let root = Path::new("/");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let mut sources = sources::all(root);
    let settings = config.clone();
    let check_images = move || settings.current().check_images;
    let (watcher, services) = (&options.watcher, &options.services);
    sources.extend(runs::all(root, watcher, services, check_images));
    runtime
        .block_on(async {
            let listen = config.current().listen.clone();
            let app = App::new(
                config,
                Store::new(&data),
                Hub::start(sources),
                Ways {
                    helper: HelperClient {
                        socket: options.socket,
                    },
                    files: SessionClient {
                        folder: options.sessions,
                    },
                    watcher: options.watcher,
                    groups_of: people::groups_of,
                },
                system::read(root),
                Plugins::load(options.plugins),
            );
            if let Ok(about) = cert::about(&options.tls) {
                let _ = app.certificate.set(about);
            }
            match command_socket(&options.commands) {
                Ok(listener) => {
                    tokio::spawn(web::serve_local(app.clone(), listener));
                }
                // Everything else works without it.
                Err(error) => eprintln!("{}: {error}", options.commands.display()),
            }
            for address in listen {
                tokio::spawn(keep_open(app.clone(), address, tls.clone()));
            }
            tokio::spawn(web::share_settings(app.clone()));
            tokio::spawn(web::end_sessions(app.clone()));
            tokio::spawn(web::keep_time(app));
            let mut stop =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .map_err(|e| e.to_string())?;
            tokio::select! {
                _ = stop.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            Ok(())
        })
        .inspect(|()| runtime.shutdown_background())
}

/// Listens on one address, and keeps trying while it cannot be opened. A VPN address, for
/// example, may only appear some time after the server starts.
async fn keep_open(app: Arc<App>, address: SocketAddr, tls: RustlsConfig) {
    eprintln!("opening https://{address}");
    loop {
        let service = web::router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
        let handle = axum_server::Handle::new();
        let opened = handle.clone();
        let watch = app.clone();
        tokio::spawn(async move {
            if opened.listening().await.is_some() {
                eprintln!("listening on https://{address}");
                let prefix = format!("{address}: ");
                let mut problems = watch.listen_problems.lock().unwrap();
                problems.retain(|p| !p.starts_with(&prefix));
            }
        });
        // Without these limits, silent connections could pile up until nobody can connect.
        let mut server = axum_server::bind_rustls(address, tls.clone())
            .first_request_timeout(defaults::IDLE_TIMEOUT);
        let mut http = server.http_builder().http1();
        http.header_read_timeout(defaults::IDLE_TIMEOUT);
        let result = server.handle(handle).serve(service).await;
        let error = result.err().map_or("closed".to_string(), |e| e.to_string());
        {
            let problem = format!("{address}: {error}");
            let mut problems = app.listen_problems.lock().unwrap();
            if !problems.contains(&problem) {
                eprintln!("{problem}; trying again every second");
                problems.push(problem);
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Options, String> {
        options(text.split_whitespace().map(str::to_string))
    }

    #[test]
    fn every_option_goes_to_its_own_place() {
        let text = "--config a --data b --tls c --socket d --sessions e --watcher f \
            --services g --commands h --user i --rights j run state -";
        let Ok(all) = read(text) else {
            panic!("refused");
        };
        let paths = [
            &all.config,
            all.data.as_ref().unwrap(),
            &all.tls,
            &all.socket,
            &all.sessions,
            &all.watcher,
            &all.services,
            &all.commands,
        ];
        let paths: Vec<_> = paths.iter().map(|path| path.to_str().unwrap()).collect();
        assert_eq!(paths, ["a", "b", "c", "d", "e", "f", "g", "h"]);
        assert_eq!(all.user.as_deref(), Some("i"));
        assert_eq!(all.rights.as_deref(), Some("j"));
        assert_eq!(all.rest, ["run", "state", "-"]);
        assert!(read("--data").is_err_and(|error| error.contains("needs a value")));
        assert!(read("--what").is_err_and(|error| error.contains("unknown option")));
    }
}
