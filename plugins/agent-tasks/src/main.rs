//! The program of the Agents plugin. The dashboard starts one for each person who may use it,
//! as that person. AGENTS.md in this folder says where things are.

mod api;
mod claude;
mod commands;
mod files;
mod git;
mod local;
mod office;
mod record;
mod run;
mod settings;
mod step;
mod stream;
#[cfg(test)]
mod testing;
mod tools;
#[cfg(test)]
mod whole_tests;

use std::{env, process::ExitCode, sync::Arc};

const HELP: &str = "The program of the dashboard's Agents plugin.

  mainlib-agents        answers the dashboard (systemd starts this)
  mainlib-agents step   runs one AI step: JSON in on standard input, one line of JSON out
  mainlib-agents mcp    the tools an agent reports with (Claude's program starts this)";

fn main() -> ExitCode {
    let result = match env::args().nth(1).as_deref() {
        None => serve(),
        Some("mcp") => {
            tools::serve();
            Ok(())
        }
        Some("step") => step::command(),
        Some(_) => {
            println!("{HELP}");
            Ok(())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<(), String> {
    let files = files::Files::of_this_person()?;
    let path = claude::persons_path(&files.home);
    let office = office::Office::open(files, path, run::own_program()?);
    office.answer_tools()?;
    office.revive();
    plugin_kit::run(Arc::new(api::Api(office)))
}
