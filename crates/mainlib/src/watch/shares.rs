//! Folders that other computers use: Samba (SMB) and NFS, with who is connected and which files
//! are open. The size of a folder is counted rarely and in the background, because that can take
//! a drive a long time.

use std::{
    collections::HashMap,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::Instant,
};

use nix::{
    libc::{major, minor},
    sys::statvfs::statvfs,
};
use serde::Serialize;
use serde_json::{Value, json};

use super::Looker;
use crate::{command, defaults};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Share {
    pub name: String,
    /// SMB and NFS.
    pub kinds: Vec<&'static str>,
    pub path: String,
    /// Bytes in it. Nothing until they were counted.
    pub size: Option<u64>,
    pub free: Option<u64>,
    /// The computers that use it now. Nothing if that cannot be known.
    pub users: Option<Vec<String>>,
    /// How many files are open. Their names are only for people who manage the server.
    pub open: usize,
    #[serde(skip)]
    files: Vec<String>,
}

type Run = fn(&str, &[&str]) -> Option<String>;

fn run(program: &str, args: &[&str]) -> Option<String> {
    let output = command::run(program, args, defaults::COMMAND_TIME).ok()??;
    output.good(program).ok()
}

/// Sections of `testparm -s` that are no shares of their own.
const NO_SHARES: [&str; 4] = ["global", "homes", "printers", "print$"];

/// Name and folder of each share in the settings of Samba.
fn samba(text: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut printers = Vec::new();
    let mut name = None;
    for line in text.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            name = (!NO_SHARES.contains(&section.to_lowercase().as_str())).then_some(section);
        } else if let (Some(name), Some((key, value))) = (name, line.split_once(" = ")) {
            match key {
                "path" => found.push((name.into(), value.into())),
                "printable" if value == "Yes" => printers.push(name),
                _ => {}
            }
        }
    }
    found.retain(|(name, _)| !printers.contains(&name.as_str()));
    found
}

/// Shares that people made for themselves, one file for each.
fn own_shares(root: &Path) -> Vec<(String, String)> {
    let files = fs::read_dir(root.join("var/lib/samba/usershares"));
    let texts = files.into_iter().flatten().flatten();
    let texts = texts.filter_map(|file| fs::read_to_string(file.path()).ok());
    let found = texts.filter_map(|text| {
        let get = |name: &str| text.lines().find_map(|line| line.strip_prefix(name));
        Some((get("sharename=")?.to_string(), get("path=")?.to_string()))
    });
    let mut found: Vec<_> = found.collect();
    found.sort();
    found
}

/// The folders in `/etc/exports`: `/srv/films 192.168.1.0/24(ro) …`, perhaps in quotes, and
/// with `\040` for a space.
fn exports(text: &str) -> Vec<String> {
    let whole = text.replace("\\\n", " ");
    let lines = whole.lines().map(str::trim);
    let folders = lines.filter_map(|line| match line.strip_prefix('"') {
        Some(rest) => rest.split('"').next(),
        None => line.split_whitespace().next(),
    });
    folders
        .filter(|folder| folder.starts_with('/'))
        .map(|folder| folder.replace("\\040", " "))
        .collect()
}

fn all_exports(root: &Path) -> Vec<String> {
    let mut files = vec![root.join("etc/exports")];
    let more = fs::read_dir(root.join("etc/exports.d"));
    let more = more.into_iter().flatten().flatten().map(|file| file.path());
    files.extend(more.filter(|file| file.extension().is_some_and(|end| end == "exports")));
    files.sort();
    let texts = files
        .iter()
        .filter_map(|file| fs::read_to_string(file).ok());
    texts.flat_map(|text| exports(&text)).collect()
}

/// The words of a computer without what differs from one connection to the next.
fn computer(address: &str) -> String {
    let bare = address.trim_matches('"');
    let bare = bare.strip_prefix("ipv4:").unwrap_or(bare);
    match bare.rsplit_once(':') {
        // An IPv6 address has colons of its own and stands in brackets if a port follows.
        Some((host, _)) if host.starts_with('[') => host.trim_matches(['[', ']']).into(),
        Some((host, _)) if !host.contains(':') => host.into(),
        _ => bare.into(),
    }
}

fn add(list: &mut Vec<String>, one: String) {
    if !list.contains(&one) && list.len() < defaults::MOST_OPEN_FILES {
        list.push(one);
    }
}

/// Puts what `smbstatus --json` says into the shares it is about.
fn samba_use(shares: &mut [Share], said: &Value) {
    let each = |name: &str| {
        said[name]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(_, one)| one)
    };
    for share in shares {
        for one in each("tcons").filter(|one| one["service"] == *share.name) {
            let machine = one["machine"].as_str().unwrap_or("someone");
            add(share.users.get_or_insert_default(), computer(machine));
        }
        for one in each("open_files").filter(|one| one["service_path"] == *share.path) {
            // The folder itself is open while someone looks at it.
            match one["filename"].as_str() {
                Some(file) if !matches!(file, "" | ".") => add(&mut share.files, file.into()),
                _ => {}
            }
        }
    }
}

/// What Linux knows about one computer that uses NFS 4: its address and the files it has open,
/// each with the device it is on.
fn nfs_client(info: &str, states: &str) -> (String, Vec<(String, String)>) {
    let after = |text: &str, word: &str| {
        let (_, rest) = text.split_once(word)?;
        Some(rest.trim_start().split('"').nth(1)?.to_string())
    };
    let address = info.lines().find(|line| line.starts_with("address:"));
    let address = address.and_then(|line| after(line, "address:"));
    let files = states.lines().filter_map(|line| {
        // `fd:10:13649`: the device, and the number of the file on it
        let on = after(line, "superblock:")?;
        Some((on.rsplit_once(':')?.0.into(), after(line, "filename:")?))
    });
    (
        computer(&address.unwrap_or("someone".into())),
        files.collect(),
    )
}

/// A computer, and the folder and file of everything it has open.
type Client = (String, Vec<(String, String)>);

fn nfs_clients(root: &Path) -> Option<Vec<Client>> {
    let folders = fs::read_dir(root.join("proc/fs/nfsd/clients")).ok()?;
    let clients = folders.flatten().map(|folder| {
        let text = |file: &str| fs::read_to_string(folder.path().join(file)).unwrap_or_default();
        nfs_client(&text("info"), &text("states"))
    });
    Some(clients.collect())
}

fn nfs_use(root: &Path, shares: &mut [Share], clients: &[(String, Vec<(String, String)>)]) {
    for share in shares {
        if !share.kinds.contains(&"NFS") {
            continue;
        }
        let users = share.users.get_or_insert_default();
        let on = device(root, Path::new(&share.path)).unwrap_or_default();
        for (computer, files) in clients {
            // Linux does not say which folder a file was reached through, only its drive.
            for (_, file) in files.iter().filter(|(d, _)| *d == on) {
                add(users, computer.clone());
                add(&mut share.files, file.clone());
            }
        }
    }
}

/// The device a folder is on, as NFS writes it: `fd:10`.
fn device(root: &Path, path: &Path) -> Option<String> {
    // Btrfs gives every subvolume a number of its own, but the mount has the one that NFS uses.
    let mounts = fs::read_to_string(root.join("proc/self/mountinfo")).unwrap_or_default();
    let mounts = mounts.lines().filter_map(|line| {
        let words: Vec<_> = line.split(' ').take(5).collect();
        let place = words.get(4)?.replace("\\040", " ");
        let (major, minor) = words[2].split_once(':')?;
        let numbers: (u64, u64) = (major.parse().ok()?, minor.parse().ok()?);
        path.starts_with(&place).then_some((place.len(), numbers))
    });
    // Of several at one place, the last one covers the others.
    let mount = mounts.max_by_key(|(length, _)| *length);
    let (major, minor) = match mount {
        Some((_, numbers)) => numbers,
        None => {
            let number = fs::metadata(path).ok()?.dev();
            (major(number).into(), minor(number).into())
        }
    };
    Some(format!("{major:02x}:{minor:02x}"))
}

/// Bytes in each folder, and when they were counted.
type Sizes = Arc<Mutex<HashMap<String, (Instant, Option<u64>)>>>;

/// Counts what is in a folder, and leaves the drives to others while they need them.
fn count(path: &str) -> Option<u64> {
    let args = ["-c3", "nice", "-n19", "du", "-sxB1", "--", path];
    let output = command::run("ionice", &args, defaults::SHARE_SIZE_TIME).ok()??;
    // It ends with an error if a file went away while it counted, and the sum is still good.
    output.text.split_whitespace().next()?.parse().ok()
}

pub struct Shares {
    root: PathBuf,
    run: Run,
    count: fn(&str) -> Option<u64>,
    sizes: Sizes,
}

impl Shares {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            run,
            count,
            sizes: Sizes::default(),
        }
    }

    /// The shares, with who uses them.
    fn used(&self) -> Vec<Share> {
        let mut shares = self.list();
        if shares.iter().any(|share| share.kinds.contains(&"SMB")) {
            // It looks for the network, which this process does not have.
            let args = ["--json", "--option=interfaces=127.0.0.1/8"];
            let said = (self.run)("smbstatus", &args);
            if let Some(said) = said.and_then(|text| serde_json::from_str(&text).ok()) {
                for share in &mut shares {
                    if share.kinds.contains(&"SMB") {
                        share.users = Some(Vec::new());
                    }
                }
                samba_use(&mut shares, &said);
            }
        }
        if let Some(clients) = nfs_clients(&self.root) {
            nfs_use(&self.root, &mut shares, &clients);
        }
        for share in &mut shares {
            share.open = share.files.len();
        }
        shares
    }

    fn list(&self) -> Vec<Share> {
        let mut shares: Vec<Share> = Vec::new();
        let mut folders = Vec::new();
        if self.root.join("etc/samba/smb.conf").exists() {
            let said = (self.run)("testparm", &["-s"]).unwrap_or_default();
            folders.extend(samba(&said));
            folders.extend(own_shares(&self.root));
        }
        for (name, path) in folders {
            shares.push(Share {
                name,
                kinds: vec!["SMB"],
                path,
                ..Share::default()
            });
        }
        for path in all_exports(&self.root) {
            if let Some(share) = shares.iter_mut().find(|share| share.path == path) {
                if !share.kinds.contains(&"NFS") {
                    share.kinds.push("NFS");
                }
                continue;
            }
            let last = path.rsplit('/').find(|part| !part.is_empty());
            let last = last.unwrap_or("/").to_string();
            let taken = shares.iter().any(|share| share.name == last);
            shares.push(Share {
                name: if taken { path.clone() } else { last },
                kinds: vec!["NFS"],
                path,
                ..Share::default()
            });
        }
        shares
    }

    /// The size, if it is known. Counts it anew when it is old, one folder at a time.
    fn size(&self, path: &str) -> Option<u64> {
        let mut sizes = self.sizes.lock().unwrap();
        let known = sizes.get(path).copied();
        let fresh = known.is_some_and(|(at, _)| at.elapsed() < defaults::SHARE_SIZE_EVERY);
        // Whoever counts holds a second pointer.
        if !fresh && Arc::strong_count(&self.sizes) == 1 {
            let (count, mine, path) = (self.count, self.sizes.clone(), path.to_string());
            sizes.insert(
                path.clone(),
                (Instant::now(), known.and_then(|(_, size)| size)),
            );
            thread::spawn(move || {
                let size = count(&path);
                mine.lock().unwrap().insert(path, (Instant::now(), size));
            });
        }
        known.and_then(|(_, size)| size)
    }
}

impl Looker for Shares {
    fn look(&mut self) -> Result<Option<Value>, String> {
        let mut shares = self.used();
        if shares.is_empty() {
            return Ok(None);
        }
        for share in &mut shares {
            if let Ok(space) = statvfs(share.path.as_str()) {
                share.free = Some(space.blocks_available() * space.fragment_size());
            }
            share.size = self.size(&share.path);
        }
        Ok(Some(json!(shares)))
    }
}

/// The names of the open files, by share. Asked only when someone who may see them looks.
pub struct OpenFiles(pub Shares);

impl Looker for OpenFiles {
    fn look(&mut self) -> Result<Option<Value>, String> {
        let shares = self.0.used().into_iter();
        let files = shares.map(|share| (share.name, json!(share.files)));
        Ok(Some(Value::Object(files.collect())))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::testing::temp_dir;

    const TESTPARM: &str = "# Global parameters\n[global]\n\tlog file = x\n\n\n[printers]\n\tpath = /var/tmp\n\
        \tprintable = Yes\n\n\n[Laser]\n\tpath = /var/spool\n\tprintable = Yes\n\n[films]\n\tguest ok = Yes\n\
        \tpath = /srv/films\n\n[my files]\n\tpath = /srv/my files\n";
    const STATUS: &str = r#"{"tcons": {
        "1": {"service": "films", "machine": "127.0.0.1"},
        "2": {"service": "films", "machine": "127.0.0.1"},
        "3": {"service": "films", "machine": "tv"},
        "4": {"service": "IPC$", "machine": "tv"}},
      "open_files": {
        "a": {"service_path": "/srv/films", "filename": "."},
        "b": {"service_path": "/srv/films", "filename": "one/two.mkv"},
        "c": {"service_path": "/srv/other", "filename": "no.mkv"}}}"#;

    #[test]
    fn settings_of_samba_and_nfs_are_read() {
        let found = samba(TESTPARM);
        let expected = [("films", "/srv/films"), ("my files", "/srv/my files")];
        assert_eq!(found, expected.map(|(a, b)| (a.to_string(), b.to_string())));
        let text = "# /no\n/srv/films 10.0.0.0/8(ro) \\\n  tv(rw)\n\n\"/srv/my files\" *(ro)\n/a\\040b *\n";
        assert_eq!(exports(text), ["/srv/films", "/srv/my files", "/a b"]);
    }

    #[test]
    fn a_computer_is_shown_without_its_port() {
        for (address, expected) in [
            ("127.0.0.1", "127.0.0.1"),
            ("ipv4:10.0.0.7:42740", "10.0.0.7"),
            ("\"[fe80::1]:734\"", "fe80::1"),
            ("fe80::1", "fe80::1"),
            ("tv", "tv"),
        ] {
            assert_eq!(computer(address), expected);
        }
    }

    #[test]
    fn nfs_says_who_has_what_open() {
        let info = "clientid: 0xa\naddress: \"10.0.0.7:734\"\nname: \"Linux NFSv4.2 tv\"\n";
        let states = "- 0x01: { type: open, access: r-, superblock: \"fd:10:13649\", filename: \"/one.mkv\", owner: \"x\" }\n\
            - 0x02: { type: deleg }\n";
        let (computer, files) = nfs_client(info, states);
        assert_eq!(computer, "10.0.0.7");
        assert_eq!(files, [("fd:10".to_string(), "/one.mkv".to_string())]);
        assert_eq!(nfs_client("", "").0, "someone");
    }

    fn put(root: &Path, path: &str, text: &str) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn found(shares: &mut Shares) -> Vec<Value> {
        let found = shares.look().unwrap().unwrap();
        found.as_array().unwrap().clone()
    }

    #[test]
    fn shares_come_together_with_who_uses_them() {
        let root = temp_dir();
        let mut shares = Shares {
            run: |program, _| match program {
                "testparm" => Some(TESTPARM.into()),
                "smbstatus" => Some(STATUS.into()),
                _ => None,
            },
            count: |_| Some(5),
            ..Shares::new(&root)
        };
        assert_eq!(shares.look(), Ok(None));
        put(&root, "etc/samba/smb.conf", "");
        put(
            &root,
            "var/lib/samba/usershares/kim",
            "#VERSION 2\npath=/home/kim/out\nsharename=kim\n",
        );
        put(&root, "etc/exports", "/srv/films *(ro)\n/srv/kim *\n");
        put(&root, "etc/exports.d/more.exports", "/proc *\n");
        put(&root, "etc/exports.d/more.txt", "/srv/not *\n");
        let list = found(&mut shares);
        let short: Vec<_> = list
            .iter()
            .map(|one| (one["name"].as_str().unwrap(), one["kinds"].clone()))
            .collect();
        let (both, smb, nfs) = (json!(["SMB", "NFS"]), json!(["SMB"]), json!(["NFS"]));
        let expected = [
            ("films", both),
            ("my files", smb.clone()),
            ("kim", smb),
            ("/srv/kim", nfs.clone()),
            ("proc", nfs),
        ];
        assert_eq!(short, expected);
        assert_eq!(list[0]["users"], json!(["127.0.0.1", "tv"]));
        assert_eq!(
            (&list[0]["open"], &list[0]["files"]),
            (&json!(1), &Value::Null)
        );
        assert_eq!(list[1]["users"], json!([]));
        // Without the list of NFS, nobody can say who uses it
        assert_eq!(list[4]["users"], Value::Null);
        assert!(list[4]["free"].is_u64());
        let on = device(&root, Path::new("/proc")).unwrap();
        put(
            &root,
            "proc/fs/nfsd/clients/3/info",
            "address: \"10.0.0.7:7\"\n",
        );
        let states = format!("- 0x1: {{ superblock: \"{on}:5\", filename: \"/x\" }}\n");
        put(&root, "proc/fs/nfsd/clients/3/states", &states);
        let list = found(&mut shares);
        assert_eq!(list[4]["users"], json!(["10.0.0.7"]));
        let files = OpenFiles(shares).look().unwrap().unwrap();
        assert_eq!(files["films"], json!(["one/two.mkv"]));
        assert_eq!(files["proc"], json!(["/x"]));
        let mut shares = Shares {
            run: |program, _| (program == "testparm").then(|| TESTPARM.into()),
            count: |_| None,
            ..Shares::new(&root)
        };
        assert_eq!(found(&mut shares)[1]["users"], Value::Null);
    }

    #[test]
    fn a_folder_is_on_the_mount_that_covers_it() {
        let root = temp_dir();
        let mounts = "1 0 8:1 / / rw - ext4 /dev/sda1 rw\n\
            2 1 0:44 /a /srv/my\\040films rw - btrfs /dev/sdb rw\n\
            3 1 0:45 / /srv rw - tmpfs x rw\n4 1 0:255 / /srv rw - tmpfs y rw\n";
        put(&root, "proc/self/mountinfo", mounts);
        for (path, expected) in [
            ("/srv/my films/one", "00:2c"),
            ("/srv/my", "00:ff"),
            ("/srvs", "08:01"),
        ] {
            assert_eq!(device(&root, Path::new(path)).unwrap(), expected, "{path}");
        }
    }

    #[test]
    fn sizes_are_counted_one_after_the_other_and_then_kept() {
        let mut shares = Shares::new(&temp_dir());
        shares.count = |path| (path == "/a").then_some(7);
        assert_eq!(shares.size("/a"), None);
        let wait = |path: &str, expected: Option<u64>| {
            let start = Instant::now();
            while Arc::strong_count(&shares.sizes) > 1 || shares.size(path) != expected {
                assert!(start.elapsed() < Duration::from_secs(5), "{path}");
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait("/a", Some(7));
        assert_eq!(shares.size("/b"), None);
        wait("/b", None);
        assert_eq!(shares.sizes.lock().unwrap().len(), 2);
        let folder = temp_dir();
        put(&folder, "file", &"x".repeat(10_000));
        let real = count(folder.to_str().unwrap());
        assert!(real.is_none_or(|size| size >= 10_000), "{real:?}");
        assert_eq!(count("/nonexistent/folder"), None);
    }
}
