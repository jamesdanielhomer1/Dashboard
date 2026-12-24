//! `mainlib end PID STARTED`: ends one process, first by asking it, then for good. It runs as the
//! person, or as root if they went through sudo.

use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

use nix::{
    errno::Errno,
    sys::signal::{Signal, kill},
    unistd::Pid,
};

use crate::{defaults, runs::processes};

pub fn run(args: &[String]) -> Result<(), String> {
    let numbers = match args {
        [pid, started] => pid.parse::<i32>().ok().zip(started.parse::<u64>().ok()),
        _ => None,
    };
    // Smaller numbers would mean many processes at once, or the one that all others hang on.
    let Some((pid, started)) = numbers.filter(|(pid, _)| *pid > 1) else {
        return Err("Use: mainlib end PID STARTED, with the start as in /proc/PID/stat".into());
    };
    end(pid, started, defaults::END_TIME)
}

/// Whether the process with this number is still the one that started then.
fn runs(pid: i32, started: u64) -> bool {
    let folder = Path::new("/proc").join(pid.to_string());
    processes::stat(&folder).is_some_and(|now| now.started == started && !now.is_over())
}

fn end(pid: i32, started: u64, patience: Duration) -> Result<(), String> {
    for signal in [Signal::SIGTERM, Signal::SIGKILL] {
        if !runs(pid, started) {
            return Ok(());
        }
        match kill(Pid::from_raw(pid), signal) {
            Ok(()) | Err(Errno::ESRCH) => {}
            Err(Errno::EPERM) => return Err("this process belongs to someone else".into()),
            Err(error) => return Err(error.to_string()),
        }
        let asked = Instant::now();
        while runs(pid, started) && asked.elapsed() < patience {
            thread::sleep(Duration::from_millis(50));
        }
    }
    if runs(pid, started) {
        return Err("it does not end; it may be waiting for a drive".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::process::{Child, Command};

    use super::*;

    fn start(script: &str) -> (Child, u64) {
        let child = Command::new("sh").args(["-c", script]).spawn().unwrap();
        let folder = Path::new("/proc").join(child.id().to_string());
        // Give it time to set up what it does with signals
        thread::sleep(Duration::from_millis(200));
        (child, processes::stat(&folder).unwrap().started)
    }

    #[test]
    fn only_the_process_that_was_meant_ends() {
        let (mut child, started) = start("sleep 60; true");
        let pid = child.id() as i32;
        end(pid, started + 1, defaults::END_TIME).unwrap();
        assert_eq!(child.try_wait().unwrap(), None);
        end(pid, started, defaults::END_TIME).unwrap();
        assert!(!child.wait().unwrap().success());
    }

    #[test]
    fn one_that_does_not_listen_ends_too() {
        let (mut child, started) = start("trap '' TERM; while true; do sleep 0.1; done");
        let pid = child.id() as i32;
        end(pid, started, Duration::from_millis(300)).unwrap();
        assert!(!child.wait().unwrap().success());
    }

    #[test]
    fn numbers_that_mean_more_than_one_process_are_refused() {
        for args in [["1", "5"], ["0", "5"], ["-1", "5"], ["x", "5"], ["7", "x"]] {
            assert!(run(&args.map(str::to_string)).is_err(), "{args:?}");
        }
        assert!(run(&["7".to_string()]).is_err());
        assert!(run(&["99999999".to_string(), "5".to_string()]).is_ok());
    }
}
