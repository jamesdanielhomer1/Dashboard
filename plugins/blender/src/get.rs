//! `sudo mainlib-blender get`: fetches the official Blender into /opt, for servers without one.
//! The program of the plugin has no network, so a person runs this in a terminal.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const SITE: &str = "https://download.blender.org/release";

/// The packages that Blender needs, on the kinds of Linux that have these programs. The last
/// ones let EEVEE draw without a graphics card.
const INSTALL: [(&str, &str); 4] = [
    (
        "apt-get",
        "apt-get install libx11-6 libxrender1 libxfixes3 libxi6 libxkbcommon0 libsm6 libice6 \
         libxext6 libgl1 libegl1 libgl1-mesa-dri",
    ),
    (
        "dnf",
        "dnf install libX11 libXrender libXfixes libXi libxkbcommon libSM libICE libXext \
         mesa-libGL mesa-libEGL mesa-dri-drivers",
    ),
    (
        "pacman",
        "pacman -S libx11 libxrender libxfixes libxi libxkbcommon libsm libice libxext mesa",
    ),
    (
        "zypper",
        "zypper install libX11-6 libXrender1 libXfixes3 libXi6 libxkbcommon0 libSM6 libICE6 \
         libXext6 Mesa-libGL1 Mesa-libEGL1 Mesa-dri",
    ),
];

fn missing_libraries(ldd: &str) -> Vec<&str> {
    let missing = ldd.lines().filter(|line| line.contains("not found"));
    let mut names: Vec<_> = missing
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    names.sort();
    names.dedup();
    names
}

pub fn command(version: &str) -> Result<(), String> {
    if !nix::unistd::geteuid().is_root() {
        return Err("Run it with sudo, because Blender goes in /opt.".into());
    }
    if std::env::consts::ARCH != "x86_64" {
        return Err(
            "The makers of Blender only offer it for 64-bit Intel and AMD processors on Linux. \
             Install it another way, in /opt or /usr."
                .into(),
        );
    }
    println!("Fetching Blender {version} from {SITE}. It is about 400 MB.");
    let program = get(version, SITE, Path::new("/opt"))?;
    println!("Blender is at {}.", program.display());
    let needs = run("ldd", &[&program.to_string_lossy()])?;
    let missing = missing_libraries(&needs);
    if !missing.is_empty() {
        println!(
            "It needs libraries that are not here: {}.",
            missing.join(", ")
        );
        let has = |name: &str| run("sh", &["-c", &format!("command -v {name}")]).is_ok();
        match INSTALL.iter().find(|(tool, _)| has(tool)) {
            Some((_, command)) => println!("Install them with:\n  sudo {command}"),
            None => println!("Install the packages of your Linux that have them."),
        }
    }
    println!("On the Blender page, press Check again under Settings.");
    Ok(())
}

fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("{program} could not be started: {e}"))?;
    match output.status.success() {
        true => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        false => Err(format!("{program} did not work.")),
    }
}

/// The part of a version that names its folder on the site: 5.3 for 5.3.1.
fn series(version: &str) -> Option<String> {
    let numbers: Vec<_> = version.split('.').collect();
    let fine = numbers.len() == 3
        && numbers
            .iter()
            .all(|n| !n.is_empty() && n.len() < 4 && n.bytes().all(|b| b.is_ascii_digit()));
    fine.then(|| numbers[..2].join("."))
}

fn get(version: &str, site: &str, into: &Path) -> Result<PathBuf, String> {
    let series = series(version).ok_or("Say the whole version, such as 5.3.1.")?;
    let name = format!("blender-{version}-linux-x64");
    let place = into.join(&name);
    if place.join("blender").is_file() {
        return Ok(place.join("blender"));
    }
    // Beside its place, so that it appears there whole or not at all
    let work = into.join(format!(".{name}.new"));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let done = fetch(version, &format!("{site}/Blender{series}"), &name, &work);
    let done = done.and_then(|()| {
        fs::rename(work.join(&name), &place).map_err(|e| format!("{}: {e}", place.display()))
    });
    let _ = fs::remove_dir_all(&work);
    done.map(|()| place.join("blender"))
}

fn fetch(version: &str, from: &str, name: &str, work: &Path) -> Result<(), String> {
    let archive = format!("{name}.tar.xz");
    let (file, sums) = (work.join(&archive), work.join("sums"));
    let (file, sums) = (file.to_string_lossy(), sums.to_string_lossy());
    let protocol = format!("={}", from.split(':').next().unwrap_or_default());
    let load = |url: &str, to: &str| {
        run(
            "curl",
            &["--proto", &protocol, "-fL", "--progress-bar", "-o", to, url],
        )
    };
    load(&format!("{from}/blender-{version}.sha256"), &sums)?;
    load(&format!("{from}/{archive}"), &file)?;
    let sums = fs::read_to_string(&*sums).map_err(|e| e.to_string())?;
    let wanted = sums.lines().find_map(|line| {
        let (sum, of) = line.split_once(char::is_whitespace)?;
        (of.trim().trim_start_matches('*') == archive).then(|| sum.to_lowercase())
    });
    let wanted = wanted.ok_or("The site does not say what the file must look like.")?;
    let got = run("sha256sum", &[&file])?;
    if got.split_whitespace().next() != Some(&wanted) {
        return Err("The file is not what its makers say it is, so it was thrown away.".into());
    }
    let work = work.to_string_lossy();
    let options = ["--no-same-owner", "--no-same-permissions", "-xJf"];
    run("tar", &[&options[..], &[&file, "-C", &work]].concat())?;
    match Path::new(&*work).join(name).join("blender").is_file() {
        true => Ok(()),
        false => Err("There is no Blender in the file.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    #[test]
    fn a_version_names_its_folder() {
        assert_eq!(series("5.3.1").as_deref(), Some("5.3"));
        for bad in ["5.3", "5.3.x", "../../1", "5..1", "5.3.1.2", ""] {
            assert_eq!(series(bad), None, "{bad}");
        }
    }

    #[test]
    fn missing_libraries_are_named_once() {
        let ldd = "\tlibX11.so.6 => not found\n\tlibc.so.6 => /lib/libc.so.6 (0x1)\n\
                   \tlibGL.so.1 => not found\n\tlibX11.so.6 => not found\n";
        assert_eq!(missing_libraries(ldd), ["libGL.so.1", "libX11.so.6"]);
    }

    /// A site in a folder, with a small archive in the place of Blender.
    fn site() -> (PathBuf, String) {
        let dir = temp_dir();
        let from = dir.join("Blender5.3");
        let name = "blender-5.3.1-linux-x64";
        fs::create_dir_all(from.join(name)).unwrap();
        fs::write(from.join(name).join("blender"), "program").unwrap();
        let path = |name: &str| from.join(name).to_string_lossy().into_owned();
        let archive = path(&format!("{name}.tar.xz"));
        run("tar", &["-cJf", &archive, "-C", &path("."), name]).unwrap();
        let sum = run("sha256sum", &[&archive]).unwrap();
        let sum = sum.split(' ').next().unwrap();
        let other = "0".repeat(64);
        let text = format!("{other}  blender-5.3.1-windows-x64.zip\n{sum}  {name}.tar.xz\n");
        fs::write(from.join("blender-5.3.1.sha256"), text).unwrap();
        let address = format!("file://{}", dir.display());
        (dir, address)
    }

    #[test]
    fn a_checked_blender_comes_whole() {
        let (_dir, address) = site();
        let into = temp_dir();
        let program = get("5.3.1", &address, &into).unwrap();
        assert_eq!(fs::read_to_string(&program).unwrap(), "program");
        assert_eq!(fs::read_dir(&into).unwrap().count(), 1);
        // It is there already, so nothing is fetched
        assert_eq!(get("5.3.1", "file:///no/site", &into).unwrap(), program);
    }

    #[test]
    fn a_wrong_file_is_thrown_away() {
        let (dir, address) = site();
        let into = temp_dir();
        let sums = dir.join("Blender5.3/blender-5.3.1.sha256");
        let good = fs::read_to_string(&sums).unwrap();
        fs::write(&sums, good.replace("linux", "macos")).unwrap();
        assert!(get("5.3.1", &address, &into).is_err());
        fs::write(
            &sums,
            format!("{}  blender-5.3.1-linux-x64.tar.xz", "0".repeat(64)),
        )
        .unwrap();
        let error = get("5.3.1", &address, &into).unwrap_err();
        assert!(error.contains("thrown away"), "{error}");
        assert_eq!(fs::read_dir(&into).unwrap().count(), 0);
        assert!(get("5.3.2", &address, &into).is_err());
    }
}
