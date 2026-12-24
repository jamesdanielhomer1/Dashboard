//! `mainlib set …`: changing the settings file with one short command, for a person at the server
//! and for the buttons on the page, which run it with sudo. Comments in the file stay.

use std::{
    fs::{self, File},
    io,
    os::unix::fs::{MetadataExt, PermissionsExt, chown},
    path::Path,
};

use nix::fcntl::{Flock, FlockArg};
use yaml_edit::Document;

use crate::{config::Config, helper::uid_of};

const HELP: &str = "Settings of the dashboard. Run these with sudo.

  mainlib set allow NAME        let a Linux user sign in
  mainlib set refuse NAME       sign them out and let them in no more
  mainlib set terminal on|off   whether people can open a terminal
  mainlib set timeout MINUTES   sign out after 5, 15, 30 or 60 minutes without use";

const ODD: &str = "the settings file is written in a way that only you can change; edit it by hand";

/// The text of the file after one change. `me` is who asks, and `exists` knows Linux users.
fn changed(
    text: &str,
    args: &[&str],
    me: Option<&str>,
    exists: impl Fn(&str) -> bool,
) -> Result<String, String> {
    let mut wanted = Config::parse(text)?;
    let document: Document = text.parse().map_err(|_| ODD)?;
    let whole = document.as_mapping().ok_or(ODD)?;
    match *args {
        ["allow", name] => {
            if !exists(name) {
                return Err(format!("there is no Linux user called {name}"));
            }
            if wanted.allowed_users.iter().any(|one| one == name) {
                return Ok(text.into());
            }
            wanted.allowed_users.push(name.into());
            whole.get_sequence("allowed_users").ok_or(ODD)?.push(name);
        }
        ["refuse", name] => {
            if wanted.allowed_users.iter().all(|one| one != name) {
                return Ok(text.into());
            }
            if me == Some(name) {
                return Err("you would lock yourself out".into());
            }
            let list = whole.get_sequence("allowed_users").ok_or(ODD)?;
            // Someone can be in the list twice.
            for at in (0..wanted.allowed_users.len()).rev() {
                if wanted.allowed_users[at] == name {
                    wanted.allowed_users.remove(at);
                    list.remove(at);
                }
            }
        }
        ["terminal", choice @ ("on" | "off")] => {
            wanted.terminal = choice == "on";
            whole.set("terminal", wanted.terminal);
        }
        ["timeout", minutes] => {
            wanted.session_timeout_minutes = minutes.parse().map_err(|_| "say how many minutes")?;
            whole.set("session_timeout_minutes", wanted.session_timeout_minutes);
        }
        _ => return Err(format!("that is not a setting\n\n{HELP}")),
    }
    let made = document.to_string();
    // Whatever the library did, what is saved must say what was asked for.
    match Config::parse(&made) {
        Ok(config) if config == wanted => Ok(made),
        Ok(_) => Err(ODD.into()),
        Err(problem) => Err(problem),
    }
}

/// Writes beside the file and renames, with the same owner and rights as before.
fn replace(file: &Path, text: &str) -> io::Result<()> {
    let old = fs::metadata(file)?;
    let new = file.with_extension("new");
    let _ = fs::remove_file(&new);
    fs::write(&new, text)?;
    chown(&new, Some(old.uid()), Some(old.gid()))?;
    fs::set_permissions(&new, fs::Permissions::from_mode(old.mode() & 0o777))?;
    fs::rename(new, file)
}

pub fn run(file: &Path, args: &[String]) -> Result<(), String> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    if matches!(args[..], [] | ["help"]) {
        println!("{HELP}");
        return Ok(());
    }
    let wrong = |error: io::Error| format!("{}: {error}", file.display());
    // Two changes at the same moment take turns. The file itself is replaced, so its folder is held.
    let folder = File::open(file.parent().unwrap_or(Path::new("/"))).map_err(wrong)?;
    let _turn = Flock::lock(folder, FlockArg::LockExclusive).map_err(|(_, e)| wrong(e.into()))?;
    let text = fs::read_to_string(file).map_err(wrong)?;
    let me = std::env::var("SUDO_USER").ok();
    let made = changed(&text, &args, me.as_deref(), |name| uid_of(name).is_some())?;
    if made != text {
        replace(file, &made).map_err(wrong)?;
    }
    println!("Saved.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    const EXAMPLE: &str = include_str!("../../../install/config.example.yaml");

    fn change(text: &str, args: &[&str]) -> Result<String, String> {
        changed(text, args, Some("alex"), |name| name != "nobody")
    }

    #[test]
    fn one_setting_changes_and_the_comments_stay() {
        let more = change(EXAMPLE, &["allow", "kim"]).unwrap();
        assert_eq!(Config::parse(&more).unwrap().allowed_users, ["alex", "kim"]);
        assert_eq!(more, EXAMPLE.replace("  - alex\n", "  - alex\n  - kim\n"));
        assert_eq!(change(&more, &["allow", "kim"]).unwrap(), more);
        assert_eq!(change(&more, &["refuse", "kim"]).unwrap(), EXAMPLE);
        assert_eq!(change(EXAMPLE, &["refuse", "kim"]).unwrap(), EXAMPLE);
        let twice = EXAMPLE.replace("  - alex\n", "  - kim\n  - alex\n  - kim\n");
        assert_eq!(change(&twice, &["refuse", "kim"]).unwrap(), EXAMPLE);
        let off = change(EXAMPLE, &["terminal", "off"]).unwrap();
        assert_eq!(off, EXAMPLE.replace("terminal: true", "terminal: false"));
        assert_eq!(change(&off, &["terminal", "on"]).unwrap(), EXAMPLE);
        let long = change(EXAMPLE, &["timeout", "60"]).unwrap();
        assert_eq!(long, EXAMPLE.replace("minutes: 15", "minutes: 60"));
    }

    #[test]
    fn a_short_file_gets_what_it_lacks() {
        let short = "version: 1\nlisten: ['127.0.0.1:8443']\nallowed_users: [alex]\n";
        let config = |args: &[&str]| Config::parse(&change(short, args).unwrap()).unwrap();
        assert!(!config(&["terminal", "off"]).terminal);
        assert_eq!(config(&["timeout", "5"]).session_timeout_minutes, 5);
        assert_eq!(config(&["allow", "kim"]).allowed_users, ["alex", "kim"]);
    }

    #[test]
    fn what_would_do_harm_is_refused() {
        for (args, words) in [
            (&["refuse", "alex"][..], "lock yourself out"),
            (&["allow", "nobody"], "no Linux user"),
            (&["allow", "-rf"], "-rf"),
            (&["timeout", "7"], "5, 15, 30 or 60"),
            (&["timeout", "soon"], "how many"),
            (&["terminal", "maybe"], "not a setting"),
            (&["listen", "0.0.0.0:80"], "not a setting"),
        ] {
            let error = change(EXAMPLE, args).unwrap_err();
            assert!(error.contains(words), "{error:?} lacks {words:?}");
        }
        assert!(change("version: 2\n", &["terminal", "on"]).is_err());
    }

    #[test]
    fn changes_at_the_same_moment_take_turns() {
        let file = temp_dir().join("config.yaml");
        fs::write(&file, EXAMPLE).unwrap();
        std::thread::scope(|scope| {
            for args in [["terminal", "off"], ["timeout", "60"], ["allow", "root"]] {
                let file = &file;
                scope.spawn(move || run(file, &args.map(String::from)).unwrap());
            }
        });
        let config = Config::parse(&fs::read_to_string(&file).unwrap()).unwrap();
        assert!(!config.terminal);
        assert_eq!(config.session_timeout_minutes, 60);
        assert_eq!(config.allowed_users, ["alex", "root"]);
    }

    #[test]
    fn the_file_keeps_its_rights() {
        let file = temp_dir().join("config.yaml");
        fs::write(&file, EXAMPLE).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        run(&file, &["terminal".into(), "off".into()]).unwrap();
        assert!(
            !Config::parse(&fs::read_to_string(&file).unwrap())
                .unwrap()
                .terminal
        );
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o640);
        assert!(run(&file, &["terminal".into(), "x".into()]).is_err());
    }
}
