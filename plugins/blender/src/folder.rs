//! The projects folder. Scripts in Blender can write anything in it, links too, so nothing in it
//! is trusted: every path here is opened without following a link, and never leaves the folder.

use std::{
    fs::File,
    io::{self, Read},
    os::{
        fd::{AsFd, OwnedFd},
        unix::fs::MetadataExt,
    },
    path::{Component, Path, PathBuf},
};

use nix::{
    dir::{Dir, Type},
    fcntl::{OFlag, open, openat, renameat},
    sys::stat::Mode,
    unistd::{LinkatFlags, UnlinkatFlags, linkat, unlinkat},
};

/// How deep projects are looked for, and how many are listed.
const DEEPEST: usize = 5;
const MOST_PROJECTS: usize = 2000;
/// Folders that are skipped when looking for projects.
const RENDERS: &str = "renders";

pub struct Folder {
    root: OwnedFd,
    pub path: PathBuf,
}

/// Changes whenever the content of a file does.
pub fn stamp(file: &File) -> io::Result<String> {
    let m = file.metadata()?;
    let (seconds, part) = (m.mtime(), m.mtime_nsec());
    Ok(format!("{:x}-{seconds:x}-{part:x}-{:x}", m.ino(), m.size()))
}

fn plain(path: &Path) -> io::Result<()> {
    let fine = path.components().all(|c| matches!(c, Component::Normal(_)));
    match fine && path.components().next().is_some() {
        true => Ok(()),
        false => Err(io::Error::other("this path leaves the projects folder")),
    }
}

impl Folder {
    pub fn open(path: &Path) -> io::Result<Self> {
        let flags = OFlag::O_DIRECTORY | OFlag::O_CLOEXEC | OFlag::O_PATH;
        let root = open(path, flags, Mode::empty())?;
        Ok(Self {
            root,
            path: path.into(),
        })
    }

    fn at(&self, path: &Path, flags: OFlag) -> io::Result<OwnedFd> {
        plain(path)?;
        let flags = flags | OFlag::O_CLOEXEC | OFlag::O_NOFOLLOW;
        let through = OFlag::O_PATH | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC | OFlag::O_NOFOLLOW;
        // One name at a time, because only the last name of a path is checked for a link.
        // openat2 could do it at once, but systemd refuses that with RestrictSUIDSGID.
        let mut names: Vec<_> = path.iter().collect();
        let last = names.pop().unwrap_or_default();
        let mut folder = self.root.try_clone()?;
        for name in names {
            folder = openat(&folder, name, through, Mode::empty())?;
        }
        Ok(openat(&folder, last, flags, Mode::empty())?)
    }

    /// Opens a plain file. A pipe that a script left cannot make this wait.
    pub fn read(&self, path: &Path) -> io::Result<File> {
        let file = File::from(self.at(path, OFlag::O_RDONLY | OFlag::O_NONBLOCK)?);
        match file.metadata()?.is_file() {
            true => Ok(file),
            false => Err(io::Error::other("this is not a plain file")),
        }
    }

    pub fn stamp(&self, path: &Path) -> io::Result<String> {
        stamp(&self.read(path)?)
    }

    /// The folder that a path is in, and its last name.
    fn parent<'a>(&self, path: &'a Path) -> io::Result<(OwnedFd, &'a Path)> {
        plain(path)?;
        let name = Path::new(path.file_name().unwrap_or_default());
        let folder = path.parent().unwrap_or(Path::new(""));
        let folder = match folder.as_os_str().is_empty() {
            true => self.root.try_clone()?,
            false => self.at(folder, OFlag::O_PATH | OFlag::O_DIRECTORY)?,
        };
        Ok((folder, name))
    }

    /// Gives a file a second name that keeps this content when the first name gets another.
    /// Blender always saves to a new file, so this costs no space.
    pub fn second_name(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.remove(to)?;
        let ((a, old), (b, new)) = (self.parent(from)?, self.parent(to)?);
        if linkat(&a, old, &b, new, LinkatFlags::empty()).is_ok() {
            return Ok(());
        }
        // Some file systems have no second names
        self.write(to, &mut self.read(from)?)
    }

    pub fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let ((a, old), (b, new)) = (self.parent(from)?, self.parent(to)?);
        Ok(renameat(&a, old, &b, new)?)
    }

    /// Writes a file that is complete or not there.
    pub fn write(&self, path: &Path, from: &mut dyn Read) -> io::Result<()> {
        let (folder, name) = self.parent(path)?;
        let new = PathBuf::from(format!(".{}.new", name.display()));
        let _ = unlinkat(&folder, &new, UnlinkatFlags::NoRemoveDir);
        let flags = OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_NOFOLLOW;
        let mode = Mode::S_IRUSR | Mode::S_IWUSR;
        let mut out = File::from(openat(&folder, &new, flags | OFlag::O_CLOEXEC, mode)?);
        let written = io::copy(from, &mut out).and_then(|_| out.sync_all());
        if let Err(error) = written {
            let _ = unlinkat(&folder, &new, UnlinkatFlags::NoRemoveDir);
            return Err(error);
        }
        Ok(renameat(&folder, &new, &folder, name)?)
    }

    /// Removes a file. It is fine if there is none.
    pub fn remove(&self, path: &Path) -> io::Result<()> {
        let (folder, name) = match self.parent(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            other => other?,
        };
        match unlinkat(&folder, name, UnlinkatFlags::NoRemoveDir) {
            Ok(()) | Err(nix::Error::ENOENT) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn make_folder(&self, path: &Path) -> io::Result<()> {
        plain(path)?;
        let mut so_far = PathBuf::new();
        for part in path.components() {
            so_far.push(part);
            let (folder, name) = self.parent(&so_far)?;
            match nix::sys::stat::mkdirat(&folder, name, Mode::S_IRWXU) {
                Ok(()) | Err(nix::Error::EEXIST) => {}
                Err(error) => return Err(error.into()),
            }
        }
        self.at(path, OFlag::O_PATH | OFlag::O_DIRECTORY).map(drop)
    }

    /// Names in a folder, with whether each is a folder itself. Links are left out.
    fn names(&self, path: &Path) -> io::Result<Vec<(String, bool)>> {
        let flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY;
        let fd = match path.as_os_str().is_empty() {
            true => openat(&self.root, ".", flags | OFlag::O_CLOEXEC, Mode::empty())?,
            false => self.at(path, flags)?,
        };
        let mut names = Vec::new();
        for entry in Dir::from_fd(fd)?.iter() {
            let entry = entry?;
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            let kind = entry.file_type();
            if name.starts_with('.') || !matches!(kind, Some(Type::File | Type::Directory)) {
                continue;
            }
            names.push((name.to_string(), kind == Some(Type::Directory)));
        }
        names.sort();
        Ok(names)
    }

    /// Every project, by its path without ".blend".
    pub fn projects(&self) -> io::Result<Vec<String>> {
        let mut found = Vec::new();
        self.look_in(Path::new(""), DEEPEST, &mut found)?;
        Ok(found)
    }

    fn look_in(&self, folder: &Path, deeper: usize, found: &mut Vec<String>) -> io::Result<()> {
        for (name, is_folder) in self.names(folder)? {
            if found.len() >= MOST_PROJECTS {
                break;
            }
            let path = folder.join(&name);
            if is_folder {
                if deeper > 0 && name != RENDERS {
                    // One folder that cannot be read does not hide the others
                    let _ = self.look_in(&path, deeper - 1, found);
                }
            } else if let Some(project) = path.to_str().and_then(|p| p.strip_suffix(".blend"))
                && is_project(project)
            {
                found.push(project.to_string());
            }
        }
        Ok(())
    }
}

/// Whether this can be the name of a project: a path in the folder, nothing hidden, and
/// nothing that could be taken for an option.
pub fn is_project(name: &str) -> bool {
    name.len() <= 200
        && !name.chars().any(char::is_control)
        && name.split('/').count() <= DEEPEST + 1
        && name.split('/').all(|part| {
            !part.is_empty() && !part.starts_with(['.', '-', ' ']) && !part.ends_with(' ')
        })
        && !name.starts_with("renders/")
}

pub fn file_of(project: &str) -> PathBuf {
    PathBuf::from(format!("{project}.blend"))
}

/// The name that a job works on, beside the project, so that paths in it stay right.
pub fn work_file(project: &str, job: u64) -> PathBuf {
    let file = file_of(project);
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    file.with_file_name(format!(".job-{job}-{name}"))
}

/// Makes `~/blender` lead to the projects folder, unless something has that name.
pub fn link_from_home(home: &Path, folder: &Path) {
    let link = home.join("blender");
    if !link.exists() && !link.is_symlink() {
        let _ = std::os::unix::fs::symlink(folder, link);
    }
}

/// Removes a folder with all that is in it. Links in it are removed and not followed.
pub fn remove_all(folder: &Folder, path: &Path) -> io::Result<()> {
    let (parent, name) = folder.parent(path)?;
    remove_in(&parent, name)
}

fn remove_in(parent: &OwnedFd, name: &Path) -> io::Result<()> {
    match unlinkat(parent, name, UnlinkatFlags::NoRemoveDir) {
        Ok(()) | Err(nix::Error::ENOENT) => return Ok(()),
        Err(nix::Error::EISDIR | nix::Error::EPERM) => {}
        Err(error) => return Err(error.into()),
    }
    let flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
    let inside = openat(parent, name, flags, Mode::empty())?;
    let list = Dir::from_fd(inside.as_fd().try_clone_to_owned()?)?
        .iter()
        .filter_map(|entry| Some(entry.ok()?.file_name().to_owned()))
        .collect::<Vec<_>>();
    for entry in list {
        let entry = entry.to_string_lossy().into_owned();
        if entry != "." && entry != ".." {
            remove_in(&inside, Path::new(&entry))?;
        }
    }
    Ok(unlinkat(parent, name, UnlinkatFlags::RemoveDir)?)
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::symlink};

    use super::*;
    use crate::testing::temp_dir;

    fn text(folder: &Folder, path: &str) -> io::Result<String> {
        let mut text = String::new();
        folder.read(Path::new(path))?.read_to_string(&mut text)?;
        Ok(text)
    }

    /// A projects folder beside a file that must never be touched.
    fn beside_a_secret() -> (PathBuf, Folder) {
        let dir = temp_dir();
        fs::write(dir.join("secret"), "secret").unwrap();
        fs::create_dir_all(dir.join("work/film")).unwrap();
        fs::write(dir.join("work/robot.blend"), "one").unwrap();
        let folder = Folder::open(&dir.join("work")).unwrap();
        (dir, folder)
    }

    #[test]
    fn links_are_never_followed() {
        let (dir, folder) = beside_a_secret();
        symlink("../secret", dir.join("work/a.blend")).unwrap();
        symlink("..", dir.join("work/up")).unwrap();
        symlink(&dir, dir.join("work/out")).unwrap();
        for path in ["a.blend", "up/secret", "out/secret", "../secret"] {
            assert!(folder.read(Path::new(path)).is_err(), "{path}");
        }
        let into = |path: &str| folder.write(Path::new(path), &mut &b"new"[..]);
        for path in ["up/secret", "out/secret", "../secret", "/tmp/x", ""] {
            assert!(into(path).is_err(), "{path}");
            assert!(folder.remove(Path::new(path)).is_err(), "{path}");
            assert!(folder.make_folder(Path::new(path)).is_err(), "{path}");
        }
        // Writing over a link takes its place and leaves alone what it leads to
        into("a.blend").unwrap();
        assert_eq!(text(&folder, "a.blend").unwrap(), "new");
        symlink("../../secret", dir.join("work/film/l")).unwrap();
        symlink("../..", dir.join("work/film/m")).unwrap();
        remove_all(&folder, Path::new("film")).unwrap();
        assert!(!dir.join("work/film").exists());
        assert_eq!(fs::read_to_string(dir.join("secret")).unwrap(), "secret");
    }

    #[test]
    fn a_pipe_is_refused_and_does_not_make_anyone_wait() {
        let (dir, folder) = beside_a_secret();
        nix::unistd::mkfifo(&dir.join("work/pipe.blend"), Mode::S_IRWXU).unwrap();
        assert!(folder.read(Path::new("pipe.blend")).is_err());
        assert!(folder.read(Path::new("film")).is_err());
        assert_eq!(folder.projects().unwrap(), ["robot"]);
    }

    #[test]
    fn a_second_name_keeps_the_old_content() {
        let (_dir, folder) = beside_a_secret();
        let (first, second) = (Path::new("robot.blend"), Path::new("film/old.blend"));
        let before = folder.stamp(first).unwrap();
        folder.second_name(first, second).unwrap();
        assert_eq!(folder.stamp(second).unwrap(), before);
        folder.write(first, &mut &b"two"[..]).unwrap();
        assert_ne!(folder.stamp(first).unwrap(), before);
        assert_eq!(text(&folder, "film/old.blend").unwrap(), "one");
        assert_eq!(text(&folder, "robot.blend").unwrap(), "two");
        folder.rename(second, first).unwrap();
        assert_eq!(text(&folder, "robot.blend").unwrap(), "one");
        folder.remove(second).unwrap();
        folder.remove(Path::new("no/such")).unwrap();
        folder.make_folder(Path::new("a/b")).unwrap();
        folder.make_folder(Path::new("a/b")).unwrap();
        assert!(folder.path.join("a/b").is_dir());
    }

    #[test]
    fn projects_are_found_in_folders_too() {
        let (dir, folder) = beside_a_secret();
        for file in [
            "film/shot 1.blend",
            "film/notes.txt",
            ".hidden.blend",
            "robot.blend1",
            "renders/x.blend",
            "a/b/c/d/e/deep.blend",
            "a/b/c/d/e/f/deeper.blend",
        ] {
            let file = dir.join("work").join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        assert_eq!(
            folder.projects().unwrap(),
            ["a/b/c/d/e/deep", "film/shot 1", "robot"]
        );
        for good in ["robot", "film/shot 1", "Zoë"] {
            assert!(is_project(good), "{good}");
        }
        for bad in [
            "",
            "/etc/x",
            "../x",
            "a//b",
            ".x",
            "a/.x",
            "-x",
            "a\nb",
            "renders/x",
            "a ",
        ] {
            assert!(!is_project(bad), "{bad:?}");
        }
        assert_eq!(
            work_file("film/shot 1", 7),
            Path::new("film/.job-7-shot 1.blend")
        );
    }

    #[test]
    fn the_link_in_the_home_folder_never_replaces_anything() {
        let home = temp_dir();
        link_from_home(&home, Path::new("/var/lib/x"));
        assert_eq!(
            fs::read_link(home.join("blender")).unwrap(),
            Path::new("/var/lib/x")
        );
        link_from_home(&home, Path::new("/other"));
        assert_eq!(
            fs::read_link(home.join("blender")).unwrap(),
            Path::new("/var/lib/x")
        );
    }
}
