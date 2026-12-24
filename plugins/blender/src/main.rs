//! The program of the Blender plugin. The dashboard starts one for each person who may use it,
//! as that person. AGENTS.md in this folder says where things are.

mod api;
mod blender;
mod commands;
mod files;
mod folder;
mod get;
mod record;
mod runner;
mod settings;
mod step;
mod studio;
#[cfg(test)]
mod testing;
mod versions;
#[cfg(test)]
mod whole_tests;
mod work;

use std::{
    env, fs,
    os::unix::{fs::PermissionsExt, net::UnixListener},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    thread,
};

use folder::{Folder, link_from_home};
use studio::Studio;

const HELP: &str = "The program of the dashboard's Blender plugin.

  mainlib-blender do \"COMMAND\" [--as NAME]   one command, answered with JSON; start with: help
  sudo mainlib-blender get [VERSION]         fetch the official Blender into /opt
  mainlib-blender step                       one render for a workflow: JSON in, JSON out

  mainlib-blender        answers the dashboard (systemd starts this)
  mainlib-blender job    runs one job, locked away (systemd starts this)";

fn main() -> ExitCode {
    let words: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let fine = |done: Result<(), String>| done.map(|()| true);
    let result = match words[..] {
        [] => fine(serve()),
        ["job"] => fine(runner::serve()),
        ["step"] => step::step(),
        ["do", text] => step::command(text, "An agent"),
        ["do", text, "--as", name] => step::command(text, name),
        ["get"] => fine(get::command(settings::TESTED)),
        ["get", version] => fine(get::command(version)),
        _ => {
            println!("{HELP}");
            Ok(true)
        }
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<(), String> {
    let files = files::Files::of_this_person()?;
    let uid = nix::unistd::getuid();
    // systemd makes the projects folder. These two are for trying the plugin without it.
    let folder = env::var_os("STATE_DIRECTORY").ok_or("start this with systemd")?;
    let folder = PathBuf::from(folder);
    let sockets = env::var_os("MAINLIB_BLENDER_JOBS").map(PathBuf::from);
    let sockets = sockets.unwrap_or(format!("/run/mainlib-plugin/blender/{uid}.job").into());
    link_from_home(&files.home, &folder);
    let folder = Folder::open(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let socket = files.socket();
    let studio = Studio::open(files, folder, sockets, Path::new("/"));
    studio.start();
    for_agents(&studio, &socket)?;
    plugin_kit::run(Arc::new(api::Api(studio)))
}

/// Answers agents and scripts of this person.
fn for_agents(studio: &Arc<Studio>, socket: &Path) -> Result<(), String> {
    let words = |e: std::io::Error| format!("{}: {e}", socket.display());
    let _ = fs::remove_file(socket);
    let listener = UnixListener::bind(socket).map_err(words)?;
    fs::set_permissions(socket, fs::Permissions::from_mode(0o600)).map_err(words)?;
    let program = Arc::new(api::ForAgents(studio.clone()));
    thread::spawn(move || {
        if let Err(error) = plugin_kit::serve(&listener, program) {
            eprintln!("agents can no longer connect: {error}");
        }
    });
    Ok(())
}
