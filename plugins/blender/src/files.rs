//! What the plugin keeps for itself in the home folder, where scripts in Blender cannot reach
//! it: jobs, logs, scenes for the page, and earlier versions of projects.

use std::{
    env, fs,
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Serialize, de::DeserializeOwned};

#[derive(Clone)]
pub struct Files {
    pub home: PathBuf,
    /// Everything here is of the plugin.
    pub state: PathBuf,
    pub settings: PathBuf,
}

/// Milliseconds since 1970.
pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_millis() as u64)
}

pub fn make_folder(folder: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
}

/// Writes a file only its owner can read. It is complete or it is not there.
pub fn write(file: &Path, text: &str) -> io::Result<()> {
    copy(&mut text.as_bytes(), file)
}

/// The same for the content of another file.
pub fn copy(from: &mut dyn Read, to: &Path) -> io::Result<()> {
    if let Some(folder) = to.parent() {
        make_folder(folder)?;
    }
    let mut name = to.as_os_str().to_owned();
    name.push(".new");
    let new = PathBuf::from(name);
    let mut out = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)?;
    let written = io::copy(from, &mut out).and_then(|_| out.sync_all());
    match written {
        Ok(()) => fs::rename(new, to),
        Err(error) => {
            let _ = fs::remove_file(new);
            Err(error)
        }
    }
}

pub fn save(file: &Path, value: &impl Serialize) -> io::Result<()> {
    write(file, &serde_json::to_string(value)?)
}

pub fn load<T: DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

/// A short name for a project, the same every time and safe as the name of a file.
pub fn short(name: &str) -> String {
    let mut sum: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for byte in name.bytes() {
        sum = (sum ^ u128::from(byte)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    format!("{sum:032x}")
}

/// Bytes as text, in the form that browsers read (base 64).
pub fn as_text(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let three = [
            part[0],
            part.get(1).copied().unwrap_or(0),
            part.get(2).copied().unwrap_or(0),
        ];
        let number = u32::from_be_bytes([0, three[0], three[1], three[2]]);
        for i in 0..4 {
            match i <= part.len() {
                true => text.push(LETTERS[(number >> (18 - 6 * i) & 63) as usize] as char),
                false => text.push('='),
            }
        }
    }
    text
}

/// Up to `most` bytes of a file from a place in it, and its whole size.
pub fn piece(file: &mut fs::File, from: u64, most: u64) -> io::Result<(Vec<u8>, u64)> {
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes)?;
    Ok((bytes, size))
}

impl Files {
    pub fn of_this_person() -> Result<Self, String> {
        let home = env::var_os("HOME").ok_or("HOME is not set")?;
        let home = PathBuf::from(home);
        let files = Self {
            state: home.join(".local/state/mainlib/blender"),
            settings: home.join(".config/mainlib/blender.yaml"),
            home,
        };
        make_folder(&files.state).map_err(|e| format!("{}: {e}", files.state.display()))?;
        Ok(files)
    }

    pub fn job(&self, id: u64) -> PathBuf {
        self.state.join("jobs").join(format!("{id}.json"))
    }

    pub fn log(&self, id: u64) -> PathBuf {
        self.job(id).with_extension("log")
    }

    pub fn scene(&self, project: &str) -> PathBuf {
        self.state.join("scenes").join(short(project))
    }

    pub fn versions(&self, project: &str) -> PathBuf {
        self.state.join("versions").join(short(project))
    }

    pub fn socket(&self) -> PathBuf {
        self.state.join("agents.sock")
    }

    pub fn add_to_log(&self, id: u64, text: &str) {
        let file = self.log(id);
        let _ = file.parent().map(make_folder);
        let open = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(file);
        // A log that cannot be written is no reason to stop a render
        let _ = open.and_then(|mut file| writeln!(file, "{text}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn bytes_become_the_text_that_browsers_read() {
        for (bytes, text) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(as_text(bytes.as_bytes()), text);
        }
        assert_eq!(as_text(&[255, 254, 253]), "//79");
    }

    #[test]
    fn short_names_are_known_and_different() {
        // From the authors of this sum, FNV-1a with 128 bits
        assert_eq!(short(""), "6c62272e07bb014262b821756295c58d");
        assert_eq!(short("a"), "d228cb696f1a8caf78912b704e4a8964");
        assert_ne!(short("a/b"), short("ab"));
    }

    #[test]
    fn a_file_comes_in_pieces() {
        let file = temp_dir().join("deep/x");
        write(&file, "abcdefg").unwrap();
        let mut open = fs::File::open(&file).unwrap();
        assert_eq!(piece(&mut open, 2, 3).unwrap(), (b"cde".to_vec(), 7));
        assert_eq!(piece(&mut open, 5, 3).unwrap(), (b"fg".to_vec(), 7));
        assert_eq!(piece(&mut open, 9, 3).unwrap(), (Vec::new(), 7));
    }
}
