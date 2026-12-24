//! Arch Linux and what is made from it.

use std::collections::HashMap;

use super::{Manager, Package, Waiting, ask, some};
use crate::defaults;

pub struct Pacman;

impl Manager for Pacman {
    fn name(&self) -> &'static str {
        "pacman"
    }

    fn install(&self) -> &'static str {
        "sudo pacman -Syu"
    }

    /// Fetching the lists alone and installing one package later breaks things on Arch, so
    /// both belong together.
    fn refresh(&self) -> &'static str {
        "sudo pacman -Syu"
    }

    fn marks_security(&self) -> bool {
        false
    }

    fn lists(&self) -> &'static [&'static str] {
        &["var/lib/pacman/sync"]
    }

    fn installed(&self) -> &'static [&'static str] {
        &["var/lib/pacman/local", "etc/pacman.conf"]
    }

    fn waiting(&self) -> Result<Waiting, String> {
        let output = ask("pacman", &["-Qu"], defaults::UPDATES_TIME)?;
        // It ends with 1 when there is nothing, and says nothing then.
        if output.code == Some(1) && output.errors.trim().is_empty() {
            return Ok(Waiting::default());
        }
        let mut waiting = planned(&output.good("pacman")?);
        if waiting.packages.is_empty() {
            return Ok(waiting);
        }
        let mut args = vec!["-Si"];
        args.extend(waiting.packages.iter().map(|one| &*one.name));
        let shown = ask("pacman", &args, defaults::UPDATES_TIME)?.text;
        describe(&mut waiting.packages, &shown);
        Ok(waiting)
    }

    /// Its packages come without notes about what changed.
    fn notes(&self, _: &str, _: Option<&str>, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
}

/// `bash 5.3.3-1 -> 5.3.9-1`, with `[ignored]` after what the settings leave out
fn planned(answer: &str) -> Waiting {
    let mut waiting = Waiting::default();
    for line in answer.lines() {
        match line.split(' ').collect::<Vec<_>>()[..] {
            [name, old, "->", new] => waiting.packages.push(Package {
                name: name.into(),
                old: Some(old.into()),
                new: new.into(),
                ..Package::default()
            }),
            [_, _, "->", _, _] => waiting.held += 1,
            _ => {}
        }
    }
    waiting
}

/// Adds what `pacman -Si` says about each package.
fn describe(packages: &mut [Package], shown: &str) {
    let mut found: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    for block in shown.split("\n\n") {
        let lines = block.lines().filter_map(|line| line.split_once(" : "));
        let fields: HashMap<_, _> = lines.map(|(name, value)| (name.trim(), value)).collect();
        if let Some(name) = fields.get("Name") {
            // The first place that has a package is the one it comes from.
            found.entry(name).or_insert(fields);
        }
    }
    for package in packages {
        let Some(fields) = found.get(&*package.name) else {
            continue;
        };
        let field = |name: &str| fields.get(name).copied().unwrap_or_default();
        package.title = field("Description").into();
        package.homepage = some(field("URL"));
        package.size = bytes(field("Download Size"));
    }
}

/// `12.34 MiB` in bytes
fn bytes(text: &str) -> Option<u64> {
    let (number, unit) = text.split_once(' ')?;
    let steps = ["B", "KiB", "MiB", "GiB"].iter().position(|u| *u == unit)?;
    let number: f64 = number.parse().ok()?;
    Some((number * 1024_f64.powi(steps as i32)) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_waits_and_describes_it() {
        let mut waiting =
            planned("bash 5.3.3-1 -> 5.3.9-1\nlinux 6.17-1 -> 6.18-1 [ignored]\nnano 8-1 -> 9-1\n");
        assert_eq!((waiting.packages.len(), waiting.held), (2, 1));
        let shown = "\
Repository      : core
Name            : bash
Description     : The GNU shell : and more
URL             : https://example.org/bash
Download Size   : 1.50 MiB

Repository      : other
Name            : bash
Description     : Another one
";
        describe(&mut waiting.packages, shown);
        let [bash, nano] = &waiting.packages[..] else {
            panic!("{waiting:?}")
        };
        assert_eq!(bash.old.as_deref(), Some("5.3.3-1"));
        assert_eq!(bash.new, "5.3.9-1");
        assert_eq!(bash.title, "The GNU shell : and more");
        assert_eq!(bash.homepage.as_deref(), Some("https://example.org/bash"));
        assert_eq!(bash.size, Some(1_572_864));
        assert_eq!((&*nano.title, nano.size), ("", None));
        assert_eq!(bytes("231.00 B"), Some(231));
        assert_eq!(bytes("2.00 KiB"), Some(2048));
        assert_eq!(bytes("much"), None);
    }
}
