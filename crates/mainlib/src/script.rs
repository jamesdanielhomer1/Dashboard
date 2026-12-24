//! Runs one short script of a person, for a tile. The act process does this, so it has exactly
//! the rights of a terminal. The web service only asks for scripts that the person approved.

use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    time::Duration,
};

use nix::unistd::{User, geteuid};
use serde::{Deserialize, Serialize};

use crate::{command, defaults, sessions::random_hex};

/// What a script tile shows until someone writes their own.
pub const USUAL: &str = r##"#!/bin/sh
# KEY=VALUE lines become figures
echo "Containers up=$(docker ps -q 2>/dev/null | wc -l)"
echo "Failed services=$(systemctl --failed -q --plain | wc -l)"
echo "Free on /=$(df -h --output=avail / | tail -n 1 | tr -d ' ')"
echo "Load=$(cut -d ' ' -f 1 /proc/loadavg)"
"##;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Ran {
    /// The number it ended with. Nothing if it was ended.
    pub code: Option<i32>,
    pub text: String,
    pub errors: String,
}

/// The program in the first line, such as `/usr/bin/env` and `python3`.
fn program(text: &str) -> Vec<&str> {
    let first = text.lines().next().unwrap_or_default();
    let words: Vec<_> = first
        .strip_prefix("#!")
        .into_iter()
        .flat_map(str::split_whitespace)
        .collect();
    if words.is_empty() {
        vec!["/bin/sh"]
    } else {
        words
    }
}

fn short(text: String) -> String {
    text.chars().take(defaults::LONGEST_SCRIPT_ANSWER).collect()
}

pub fn run(text: &str) -> Result<Ran, String> {
    let file = std::env::temp_dir().join(format!("mainlib-script-{}", random_hex(16)));
    let ran = run_from(text, &file, defaults::SCRIPT_TIME);
    let _ = fs::remove_file(&file);
    ran
}

fn run_from(text: &str, file: &Path, limit: Duration) -> Result<Ran, String> {
    let failed = |error: std::io::Error| format!("{}: {error}", file.display());
    let mut out: File = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)
        .map_err(failed)?;
    out.write_all(text.as_bytes()).map_err(failed)?;
    drop(out);
    // `timeout` also ends what the script started.
    let seconds = limit.as_secs().max(1).to_string();
    let path = file.to_string_lossy();
    let mut args = vec!["--kill-after=2", &*seconds];
    args.extend(program(text));
    args.push(&path);
    let mut command = command::command("timeout", &args);
    if let Ok(Some(me)) = User::from_uid(geteuid()) {
        command
            .env("HOME", &me.dir)
            .env("USER", &me.name)
            .env("LOGNAME", &me.name);
        if me.dir.is_dir() {
            command.current_dir(&me.dir);
        }
    }
    command.env_remove("TZ");
    let ended = command::finish("the script", command, limit + Duration::from_secs(4), None)?;
    let ended = ended.ok_or("the program timeout is not on this server")?;
    if ended.code == Some(124) {
        return Err(format!("it took longer than {seconds} seconds"));
    }
    Ok(Ran {
        code: ended.code,
        text: short(ended.text),
        errors: short(ended.errors),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn a_script_runs_as_it_says() {
        let ran = run("echo \"Up=3\"; echo $HOME; echo bad >&2; exit 4").unwrap();
        assert_eq!((ran.code, &*ran.errors), (Some(4), "bad\n"));
        assert!(ran.text.starts_with("Up=3\n/"), "{}", ran.text);
        let cat = run("#!/bin/cat\nas it is").unwrap();
        assert_eq!(cat.text, "#!/bin/cat\nas it is");
        assert_eq!(
            program("#!/usr/bin/env python3\n"),
            ["/usr/bin/env", "python3"]
        );
        assert_eq!(program("echo hello"), ["/bin/sh"]);
        assert_eq!(program(""), ["/bin/sh"]);
    }

    #[test]
    fn a_script_that_hangs_is_ended_and_nothing_stays() {
        let file = temp_dir().join("script");
        let error = run_from("sleep 30 & sleep 30", &file, Duration::from_secs(1));
        assert_eq!(error.unwrap_err(), "it took longer than 1 seconds");
        assert!(
            run_from("true", &file, defaults::SCRIPT_TIME).is_err(),
            "never over a file"
        );
        let long = run("yes | head -c 200000").unwrap();
        assert_eq!(long.text.len(), defaults::LONGEST_SCRIPT_ANSWER);
    }

    #[test]
    fn the_usual_script_works() {
        let ran = run(USUAL).unwrap();
        assert_eq!(ran.code, Some(0));
        assert_eq!(
            ran.text.lines().filter(|line| line.contains('=')).count(),
            4
        );
        assert!(USUAL.chars().count() <= defaults::LONGEST_SCRIPT);
    }
}
