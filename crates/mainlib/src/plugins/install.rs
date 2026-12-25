//! `mainlib plugin …`: adding, changing and removing plugins. Run with sudo. The web service
//! cannot do any of this. A person can start it from the page, and then their own process runs
//! the same command with their sudo.

use std::{
    fs,
    io::{self, Read, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
};

use super::{
    live::Places,
    manifest::{Manifest, Permission, Settings},
};
use crate::{config::save, defaults, helper::uid_of};

const HELP: &str = "Plugins of the dashboard. Run these with sudo.

  mainlib plugin list
  mainlib plugin add FOLDER [--for NAME]... [--yes] [--allow PERMISSION,…]
                                add or update one, after a review
  mainlib plugin on ID          switch it on
  mainlib plugin off ID         switch it off and stop its program; its data stays
  mainlib plugin people ID NAME...   say who may use it
  mainlib plugin remove ID      take it off this server; what people made with it stays";

/// What the commands need from the outside, so that tests can stand in for it.
pub struct Outside<'a> {
    pub systemctl: &'a dyn Fn(&[&str]) -> Result<(), String>,
    pub uid_of: &'a dyn Fn(&str) -> Option<u32>,
    /// Asks a yes or no question.
    pub agrees: &'a dyn Fn(&str) -> bool,
}

pub fn run(args: &[String]) -> Result<(), String> {
    let systemctl = |args: &[&str]| {
        let output = Command::new("systemctl")
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("systemctl: {e}"))?;
        match output.status.success() {
            true => Ok(()),
            false => Err(String::from_utf8_lossy(&output.stderr).trim().to_string()),
        }
    };
    let agrees = |question: &str| {
        print!("{question} [y/N] ");
        let _ = io::stdout().flush();
        let mut line = String::new();
        let _ = io::stdin().read_line(&mut line);
        matches!(line.trim(), "y" | "Y" | "yes")
    };
    let outside = Outside {
        systemctl: &systemctl,
        uid_of: &uid_of,
        agrees: &agrees,
    };
    let reads = matches!(
        args.first().map(String::as_str),
        None | Some("help" | "list")
    );
    if !reads && !nix::unistd::geteuid().is_root() {
        return Err("run it with sudo".into());
    }
    let me = std::env::var("SUDO_USER").ok();
    println!(
        "{}",
        command(args, &Places::default(), &outside, me.as_deref())?
    );
    Ok(())
}

/// Runs one command and returns what to tell the person.
pub fn command(
    args: &[String],
    places: &Places,
    outside: &Outside,
    me: Option<&str>,
) -> Result<String, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        [] | ["help"] => Ok(HELP.into()),
        ["list"] => Ok(list(places)),
        ["add", folder, ref options @ ..] => add(Path::new(folder), options, places, outside, me),
        ["on", id] => change(id, places, outside, |s| s.on = true),
        ["off", id] => change(id, places, outside, |s| s.on = false),
        ["people", id, ref names @ ..] if !names.is_empty() => {
            check_people(names, outside)?;
            let names: Vec<_> = names.iter().map(|n| n.to_string()).collect();
            change(id, places, outside, |s| s.people = names)
        }
        ["remove", id] => remove(id, places, outside),
        _ => Err(format!("that is not a plugin command\n\n{HELP}")),
    }
}

fn list(places: &Places) -> String {
    let lines: Vec<_> = places
        .ids()
        .iter()
        .map(|id| match places.read(id) {
            Ok((manifest, settings)) => format!(
                "{id}  {} {}, {}, for {}",
                manifest.name,
                manifest.version,
                if settings.on { "on" } else { "off" },
                settings.people.join(", ")
            ),
            Err(problem) => format!("{id}  has a mistake: {problem}"),
        })
        .collect();
    if lines.is_empty() {
        return "There are no plugins on this server.".into();
    }
    lines.join("\n")
}

fn check_people(names: &[&str], outside: &Outside) -> Result<(), String> {
    match names.iter().find(|name| (outside.uid_of)(name).is_none()) {
        Some(name) => Err(format!("there is no Linux user called {name}")),
        None => Ok(()),
    }
}

/// What the person sees before anything changes.
fn review(manifest: &Manifest, people: &[String], update_of: Option<&Manifest>) -> String {
    let mut lines = vec![match update_of {
        Some(old) => format!(
            "Update {} from {} to {}",
            manifest.name, old.version, manifest.version
        ),
        None => format!("{} {}: {}", manifest.name, manifest.version, manifest.about),
    }];
    lines.push(format!("  For: {}", people.join(", ")));
    if manifest.tab {
        lines.push("  Adds a tab beside your dashboards".into());
    }
    for tile in &manifest.tiles {
        lines.push(format!("  Adds the tile {}/{}", manifest.id, tile.kind));
    }
    if let Some(program) = &manifest.program {
        lines.push(format!(
            "  Runs the program {program} on this server, {}. It runs as each of these people \
             and can do what they can do without sudo",
            if manifest.always {
                "all the time"
            } else {
                "from its first use"
            },
        ));
        lines.push(format!(
            "  The program {} the network",
            if manifest.network {
                "may use"
            } else {
                "cannot use"
            }
        ));
        if manifest.jobs > 0 {
            lines.push(format!(
                "  It has up to {} locked-away jobs at a time. They reach the graphics card and one \
                 folder in {}/{}, and no home folders and no network",
                manifest.jobs,
                defaults::PLUGIN_WORK,
                manifest.id
            ));
        }
        if update_of.is_some() {
            lines.push("  The program starts again now, which interrupts what it is doing".into());
        }
    }
    lines.join("\n")
}

const MOST_MANIFEST: u64 = 64 * 1024;

/// Reads what the package in a folder says about itself, and sees that its files are there.
pub fn package(from: &Path) -> Result<(Manifest, String), String> {
    let file = from.join("plugin.yaml");
    let words = |e: io::Error| format!("{}: {e}", file.display());
    // Opening something else, such as a pipe, could wait for ever.
    if !fs::metadata(&file).map_err(words)?.is_file() {
        return Err(format!("{} is not a plain file", file.display()));
    }
    let mut text = String::new();
    let mut start = fs::File::open(&file).map_err(words)?.take(MOST_MANIFEST);
    start.read_to_string(&mut text).map_err(words)?;
    let manifest = Manifest::parse(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    if manifest.tab && !from.join("web").join(&manifest.page).is_file() {
        return Err(format!("web/{} is missing", manifest.page));
    }
    if let Some(program) = &manifest.program
        && !from.join(program).is_file()
    {
        return Err(format!("the program {program} is missing"));
    }
    Ok((manifest, text))
}

/// Tells one `plugin.yaml` from another, so that what was read is what is added.
pub fn mark(text: &str) -> String {
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, text.as_bytes());
    hash.as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn add(
    from: &Path,
    options: &[&str],
    places: &Places,
    outside: &Outside,
    me: Option<&str>,
) -> Result<String, String> {
    let mut names = Vec::new();
    let mut yes = false;
    let mut allow = None;
    let mut reviewed = None;
    let mut options = options.iter();
    while let Some(option) = options.next() {
        match *option {
            "--yes" => yes = true,
            "--for" => names.push(*options.next().ok_or("--for needs a name")?),
            "--allow" => allow = Some(*options.next().ok_or("--allow needs permissions")?),
            // The page gives this: what the person saw there.
            "--reviewed" => reviewed = Some(*options.next().ok_or("--reviewed needs a mark")?),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let (manifest, text) = package(from)?;
    if reviewed.is_some_and(|reviewed| reviewed != mark(&text)) {
        return Err("its plugin.yaml changed after you read it; look at it again".into());
    }
    let id = manifest.id.as_str();
    if let Some(program) = &manifest.program {
        for other in places.ids().iter().filter(|other| *other != id) {
            if places
                .read(other)
                .is_ok_and(|(m, _)| m.program.as_ref() == Some(program))
            {
                return Err(format!(
                    "the plugin {other} already has a program {program}"
                ));
            }
        }
    }
    let before = places.read(id).ok();
    if before.is_none() && names.is_empty() {
        names.extend(me);
    }
    if before.is_none() && names.is_empty() {
        return Err("say who may use it: --for NAME".into());
    }
    check_people(&names, outside)?;
    let mut settings = before.as_ref().map_or(
        Settings {
            version: 1,
            on: true,
            people: Vec::new(),
            allowed: Vec::new(),
        },
        |(_, settings)| settings.clone(),
    );
    for name in names {
        if !settings.people.iter().any(|n| n == name) {
            settings.people.push(name.into());
        }
    }

    println!(
        "{}",
        review(&manifest, &settings.people, before.as_ref().map(|(m, _)| m))
    );
    if !yes && !(outside.agrees)("Go on?") {
        return Err("nothing was changed".into());
    }
    // What was refused before stays refused. Only what is new is asked.
    let asked = before.as_ref().map_or(&[][..], |(m, _)| &m.permissions);
    let new: Vec<Permission> = manifest
        .permissions
        .iter()
        .copied()
        .filter(|p| !asked.contains(p))
        .filter(|p| yes || (outside.agrees)(&format!("Let it {}?", p.words())))
        .collect();
    settings
        .allowed
        .retain(|p| manifest.permissions.contains(p));
    settings.allowed.extend(new);
    if let Some(allow) = allow {
        let named = |p: &Permission| allow.split(',').any(|name| name == p.name());
        settings.allowed = manifest.permissions.iter().copied().filter(named).collect();
    }

    let words = |what: &str, e: io::Error| format!("{what}: {e}");
    // The files come first and the settings last, so half a plugin is never switched on.
    let target = places.files.join(id);
    let fresh = places.files.join(format!(".{id}.new"));
    let _ = fs::remove_dir_all(&fresh);
    fs::create_dir_all(fresh.join("web")).map_err(|e| words("could not make its folder", e))?;
    fs::write(fresh.join("plugin.yaml"), &text).map_err(|e| words("plugin.yaml", e))?;
    if from.join("web").is_dir() {
        copy_folder(&from.join("web"), &fresh.join("web"))?;
    }
    readable(&fresh, 0o755).map_err(|e| words("could not set rights", e))?;
    readable(&fresh.join("web"), 0o755).map_err(|e| words("could not set rights", e))?;
    readable(&fresh.join("plugin.yaml"), 0o644).map_err(|e| words("could not set rights", e))?;
    if let Some((old, _)) = &before
        && old.program.is_some()
        && old.program != manifest.program
    {
        take_program(old, places, outside)?;
    } else if let Some((old, _)) = &before
        && old.jobs > manifest.jobs
    {
        take_units(
            id,
            &stems(old)[1 + manifest.jobs as usize..],
            places,
            outside,
        )?;
    }
    if let Some(program) = &manifest.program {
        // A running program cannot be written to, but it can be replaced.
        let place = places.programs.join(program);
        let new = places.programs.join(format!(".{program}.new"));
        fs::copy(from.join(program), &new).map_err(|e| words(program, e))?;
        readable(&new, 0o755).map_err(|e| words(program, e))?;
        fs::rename(&new, &place).map_err(|e| words(program, e))?;
        write_units(&manifest, places)?;
    }
    if target.exists() {
        fs::remove_dir_all(&target).map_err(|e| words("could not replace its files", e))?;
    }
    fs::rename(&fresh, &target).map_err(|e| words("could not place its files", e))?;
    save_settings(id, &settings, places)?;
    (outside.systemctl)(&["daemon-reload"])?;
    if before.is_some() && manifest.program.is_some() {
        stop_units(&stems(&manifest), outside)?;
    }
    run_for_people(&manifest, &settings, places, outside)?;
    Ok(format!(
        "{} is {}.",
        manifest.name,
        if before.is_some() { "updated" } else { "added" }
    ))
}

fn readable(path: &Path, mode: u32) -> io::Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// Copies plain files and folders. Anything else, such as a link that points elsewhere, is
/// refused.
fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    let words = |e: io::Error| format!("{}: {e}", from.display());
    for entry in fs::read_dir(from).map_err(words)? {
        let entry = entry.map_err(words)?;
        let kind = entry.file_type().map_err(words)?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            fs::create_dir(&target).map_err(words)?;
            readable(&target, 0o755).map_err(words)?;
            copy_folder(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), &target).map_err(words)?;
            readable(&target, 0o644).map_err(words)?;
        } else {
            return Err(format!("{} is not a plain file", entry.path().display()));
        }
    }
    Ok(())
}

fn save_settings(id: &str, settings: &Settings, places: &Places) -> Result<(), String> {
    let file = places.settings_of(id);
    let words = |e: io::Error| format!("{}: {e}", file.display());
    fs::create_dir_all(&places.settings).map_err(words)?;
    save(&file, &settings.to_yaml(id)).map_err(words)?;
    readable(&places.settings, 0o755).map_err(words)?;
    readable(&file, 0o644).map_err(words)
}

fn unit(stem: &str, kind: &str) -> String {
    format!("mainlib-plugin-{stem}@{kind}")
}

/// What its units are called: the program, and then each of its places for a job. An id has no
/// dots, so these are never the units of another plugin.
fn stems(manifest: &Manifest) -> Vec<String> {
    let id = &manifest.id;
    let jobs = (1..=manifest.jobs).map(|n| format!("{id}.job{n}"));
    std::iter::once(id.clone()).chain(jobs).collect()
}

fn write_units(manifest: &Manifest, places: &Places) -> Result<(), String> {
    let Some(program) = &manifest.program else {
        return Ok(());
    };
    let (id, name) = (&manifest.id, &manifest.name);
    let work = format!("{}/{id}", defaults::PLUGIN_WORK);
    let socket = format!(
        "# Where the dashboard reaches the program of the plugin {name} for one person. %i is\n\
         # their user number. Written by: mainlib plugin\n\
         [Unit]\nDescription=Dashboard plugin {name}, socket of user %i\n\n\
         [Socket]\nListenStream={}/{id}/%i.sock\nSocketUser=mainlib\nSocketGroup=mainlib\n\
         SocketMode=0600\nDirectoryMode=0755\nRemoveOnStop=yes\n\n\
         [Install]\nWantedBy=sockets.target\n",
        places.sockets.display()
    );
    let network = if manifest.network {
        ""
    } else {
        "RestrictAddressFamilies=AF_UNIX\nIPAddressDeny=any\n"
    };
    // The person needs their folder before the first job, to put files in it.
    let folder = match manifest.jobs {
        0 => String::new(),
        _ => state_folder(id),
    };
    // It outlives sign-out and the web service, so neither is named here.
    let service = format!(
        "# The program of the plugin {name} for one person. It runs as them, without a way to\n\
         # gain more rights. Written by: mainlib plugin\n\
         [Unit]\nDescription=Dashboard plugin {name} of user %i\n\
         StartLimitIntervalSec=600\nStartLimitBurst=5\n\n\
         [Service]\nExecStart={}/{program}\nUser=%i\n\
         Environment=XDG_RUNTIME_DIR=/run/user/%i\nStandardInput=socket\n\
         StandardOutput=journal\nStandardError=journal\nRestart=on-failure\nRestartSec=2\n\
         TimeoutStopSec=20\nUMask=0077\nNoNewPrivileges=yes\nProtectSystem=full\nPrivateTmp=yes\n\
         ProtectKernelTunables=yes\nProtectKernelModules=yes\nProtectControlGroups=yes\n\
         RestrictRealtime=yes\nRestrictSUIDSGID=yes\nLockPersonality=yes\n{network}{folder}\n\
         [Install]\nWantedBy=multi-user.target\n",
        places.programs.display()
    );
    let mut units = vec![
        (unit(id, ".socket"), socket),
        (unit(id, ".service"), service),
    ];
    for (n, stem) in stems(manifest).iter().enumerate().skip(1) {
        let socket = format!(
            "# Where the program of the plugin {name} hands over a job. Only the person can.\n\
             # Written by: mainlib plugin\n\
             [Unit]\nDescription=Dashboard plugin {name}, job socket {n} of user %i\n\n\
             [Socket]\nListenStream={}/{id}/%i.job{n}.sock\nSocketUser=%i\nSocketMode=0600\n\
             DirectoryMode=0755\nRemoveOnStop=yes\n\n\
             [Install]\nWantedBy=sockets.target\n",
            places.sockets.display()
        );
        let program = places.programs.join(program);
        let service = job_unit(name, &program, &work, &state_folder(id));
        units.push((unit(stem, ".socket"), socket));
        units.push((unit(stem, ".service"), service));
    }
    for (file, text) in units {
        let file = places.units.join(file);
        fs::write(&file, text)
            .and_then(|()| readable(&file, 0o644))
            .map_err(|e| format!("{}: {e}", file.display()))?;
    }
    Ok(())
}

/// systemd makes the folder and gives it to the person. The folders above it stay with root, so
/// nobody can put a link in its place.
fn state_folder(id: &str) -> String {
    let name = defaults::PLUGIN_WORK.trim_start_matches("/var/lib/");
    format!("StateDirectory={name}/{id}/%i\nStateDirectoryMode=0700\n")
}

/// A service that does one job and ends, which also ends everything the job started. The job
/// may run anything, so this says what it can reach, and all else is missing. It runs as the
/// person, because its files are theirs: so it also must not reach their other programs.
fn job_unit(name: &str, program: &Path, work: &str, folder: &str) -> String {
    let program = program.display();
    format!(
        "# One locked-away job of the plugin {name}. Written by: mainlib plugin\n\
         [Unit]\nDescription=Dashboard plugin {name}, a job of user %i\nStartLimitIntervalSec=0\n\
         CollectMode=inactive-or-failed\n\n\
         [Service]\nExecStart={program} job\nUser=%i\nStandardInput=socket\n\
         StandardOutput=journal\nStandardError=journal\nTimeoutStopSec=5\nUMask=0077\n{folder}\
         # Only these folders are there, and only one can be written to\n\
         TemporaryFileSystem=/:ro\n\
         BindReadOnlyPaths=/usr -/bin -/sbin -/lib -/lib32 -/lib64 -/opt -/nix/store\n\
         BindReadOnlyPaths=-/etc/ld.so.cache -/etc/alternatives -/etc/fonts -/etc/passwd -/etc/group\n\
         BindReadOnlyPaths=-/etc/nsswitch.conf -/etc/localtime -/etc/OpenCL -/etc/vulkan -/etc/glvnd\n\
         BindReadOnlyPaths={program}\nBindPaths={work}/%i\nPrivateTmp=yes\n\
         MountAPIVFS=yes\nProtectProc=invisible\nProtectKernelTunables=yes\n\
         ProtectKernelModules=yes\nProtectKernelLogs=yes\nProtectControlGroups=yes\n\
         # No network, and no way to reach other programs of the same person\n\
         PrivateNetwork=yes\nRestrictAddressFamilies=AF_UNIX\nIPAddressDeny=any\nPrivateIPC=yes\n\
         PrivateUsers=yes\nSystemCallArchitectures=native\n\
         SystemCallFilter=~@mount @swap @reboot @module @clock @raw-io @debug @obsolete\n\
         SystemCallFilter=~kill tkill tgkill rt_sigqueueinfo rt_tgsigqueueinfo\n\
         SystemCallFilter=~pidfd_send_signal pidfd_getfd process_vm_readv process_vm_writev\n\
         SystemCallErrorNumber=EPERM\n\
         # No extra rights\n\
         NoNewPrivileges=yes\nCapabilityBoundingSet=\nRestrictNamespaces=yes\n\
         RestrictSUIDSGID=yes\nRestrictRealtime=yes\nLockPersonality=yes\nProtectClock=yes\n\
         ProtectHostname=yes\nKeyringMode=private\n\
         # The graphics card, and no other hardware\n\
         DevicePolicy=closed\nDeviceAllow=char-drm rw\nDeviceAllow=char-nvidia* rw\n\
         DeviceAllow=char-kfd rw\nDeviceAllow=/dev/kfd rw\n\
         # The server stays usable, and a job that takes all memory ends first\n\
         MemoryMax=80%\nMemorySwapMax=0\nTasksMax=4096\nCPUWeight=20\nIOWeight=20\n\
         OOMScoreAdjust=500\nLimitCORE=0\nRuntimeMaxSec=8d\n"
    )
}

/// Starts the units of the people on the list, and stops those of everyone else.
fn run_for_people(
    manifest: &Manifest,
    settings: &Settings,
    places: &Places,
    outside: &Outside,
) -> Result<(), String> {
    if manifest.program.is_none() {
        return Ok(());
    }
    let id = &manifest.id;
    let mut wanted = Vec::new();
    if settings.on {
        wanted.extend(settings.people.iter().filter_map(|n| (outside.uid_of)(n)));
    }
    let stems = stems(manifest);
    for uid in uids_with_units(id, places) {
        if !wanted.contains(&uid) {
            stop_for(uid, &stems, outside)?;
        }
    }
    for uid in wanted {
        for stem in &stems {
            // systemd counts starts, and would refuse a program after a few updates in a row.
            // It does not know units that never ran, and says so, which is fine
            let units = [".socket", ".service"].map(|kind| unit(stem, &format!("{uid}{kind}")));
            let _ = (outside.systemctl)(&["reset-failed", &units[0], &units[1]]);
        }
        // The places for jobs come first, because the program may want one at once
        for stem in stems[1..].iter() {
            let socket = unit(stem, &format!("{uid}.socket"));
            (outside.systemctl)(&["enable", "--now", &socket])?;
        }
        let socket = unit(id, &format!("{uid}.socket"));
        (outside.systemctl)(&["enable", "--now", &socket])?;
        if manifest.always {
            let service = unit(id, &format!("{uid}.service"));
            (outside.systemctl)(&["enable", "--now", &service])?;
        }
    }
    Ok(())
}

/// User numbers whose socket starts with the server, from the links that systemd made.
fn uids_with_units(id: &str, places: &Places) -> Vec<u32> {
    let links = fs::read_dir(places.units.join("sockets.target.wants"));
    let start = unit(id, "");
    let mut uids: Vec<_> = links
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|link| {
            let name = link.file_name().to_str()?.to_string();
            let uid = name.strip_prefix(&start)?.strip_suffix(".socket")?;
            uid.parse().ok()
        })
        .collect();
    uids.sort();
    uids
}

fn stop_units(stems: &[String], outside: &Outside) -> Result<(), String> {
    for stem in stems {
        (outside.systemctl)(&["stop", &unit(stem, "*.socket"), &unit(stem, "*.service")])?;
    }
    Ok(())
}

/// Stops the units of one person, now and after the next start of the server.
fn stop_for(uid: u32, stems: &[String], outside: &Outside) -> Result<(), String> {
    for stem in stems {
        let units = [".socket", ".service"].map(|kind| unit(stem, &format!("{uid}{kind}")));
        (outside.systemctl)(&["disable", "--now", &units[0], &units[1]])?;
    }
    Ok(())
}

/// Takes units away for everyone.
fn take_units(
    id: &str,
    stems: &[String],
    places: &Places,
    outside: &Outside,
) -> Result<(), String> {
    for uid in uids_with_units(id, places) {
        stop_for(uid, stems, outside)?;
    }
    stop_units(stems, outside)?;
    for stem in stems {
        for kind in [".socket", ".service"] {
            take_file(&places.units.join(unit(stem, kind)))?;
        }
    }
    Ok(())
}

fn take_file(file: &Path) -> Result<(), String> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("{}: {e}", file.display())),
        _ => Ok(()),
    }
}

fn change(
    id: &str,
    places: &Places,
    outside: &Outside,
    edit: impl FnOnce(&mut Settings),
) -> Result<String, String> {
    if !rules::is_plugin_id(id) || !places.settings_of(id).exists() {
        return Err(format!("there is no plugin {id}; try: mainlib plugin list"));
    }
    let (manifest, mut settings) = places.read(id)?;
    edit(&mut settings);
    save_settings(id, &settings, places)?;
    run_for_people(&manifest, &settings, places, outside)?;
    Ok(format!(
        "{} is {}, for {}.",
        manifest.name,
        if settings.on { "on" } else { "off" },
        settings.people.join(", ")
    ))
}

fn take_program(manifest: &Manifest, places: &Places, outside: &Outside) -> Result<(), String> {
    let Some(program) = &manifest.program else {
        return Ok(());
    };
    take_units(&manifest.id, &stems(manifest), places, outside)?;
    take_file(&places.programs.join(program))
}

fn remove(id: &str, places: &Places, outside: &Outside) -> Result<String, String> {
    if !rules::is_plugin_id(id) || !places.settings_of(id).exists() {
        return Err(format!("there is no plugin {id}; try: mainlib plugin list"));
    }
    // Its own file may have a mistake, and it must be possible to remove it all the same.
    let text = fs::read_to_string(places.manifest_of(id)).unwrap_or_default();
    let has_work = match Manifest::parse(&text) {
        Ok(manifest) => {
            take_program(&manifest, places, outside)?;
            manifest.jobs > 0
        }
        Err(_) => {
            return Err(format!(
                "{} has a mistake, so what to remove is not known. Add the plugin again, then remove it",
                places.manifest_of(id).display()
            ));
        }
    };
    let words = |e: io::Error| format!("could not remove everything: {e}");
    fs::remove_file(places.settings_of(id)).map_err(words)?;
    fs::remove_dir_all(places.files.join(id)).map_err(words)?;
    (outside.systemctl)(&["daemon-reload"])?;
    Ok(format!(
        "{id} is gone. What people made with it stays in {}.",
        match has_work {
            true => format!("their home folders and in {}/{id}", defaults::PLUGIN_WORK),
            false => "their home folders".into(),
        }
    ))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::{
        plugins::{live::tests::places, manifest::tests::GOOD},
        testing::temp_dir,
    };

    /// A stand-in for systemd that remembers what it was told, and keeps the links that
    /// `enable` and `disable` would make.
    struct Server {
        dir: std::path::PathBuf,
        places: Places,
        told: RefCell<Vec<String>>,
        asked: RefCell<Vec<String>>,
        refuses: &'static str,
    }

    impl Server {
        fn new() -> Self {
            let dir = temp_dir();
            let places = places(&dir);
            fs::create_dir(places.units.join("sockets.target.wants")).unwrap();
            let new = Self {
                dir,
                places,
                told: RefCell::default(),
                asked: RefCell::default(),
                refuses: "nothing",
            };
            new.package(GOOD);
            new
        }

        fn package(&self, manifest: &str) {
            let from = self.dir.join("package");
            let _ = fs::remove_dir_all(&from);
            fs::create_dir_all(from.join("web/parts")).unwrap();
            fs::write(from.join("plugin.yaml"), manifest).unwrap();
            fs::write(from.join("web/index.html"), "<p>Notes</p>").unwrap();
            fs::write(from.join("web/parts/a.js"), "").unwrap();
            fs::write(from.join("mainlib-notes"), "program").unwrap();
        }

        fn run(&self, line: &str) -> Result<String, String> {
            let wants = self.places.units.join("sockets.target.wants");
            let systemctl = |args: &[&str]| {
                self.told.borrow_mut().push(args.join(" "));
                for unit in args.iter().filter(|a| a.ends_with(".socket")) {
                    match args[0] {
                        "enable" => fs::write(wants.join(unit), "").unwrap(),
                        "disable" => fs::remove_file(wants.join(unit)).unwrap(),
                        _ => {}
                    }
                }
                Ok(())
            };
            let uid_of = |name: &str| match name {
                "alex" => Some(1000),
                "sam" => Some(1001),
                _ => None,
            };
            let agrees = |question: &str| {
                self.asked.borrow_mut().push(question.to_string());
                !question.contains(self.refuses)
            };
            let outside = Outside {
                systemctl: &systemctl,
                uid_of: &uid_of,
                agrees: &agrees,
            };
            self.told.borrow_mut().clear();
            self.asked.borrow_mut().clear();
            let line = line.replace("PACKAGE", self.dir.join("package").to_str().unwrap());
            let args: Vec<_> = line.split(' ').map(String::from).collect();
            command(&args, &self.places, &outside, Some("alex"))
        }

        fn told(&self, what: &str) -> bool {
            self.told.borrow().iter().any(|line| line == what)
        }

        fn settings(&self) -> Settings {
            self.places.read("notes").unwrap().1
        }
    }

    #[test]
    fn what_was_read_on_the_page_is_what_is_added() {
        let server = Server::new();
        let from = server.dir.join("package");
        let (manifest, text) = package(&from).unwrap();
        assert_eq!((manifest.id.as_str(), mark(&text).len()), ("notes", 64));
        let line = |allow: &str, mark: &str| {
            format!("add PACKAGE --for sam --allow {allow} --reviewed {mark} --yes")
        };
        server.run(&line("none", &mark(&text))).unwrap();
        assert_eq!(server.settings().people, ["sam"]);
        assert!(server.settings().allowed.is_empty());
        server.run(&line("tiles,notify", &mark(&text))).unwrap();
        // Only what it asks for
        assert_eq!(server.settings().allowed, [Permission::Tiles]);
        fs::write(from.join("plugin.yaml"), format!("{text}\n")).unwrap();
        let error = server.run(&line("tiles", &mark(&text))).unwrap_err();
        assert!(error.contains("changed after you read it"), "{error}");
        fs::remove_file(from.join("plugin.yaml")).unwrap();
        fs::create_dir(from.join("plugin.yaml")).unwrap();
        assert!(package(&from).unwrap_err().contains("not a plain file"));
    }

    #[test]
    fn adding_puts_everything_in_place_and_removing_takes_it_away() {
        let server = Server::new();
        assert_eq!(server.run("add PACKAGE").unwrap(), "Notes is added.");
        assert_eq!(server.settings().people, ["alex"]);
        assert_eq!(server.settings().allowed, [Permission::Tiles]);
        assert!(server.told("enable --now mainlib-plugin-notes@1000.socket"));
        // It is not an "always" plugin, so the program waits for the first request
        assert!(!server.told("enable --now mainlib-plugin-notes@1000.service"));
        let places = &server.places;
        let mode = |file: &Path| fs::metadata(file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&places.programs.join("mainlib-notes")), 0o755);
        assert_eq!(mode(&places.files.join("notes/web/parts/a.js")), 0o644);
        assert_eq!(mode(&places.files.join("notes/web/parts")), 0o755);
        let unit = |kind: &str| {
            fs::read_to_string(places.units.join(format!("mainlib-plugin-notes@.{kind}"))).unwrap()
        };
        assert!(unit("socket").contains("/run/notes/%i.sock"));
        assert!(unit("service").contains("bin/mainlib-notes\nUser=%i"));
        assert!(unit("service").contains("IPAddressDeny=any"));
        assert!(unit("service").contains("XDG_RUNTIME_DIR=/run/user/%i\n"));
        assert!(
            server
                .run("list")
                .unwrap()
                .contains("Notes 1.0.0, on, for alex")
        );

        assert!(server.run("remove notes").unwrap().contains("is gone"));
        assert!(server.told(
            "disable --now mainlib-plugin-notes@1000.socket mainlib-plugin-notes@1000.service"
        ));
        for folder in [&places.settings, &places.files, &places.programs] {
            assert_eq!(fs::read_dir(folder).unwrap().count(), 0, "{folder:?}");
        }
        assert_eq!(fs::read_dir(&places.units).unwrap().count(), 1);
        assert!(server.run("remove notes").is_err());
        assert!(server.run("list").unwrap().contains("no plugins"));
    }

    #[test]
    fn places_for_jobs_come_and_go_with_the_plugin() {
        let server = Server::new();
        let with = |jobs: u8| GOOD.replace("tab: true", &format!("tab: true\njobs: {jobs}"));
        server.package(&with(2));
        server.run("add PACKAGE").unwrap();
        let units = &server.places.units;
        for n in [1, 2] {
            let name = format!("mainlib-plugin-notes.job{n}@");
            assert!(server.told(&format!("enable --now {name}1000.socket")));
            let read = |kind: &str| fs::read_to_string(units.join(format!("{name}.{kind}")));
            let socket = read("socket").unwrap();
            assert!(socket.contains(&format!("/run/notes/%i.job{n}.sock\nSocketUser=%i\n")));
            assert!(socket.contains("SocketMode=0600"));
            let service = read("service").unwrap();
            assert!(service.contains("bin/mainlib-notes job\nUser=%i\n"));
            for locked in [
                "TemporaryFileSystem=/:ro\n",
                "BindPaths=/var/lib/dashboard-plugins/notes/%i\n",
                "StateDirectory=dashboard-plugins/notes/%i\n",
                "PrivateNetwork=yes\n",
                "PrivateUsers=yes\n",
                "NoNewPrivileges=yes\n",
                "CapabilityBoundingSet=\n",
            ] {
                assert!(service.contains(locked), "{locked}");
            }
            assert!(!service.contains("/home"));
        }
        // The program itself gets the folder too
        let program = fs::read_to_string(units.join("mainlib-plugin-notes@.service")).unwrap();
        assert!(program.contains("StateDirectory=dashboard-plugins/notes/%i\n"));

        // An update with fewer places takes away what is left over, and only that
        server.package(&with(1));
        server.run("add PACKAGE").unwrap();
        assert!(units.join("mainlib-plugin-notes.job1@.socket").exists());
        assert!(!units.join("mainlib-plugin-notes.job2@.socket").exists());
        assert!(!units.join("mainlib-plugin-notes.job2@.service").exists());
        assert!(server.told(
            "disable --now mainlib-plugin-notes.job2@1000.socket mainlib-plugin-notes.job2@1000.service"
        ));
        assert!(server.told("enable --now mainlib-plugin-notes.job1@1000.socket"));

        server.run("people notes sam").unwrap();
        assert!(server.told(
            "disable --now mainlib-plugin-notes.job1@1000.socket mainlib-plugin-notes.job1@1000.service"
        ));
        assert!(server.told("enable --now mainlib-plugin-notes.job1@1001.socket"));
        let gone = server.run("remove notes").unwrap();
        assert!(gone.contains("/var/lib/dashboard-plugins/notes"), "{gone}");
        assert_eq!(fs::read_dir(units).unwrap().count(), 1);
    }

    #[test]
    fn nothing_changes_without_a_yes() {
        let mut server = Server::new();
        server.refuses = "Go on";
        assert!(server.run("add PACKAGE").is_err());
        assert!(server.told.borrow().is_empty());
        assert_eq!(fs::read_dir(&server.places.files).unwrap().count(), 0);
        server.refuses = "tiles";
        server.run("add PACKAGE").unwrap();
        assert!(server.settings().allowed.is_empty());
    }

    #[test]
    fn an_update_asks_only_about_what_is_new() {
        let mut server = Server::new();
        server.refuses = "tiles";
        server.run("add PACKAGE --for alex --for sam").unwrap();
        server.refuses = "nothing";
        let newer = GOOD
            .replace("1.0.0", "1.1.0")
            .replace("[tiles]", "[tiles, notify]");
        server.package(&format!("{newer}network: true\nalways: true\n"));
        assert_eq!(server.run("add PACKAGE").unwrap(), "Notes is updated.");
        assert_eq!(server.asked.borrow().len(), 2);
        assert_eq!(server.settings().allowed, [Permission::Notify]);
        assert_eq!(server.settings().people, ["alex", "sam"]);
        assert!(server.told("stop mainlib-plugin-notes@*.socket mainlib-plugin-notes@*.service"));
        assert!(server.told(
            "reset-failed mainlib-plugin-notes@1001.socket mainlib-plugin-notes@1001.service"
        ));
        assert!(server.told("enable --now mainlib-plugin-notes@1001.service"));
        let unit = server.places.units.join("mainlib-plugin-notes@.service");
        assert!(!fs::read_to_string(unit).unwrap().contains("IPAddressDeny"));
        // A permission that the plugin no longer asks for is dropped
        server.package(&GOOD.replace("1.0.0", "1.2.0"));
        server.run("add PACKAGE --yes").unwrap();
        assert!(server.settings().allowed.is_empty());
        assert!(server.asked.borrow().is_empty());
    }

    #[test]
    fn switching_off_and_changing_people_follow_through() {
        let server = Server::new();
        server.run("add PACKAGE --yes").unwrap();
        assert!(server.run("people notes sam").unwrap().contains("for sam"));
        assert!(server.told(
            "disable --now mainlib-plugin-notes@1000.socket mainlib-plugin-notes@1000.service"
        ));
        assert!(server.told("enable --now mainlib-plugin-notes@1001.socket"));
        assert!(server.run("off notes").unwrap().contains("is off"));
        assert!(!server.settings().on);
        assert!(server.told(
            "disable --now mainlib-plugin-notes@1001.socket mainlib-plugin-notes@1001.service"
        ));
        assert!(server.run("on notes").unwrap().contains("is on"));
        assert!(server.told("enable --now mainlib-plugin-notes@1001.socket"));
        for wrong in [
            "people notes nobody",
            "people notes",
            "on other",
            "on ../x",
            "dance",
        ] {
            assert!(server.run(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_package_with_something_missing_or_odd_is_refused() {
        let server = Server::new();
        let package = server.dir.join("package");
        fs::remove_file(package.join("mainlib-notes")).unwrap();
        assert!(
            server
                .run("add PACKAGE")
                .unwrap_err()
                .contains("mainlib-notes")
        );
        server.package(GOOD);
        fs::remove_file(package.join("web/index.html")).unwrap();
        assert!(
            server
                .run("add PACKAGE")
                .unwrap_err()
                .contains("index.html")
        );
        server.package(GOOD);
        std::os::unix::fs::symlink("/etc/passwd", package.join("web/x")).unwrap();
        assert!(
            server
                .run("add PACKAGE")
                .unwrap_err()
                .contains("plain file")
        );
        assert!(!server.places.settings_of("notes").exists());
        server.package(GOOD);
        assert!(
            server
                .run("add PACKAGE --for nobody")
                .unwrap_err()
                .contains("nobody")
        );
        assert!(server.run("add PACKAGE --dance").is_err());
        server.run("add PACKAGE").unwrap();
        server.package(&GOOD.replace("id: notes", "id: other"));
        assert!(
            server
                .run("add PACKAGE")
                .unwrap_err()
                .contains("already has")
        );
    }

    #[test]
    fn someone_has_to_be_named_when_nobody_ran_sudo() {
        let server = Server::new();
        let outside = Outside {
            systemctl: &|_| Ok(()),
            uid_of: &|_| Some(1000),
            agrees: &|_| true,
        };
        let from = server.dir.join("package");
        let add = |options: &[&str]| add(&from, options, &server.places, &outside, None);
        assert!(add(&[]).unwrap_err().contains("--for NAME"));
        assert!(!server.places.settings_of("notes").exists());
        add(&["--for", "sam"]).unwrap();
        // An update goes on for the same people
        assert_eq!(add(&[]).unwrap(), "Notes is updated.");
        assert_eq!(server.settings().people, ["sam"]);
    }

    #[test]
    fn a_program_with_a_new_name_replaces_the_old_one() {
        let server = Server::new();
        server.run("add PACKAGE").unwrap();
        server.run("add PACKAGE").unwrap();
        assert!(
            !server
                .told
                .borrow()
                .iter()
                .any(|t| t.starts_with("disable"))
        );
        server.package(&GOOD.replace("mainlib-notes", "mainlib-newer"));
        fs::write(server.dir.join("package/mainlib-newer"), "program").unwrap();
        server.run("add PACKAGE").unwrap();
        assert!(
            server
                .told
                .borrow()
                .iter()
                .any(|t| t.starts_with("disable"))
        );
        assert!(!server.places.programs.join("mainlib-notes").exists());
        assert!(server.places.programs.join("mainlib-newer").exists());
        assert!(server.told("enable --now mainlib-plugin-notes@1000.socket"));
    }

    #[test]
    fn a_name_cannot_point_out_of_the_folder() {
        let server = Server::new();
        server.run("add PACKAGE").unwrap();
        let outside = server.places.settings_of("../x");
        fs::copy(server.places.settings_of("notes"), &outside).unwrap();
        for line in ["remove ../x", "off ../x"] {
            assert!(
                server.run(line).unwrap_err().contains("no plugin"),
                "{line}"
            );
        }
        assert!(outside.exists());
    }

    #[test]
    fn a_person_reads_what_a_plugin_does_before_they_agree() {
        let has = |text: &str, all: &[&str]| {
            for words in all {
                assert!(text.contains(words), "no {words:?} in {text}");
            }
        };
        let people = ["alex".to_string(), "sam".to_string()];
        let old = Manifest::parse(GOOD).unwrap();
        let text = review(&old, &people, None);
        has(
            &text,
            &["Notes 1.0.0: Keeps notes", "For: alex, sam", "Adds a tab"],
        );
        has(
            &text,
            &["Adds the tile notes/last", "Runs the program mainlib-notes"],
        );
        has(&text, &["from its first use", "cannot use the network"]);
        assert!(!text.contains("locked-away"));
        let jobs = GOOD.replace("tab: true", "jobs: 2");
        let text = review(&Manifest::parse(&jobs).unwrap(), &people, None);
        has(
            &text,
            &[
                "2 locked-away jobs",
                "dashboard-plugins/notes",
                "no home folders",
            ],
        );
        assert!(!text.contains("starts again"));

        let new = GOOD.replace(
            "version: 1.0.0",
            "version: 1.1.0\nalways: true\nnetwork: true",
        );
        let text = review(&Manifest::parse(&new).unwrap(), &people, Some(&old));
        has(&text, &["Update Notes from 1.0.0 to 1.1.0", "all the time"]);
        has(&text, &["may use the network", "starts again"]);
    }

    #[test]
    fn help_and_mistakes_explain_the_commands() {
        let server = Server::new();
        assert_eq!(server.run("help").unwrap(), HELP);
        let nothing = command(
            &[],
            &server.places,
            &Outside {
                systemctl: &|_| Ok(()),
                uid_of: &|_| None,
                agrees: &|_| false,
            },
            None,
        );
        assert_eq!(nothing.unwrap(), HELP);
        assert!(server.run("dance").unwrap_err().contains(HELP));
    }
}
