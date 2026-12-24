//! `mainlib-workflow` with nothing after it is the plugin, started by systemd as one person.
//! The other two are for people and agents who edit the files by hand.

use std::{path::PathBuf, process::ExitCode, sync::Arc, thread, time::Duration};

use mainlib_workflow::{
    engine::Engine,
    files::Files,
    requests::Plugin,
    steps::Server,
    store::Store,
    workflow::{parse, schema},
};
use plugin_kit::Events;

/// How often time limits and schedules are looked at.
const TICK: Duration = Duration::from_secs(5);
/// How often alerts look at what they watch.
const WATCH: Duration = Duration::from_secs(10);
const CLEAN: Duration = Duration::from_secs(6 * 60 * 60);

const USAGE: &str = "\
mainlib-workflow check FILE   say whether a workflow file is right
mainlib-workflow schema       print what a workflow file may contain
Without anything, it is the program of the Workflow plugin, which the dashboard starts.";

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let done = match words[..] {
        [] => run(),
        ["check", file] => check(file),
        ["schema"] => {
            println!("{:#}", schema());
            Ok(())
        }
        _ => Err(USAGE.into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn check(file: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|error| format!("{file}: {error}"))?;
    let workflow = parse(&text).map_err(|mistake| format!("{file}: {mistake}"))?;
    println!("{file} is right. Cards: {}", workflow.cards.len());
    Ok(())
}

fn run() -> Result<(), String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let home = PathBuf::from(home);
    let events = Arc::new(Events::default());
    let tell = events.clone();
    let store = Store::open(&home.join(".local/state/mainlib/workflow.db"))?;
    let tell = Box::new(move |kind: &str, data| tell.push(kind, data));
    let engine = Engine::new(store, Arc::new(Server::new(&home)), tell)?;
    repeat(&engine, TICK, |engine| engine.tick());
    repeat(&engine, WATCH, |engine| engine.watch());
    repeat(&engine, CLEAN, |engine| engine.delete_old().map(drop));
    plugin_kit::run(Arc::new(Plugin::new(Files::new(&home), engine, events)))
}

/// Does something again and again, each on its own thread so that a slow one delays no other.
fn repeat(engine: &Arc<Engine>, every: Duration, what: fn(&Arc<Engine>) -> Result<(), String>) {
    let engine = engine.clone();
    thread::spawn(move || {
        loop {
            if let Err(error) = what(&engine) {
                eprintln!("{error}");
            }
            thread::sleep(every);
        }
    });
}
