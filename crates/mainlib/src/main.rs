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
    cert,
    config::{Config, LiveConfig},
    dashboards::{self, files::Kind},
    defaults,
    helper::{self, HelperClient},
    hub::Hub,
    people, runs,
    session::{self, SessionClient},
    sources,
    store::Store,
    system, watch,
    web::{self, App, Ways},
};

const HELP: &str = "Dashboard for one Linux server.

  mainlib web                 run the web service (systemd starts this)
  mainlib helper              answer one request as root (systemd starts this)
  mainlib watch               look at containers and drives as root (systemd starts this)
  mainlib session             look after one person's dashboards (systemd starts this)
  mainlib check-config        say whether the settings file is right
  mainlib addresses           list the addresses in the settings file
  mainlib make-cert NAME...   make an HTTPS certificate for these names and addresses
  mainlib fingerprint         show the certificate's fingerprint, to compare in your browser
  mainlib schema              print a JSON Schema for dashboard files, for text editors
  mainlib theme-schema        the same for theme files
  mainlib check-dashboard FILE...  say whether dashboard files are right
  mainlib version

Options, all with a default:
  --config FILE  --data DIR  --tls DIR  --socket FILE  --sessions DIR
  --watcher FILE  --services FILE";

struct Options {
    config: PathBuf,
    data: Option<PathBuf>,
    tls: PathBuf,
    socket: PathBuf,
    sessions: PathBuf,
    watcher: PathBuf,
    services: PathBuf,
    rest: Vec<String>,
}

fn options(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        config: defaults::CONFIG_FILE.into(),
        data: None,
        tls: defaults::TLS_DIR.into(),
        socket: defaults::HELPER_SOCKET.into(),
        sessions: defaults::SESSION_FOLDER.into(),
        watcher: defaults::WATCH_SOCKET.into(),
        services: defaults::SERVICES_FILE.into(),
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
            "--sessions" => options.sessions = value()?.into(),
            other if other.starts_with('-') => return Err(format!("unknown option {other}")),
            _ => options.rest.push(arg),
        }
    }
    Ok(options)
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let role = args.next().unwrap_or_default();
    let result = options(args).and_then(|options| match role.as_str() {
        "web" => run_web(options),
        "helper" => {
            let data = options.data.unwrap_or(defaults::HELPER_DATA_DIR.into());
            helper::run(&options.config, &data)
        }
        "session" => session::run(),
        "watch" => watch::run(),
        "schema" => {
            println!("{:#}", dashboards::layout::schema());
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
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mainlib: {error}");
            ExitCode::FAILURE
        }
    }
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
    let config = LiveConfig::load(&options.config, &data)?;
    let tls = RustlsConfig::from_config(cert::server_config(&options.tls)?);
    let root = Path::new("/");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let mut sources = sources::all(root);
    sources.extend(runs::all(root, &options.watcher, &options.services));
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
            );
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
