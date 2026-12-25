//! One terminal: a shell of the person, one inside a container, or the console of a virtual machine. `setsid` and `stty` do the
//! two things that Rust can only do with unsafe code.
//!
//! What the shell writes goes to the page as it is. The page sends pieces: one letter for the
//! kind, four bytes for the length, and the content. `i` is what was typed, and `s` is the new
//! size as `COLUMNS ROWS`.

use std::{
    fs::File,
    io::{self, BufReader, Read, Write},
    net::Shutdown,
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    path::Path,
    process::{Child, Command},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use nix::{
    fcntl::{FcntlArg, FdFlag, fcntl},
    poll::{PollFd, PollFlags, poll},
    pty::{OpenptyResult, Winsize, openpty},
    sys::signal::{Signal, kill},
    unistd::{Pid, User, geteuid, ttyname},
};
use serde::{Deserialize, Serialize};

use crate::{act::Rights, actions, command, defaults, logs::is_name};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    /// A shell inside this container in place of one on the server.
    #[serde(default)]
    pub container: Option<String>,
    /// The text console of this virtual machine.
    #[serde(default)]
    pub vm: Option<String>,
    pub columns: u16,
    pub rows: u16,
}

const MOST_COLUMNS: u16 = 500;
const MOST_ROWS: u16 = 300;

impl Wanted {
    pub fn is_good(&self) -> bool {
        let console = actions::find("vm.start").expect("it is in the list");
        self.container.as_deref().is_none_or(is_name)
            && self.vm.as_deref().is_none_or(|name| console.takes(name))
            && (self.container.is_none() || self.vm.is_none())
    }
}

/// One piece from the page to the shell.
pub fn piece(kind: u8, content: &[u8]) -> Vec<u8> {
    let mut piece = vec![kind];
    piece.extend((content.len() as u32).to_be_bytes());
    piece.extend(content);
    piece
}

fn read_piece(from: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0; 5];
    from.read_exact(&mut head)?;
    let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if length > defaults::MOST_TYPED {
        return Err(io::Error::other("this is too long"));
    }
    let mut content = vec![0; length];
    from.read_exact(&mut content)?;
    Ok((head[0], content))
}

/// Bash if the container has it.
const INSIDE: &str = "command -v bash >/dev/null 2>&1 && exec bash || exec sh";

/// What runs in the terminal. In a container, sudo asks for its password in the terminal itself.
fn shell(wanted: &Wanted, rights: &Rights, shell: &str) -> Vec<String> {
    let mut words = vec!["setsid", "--ctty"];
    match (&wanted.container, &wanted.vm) {
        (None, None) => words.extend([shell, "-l"]),
        (None, Some(name)) => {
            if !rights.are_enough(actions::Kind::Vm) {
                words.push("sudo");
            }
            words.extend(["virsh", "-c", actions::LIBVIRT, "console", name]);
        }
        (Some(name), _) => {
            if !rights.are_enough(actions::Kind::Container) {
                words.push("sudo");
            }
            words.extend(["docker", "exec", "-it", name, "sh", "-c", INSIDE]);
        }
    }
    words.into_iter().map(str::to_string).collect()
}

fn start(wanted: &Wanted, rights: &Rights) -> Result<(Child, File, String), String> {
    let me = User::from_uid(geteuid())
        .ok()
        .flatten()
        .ok_or("this user has no account")?;
    let program = me.shell.to_string_lossy().into_owned();
    let program = if program.is_empty() {
        "/bin/sh".into()
    } else {
        program
    };
    let words = shell(wanted, rights, &program);
    let said = |error: &dyn std::fmt::Display| format!("the terminal did not start: {error}");
    let size = Winsize {
        ws_col: wanted.columns.clamp(1, MOST_COLUMNS),
        ws_row: wanted.rows.clamp(1, MOST_ROWS),
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let OpenptyResult { master, slave } = openpty(&size, None).map_err(|e| said(&e))?;
    // Or another terminal that starts now would keep this one open.
    for end in [&master, &slave] {
        fcntl(end, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC)).map_err(|e| said(&e))?;
    }
    let device = ttyname(&slave).map_err(|e| said(&e))?;
    let copy = |end: &OwnedFd| end.try_clone().map_err(|e| said(&e));

    let args: Vec<_> = words[1..].iter().map(String::as_str).collect();
    let mut command: Command = command::command(&words[0], &args);
    let language = std::env::var("LANG").unwrap_or("C.UTF-8".into());
    command
        .env_remove("LC_ALL")
        .env_remove("TZ")
        .env("LANG", language)
        .env("HOME", &me.dir)
        .env("USER", &me.name)
        .env("LOGNAME", &me.name)
        .env("SHELL", &program)
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .current_dir(if me.dir.is_dir() {
            &me.dir
        } else {
            Path::new("/")
        })
        .stdin(copy(&slave)?)
        .stdout(copy(&slave)?)
        .stderr(slave);
    // Programs such as `systemctl --user` look here.
    let runtime = format!("/run/user/{}", me.uid);
    if Path::new(&runtime).is_dir() {
        command.env("XDG_RUNTIME_DIR", runtime);
    }
    let child = command.spawn().map_err(|e| said(&e))?;
    Ok((child, File::from(master), device.to_string_lossy().into()))
}

fn resize(device: &str, content: &[u8]) {
    let text = String::from_utf8_lossy(content);
    let mut numbers = text.split(' ').map(|n| n.parse::<u16>().unwrap_or(0));
    let (columns, rows) = (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0));
    if !(1..=MOST_COLUMNS).contains(&columns) || !(1..=MOST_ROWS).contains(&rows) {
        return;
    }
    let (columns, rows) = (columns.to_string(), rows.to_string());
    let args = ["-F", device, "cols", &columns, "rows", &rows];
    // Without the right size the lines only break at the wrong place.
    let _ = command::run("stty", &args, defaults::COMMAND_TIME);
}

/// Runs a terminal until the shell ends or the page is gone.
pub fn serve(
    wanted: &Wanted,
    mut from: BufReader<&UnixStream>,
    mut to: &UnixStream,
    rights: Rights,
) {
    let started = if wanted.is_good() {
        start(wanted, &rights)
    } else {
        Err("this is not a name".into())
    };
    let (mut child, master, device) = match started {
        Ok(all) => all,
        Err(error) => {
            let _ = to.write_all(error.as_bytes());
            return;
        }
    };
    let _ = to.set_read_timeout(None);
    let copies = master
        .try_clone()
        .and_then(|m| Ok((m, to.try_clone()?, to.try_clone()?)));
    let Ok((output, page, end)) = copies else {
        let _ = child.kill();
        let _ = child.wait();
        return;
    };
    let shell = Pid::from_raw(child.id() as i32);
    let ended = Arc::new(AtomicBool::new(false));
    let gone = Arc::new(AtomicBool::new(false));
    let writer = {
        let stop = [ended.clone(), gone.clone()];
        thread::spawn(move || pass_on(&output, &page, &stop))
    };
    // Apart from the rest, because what sudo started cannot be made to end.
    {
        let ended = ended.clone();
        thread::spawn(move || {
            let _ = child.wait();
            // What it wrote last still has to go out. Something it started may hold the
            // terminal for longer, and that is not waited for.
            for _ in 0..20 {
                if writer.is_finished() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            ended.store(true, Ordering::Relaxed);
            let _ = end.shutdown(Shutdown::Both);
        });
    }
    while let Ok((kind, content)) = read_piece(&mut from) {
        match kind {
            b'i' if (&master).write_all(&content).is_err() => break,
            b's' => resize(&device, &content),
            _ => {}
        }
    }
    if wanted.container.is_some() {
        leave(&master, &ended);
    }
    // The page is gone. Closing the window of a terminal does the same: the shell gets the
    // chance to end what it runs. Linux also tells it when nobody holds this end any more,
    // which reaches programs of root too.
    gone.store(true, Ordering::Relaxed);
    drop(master);
    for signal in [Signal::SIGHUP, Signal::SIGKILL] {
        if ended.load(Ordering::Relaxed) {
            break;
        }
        let _ = kill(shell, signal);
        thread::sleep(Duration::from_millis(500));
    }
}

/// Leaves a shell in a container by its keys: Ctrl+C and Ctrl+D. Docker lets programs in a
/// container run on when only its own command ends, so a signal does not reach them.
fn leave(mut master: &File, ended: &AtomicBool) {
    for key in b"\x03\x04".repeat(3) {
        if ended.load(Ordering::Relaxed) || master.write_all(&[key]).is_err() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Sends what the shell writes to the page, until either is gone.
fn pass_on(mut master: &File, mut to: &UnixStream, stop: &[Arc<AtomicBool>; 2]) {
    let mut buffer = [0; 16 * 1024];
    while !stop.iter().any(|stop| stop.load(Ordering::Relaxed)) {
        let mut wait = [PollFd::new(master.as_fd(), PollFlags::POLLIN)];
        if poll(&mut wait, 200_u16) == Ok(0) {
            continue;
        }
        // Linux gives an error here, and not an end, once everyone let go of the terminal.
        let Ok(count @ 1..) = master.read(&mut buffer) else {
            break;
        };
        if to.write_all(&buffer[..count]).is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{io::BufRead, time::Instant};

    use super::*;

    const SIZE: Wanted = Wanted {
        container: None,
        vm: None,
        columns: 80,
        rows: 24,
    };

    fn opened() -> (UnixStream, thread::JoinHandle<()>) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let work = thread::spawn(move || {
            serve(&SIZE, BufReader::new(&theirs), &theirs, Rights::default());
        });
        ours.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        (ours, work)
    }

    /// Types into the terminal and waits until `words` come out of it.
    fn typed(page: &mut UnixStream, text: &str, words: &str) -> String {
        page.write_all(&piece(b'i', text.as_bytes())).unwrap();
        let mut seen = String::new();
        let mut buffer = [0; 4096];
        while !seen.contains(words) {
            let count = page.read(&mut buffer).expect(&seen);
            assert!(count > 0, "it ended: {seen}");
            seen.push_str(&String::from_utf8_lossy(&buffer[..count]));
        }
        seen
    }

    #[test]
    fn a_shell_runs_in_a_real_terminal_and_ends_with_the_page() {
        let (mut page, work) = opened();
        typed(
            &mut page,
            "test -t 0 && echo is-$((40+2))-tty\n",
            "is-42-tty",
        );
        typed(&mut page, "stty size\n", "24 80");
        page.write_all(&piece(b's', b"100 30")).unwrap();
        page.write_all(&piece(b's', b"nonsense")).unwrap();
        typed(&mut page, "sleep 0.5; stty size\n", "30 100");
        typed(
            &mut page,
            "sleep 600 & echo started-$((1+1))\n",
            "started-2",
        );
        drop(page);
        let start = Instant::now();
        work.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn keys_leave_what_runs_and_then_the_shell() {
        let rights = Rights::default();
        let (mut child, master, _) = start(&SIZE, &rights).unwrap();
        (&master).write_all(b"sleep 600\n").unwrap();
        thread::sleep(Duration::from_millis(500));
        let ended = AtomicBool::new(false);
        leave(&master, &ended);
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(5), "it still runs");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_program_that_ignores_the_end_does_not_hold_it_up() {
        let (mut page, work) = opened();
        let stubborn = "trap '' HUP TERM; echo stays-$((1+2)); while :; do sleep 0.1; done\n";
        typed(&mut page, stubborn, "stays-3");
        drop(page);
        let start = Instant::now();
        work.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn what_stays_behind_does_not_hold_the_terminal() {
        let (mut page, work) = opened();
        // It keeps the terminal open after the shell has ended.
        let text = "(trap '' HUP; sleep 30) & echo last-$((3+4)); exit\n";
        page.write_all(&piece(b'i', text.as_bytes())).unwrap();
        let start = Instant::now();
        let mut all = String::new();
        let _ = page.read_to_string(&mut all);
        assert!(all.contains("last-7"), "{all}");
        work.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn leaving_the_shell_closes_the_terminal() {
        let (mut page, work) = opened();
        page.write_all(&piece(b'i', b"echo last-$((3+4)); exit\n"))
            .unwrap();
        let mut all = String::new();
        // A terminal that was closed ends, it does not hang.
        let _ = page.read_to_string(&mut all);
        assert!(all.contains("last-7"), "{all}");
        work.join().unwrap();
    }

    #[test]
    fn containers_need_docker_or_sudo() {
        let wanted = Wanted {
            container: Some("films".into()),
            ..SIZE
        };
        let docker = Rights {
            docker: true,
            ..Rights::default()
        };
        let line = |rights: &Rights| shell(&wanted, rights, "/bin/bash").join(" ");
        assert!(line(&docker).starts_with("setsid --ctty docker exec -it films sh -c"));
        assert!(line(&Rights::default()).starts_with("setsid --ctty sudo docker exec"));
        assert_eq!(shell(&SIZE, &docker, "/bin/zsh")[2..], ["/bin/zsh", "-l"]);
        for bad in ["-a", "a b", ""] {
            let wanted = Wanted {
                container: Some(bad.into()),
                ..SIZE
            };
            assert!(!wanted.is_good());
        }
        assert!(wanted.is_good() && SIZE.is_good());
    }

    #[test]
    fn the_console_of_a_machine_needs_libvirt_or_sudo() {
        let named = |vm: &str| Wanted {
            vm: Some(vm.into()),
            ..SIZE
        };
        let member = Rights {
            vms: true,
            ..Rights::default()
        };
        let line = |rights: &Rights| shell(&named("win 11"), rights, "/bin/bash").join(" ");
        let console = "virsh -c qemu:///system console win 11";
        assert_eq!(line(&member), format!("setsid --ctty {console}"));
        assert_eq!(
            line(&Rights::default()),
            format!("setsid --ctty sudo {console}")
        );
        assert!(named("win 11").is_good());
        assert!(!named("-c").is_good() && !named("7").is_good());
        let both = Wanted {
            container: Some("films".into()),
            ..named("win11")
        };
        assert!(!both.is_good());
    }

    #[test]
    fn pieces_come_out_as_they_went_in() {
        let all = [piece(b'i', b"ls\n"), piece(b's', b"")].concat();
        let mut from = BufReader::new(&all[..]);
        assert_eq!(read_piece(&mut from).unwrap(), (b'i', b"ls\n".to_vec()));
        assert_eq!(read_piece(&mut from).unwrap(), (b's', vec![]));
        assert!(from.fill_buf().unwrap().is_empty());
        assert!(read_piece(&mut &[b'i', 0xff, 0xff, 0xff, 0xff, 1][..]).is_err());
    }
}
