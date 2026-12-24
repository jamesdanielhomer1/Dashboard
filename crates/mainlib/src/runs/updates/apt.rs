//! Debian, Ubuntu and what is made from them.

use std::collections::HashMap;

use super::{Manager, Package, Waiting, ask, flow, some};
use crate::defaults;

pub struct Apt;

impl Manager for Apt {
    fn name(&self) -> &'static str {
        "apt"
    }

    fn install(&self) -> &'static str {
        "sudo apt upgrade"
    }

    fn refresh(&self) -> &'static str {
        "sudo apt update"
    }

    fn marks_security(&self) -> bool {
        true
    }

    fn lists(&self) -> &'static [&'static str] {
        &[
            "var/lib/apt/lists",
            "var/lib/apt/periodic/update-success-stamp",
        ]
    }

    fn installed(&self) -> &'static [&'static str] {
        &["var/lib/dpkg/status", "etc/apt/preferences.d"]
    }

    fn waiting(&self) -> Result<Waiting, String> {
        // The same as `apt upgrade`, as a rehearsal. It needs no rights and changes nothing.
        let plan = ["-s", "--with-new-pkgs", "upgrade"];
        let plan = ask("apt-get", &plan, defaults::UPDATES_TIME)?.good("apt-get")?;
        let mut waiting = Waiting {
            packages: plan.lines().filter_map(planned).collect(),
            held: held(&plan),
        };
        if waiting.packages.is_empty() {
            return Ok(waiting);
        }
        let names: Vec<_> = waiting
            .packages
            .iter()
            .map(|one| format!("{}={}", one.name, one.new))
            .collect();
        let mut args = vec!["show"];
        args.extend(names.iter().map(|name| &**name));
        // A package without a description is still an update, so what is missing stays empty.
        let shown = ask("apt-cache", &args, defaults::UPDATES_TIME)?.text;
        describe(&mut waiting.packages, &shown);
        Ok(waiting)
    }

    fn notes(&self, name: &str, old: Option<&str>, new: &str) -> Result<Option<String>, String> {
        let which = format!("{name}={new}");
        let args = ["-qq", "changelog", &which];
        let text = ask("apt-get", &args, defaults::NOTES_TIME)?.good("apt-get")?;
        Ok(since(&text, |version| {
            let Some(old) = old else { return false };
            let args = ["--compare-versions", version, "le", old];
            let answer = ask("dpkg", &args, defaults::COMMAND_TIME);
            answer.is_ok_and(|output| output.code == Some(0))
        }))
    }
}

/// `Inst passwd [1:4.13] (1:4.14 Ubuntu:24.04/noble-security [amd64])`
fn planned(line: &str) -> Option<Package> {
    let line = line.strip_prefix("Inst ")?;
    let (before, inside) = line.split_once(" (")?;
    let (name, old) = match before.split_once(" [") {
        Some((name, old)) => (name, Some(old.trim_end_matches(']').to_string())),
        None => (before, None),
    };
    let (new, from) = inside.split_once(' ').unwrap_or((inside, ""));
    Some(Package {
        name: name.trim().into(),
        old,
        new: new.trim_end_matches(')').into(),
        security: from.to_lowercase().contains("security"),
        ..Package::default()
    })
}

/// `6 upgraded, 0 newly installed, 0 to remove and 3 not upgraded.`
fn held(plan: &str) -> u64 {
    let line = plan.lines().find_map(|line| {
        let line = line.strip_suffix(" not upgraded.")?;
        line.rsplit(' ').next()?.parse().ok()
    });
    line.unwrap_or(0)
}

/// Adds what `apt-cache show` says about each package.
fn describe(packages: &mut [Package], shown: &str) {
    let mut found = HashMap::new();
    for block in shown.split("\n\n") {
        let mut fields: HashMap<&str, &str> = HashMap::new();
        let mut about = Vec::new();
        let mut in_about = false;
        for line in block.lines() {
            // One space sets every line in; more than that is meant.
            if let Some(rest) = line.strip_prefix(' ') {
                if in_about {
                    about.push(rest);
                }
                continue;
            }
            let (name, value) = line.split_once(':').unwrap_or((line, ""));
            in_about = name == "Description" || name.starts_with("Description-en");
            fields.insert(if in_about { "title" } else { name }, value.trim());
        }
        let field = |name: &str| fields.get(name).copied().unwrap_or_default();
        let key = (field("Package").to_string(), field("Version").to_string());
        found.entry(key).or_insert_with(|| Package {
            title: field("title").into(),
            about: flow(&about),
            homepage: some(field("Homepage")),
            size: field("Size").parse().ok(),
            ..Package::default()
        });
    }
    for package in packages {
        let name = package.name.split(':').next().unwrap_or_default();
        if let Some(one) = found.get(&(name.to_string(), package.new.clone())) {
            package.title.clone_from(&one.title);
            package.about.clone_from(&one.about);
            package.homepage.clone_from(&one.homepage);
            package.size = one.size;
        }
    }
}

/// The parts of a change log that are newer than what is installed, newest first.
fn since(text: &str, is_old: impl Fn(&str) -> bool) -> Option<String> {
    let mut notes = String::new();
    let mut parts = 0;
    let mut inside = false;
    for line in text.lines() {
        // `nginx (1.28.0-2) unstable; urgency=medium`
        let starts = !line.starts_with(' ') && line.contains("; urgency=");
        if starts {
            let version = line.split(['(', ')']).nth(1)?;
            if parts == defaults::MOST_VERSIONS || is_old(version) {
                break;
            }
            parts += 1;
            inside = true;
            notes.push_str(&format!("{version}\n"));
        } else if inside && !line.starts_with(" -- ") {
            notes.push_str(line.trim_end());
            notes.push('\n');
        }
    }
    while notes.contains("\n\n\n") {
        notes = notes.replace("\n\n\n", "\n\n");
    }
    // Entries begin with an empty line, which says nothing after the version.
    some(&notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "\
Reading package lists...
The following packages will be upgraded:
  libc6 nano
2 upgraded, 1 newly installed, 0 to remove and 3 not upgraded.
Inst libc6:i386 [2.39-0ubuntu8.13] (2.39-0ubuntu8.14 Ubuntu:24.04/noble-updates, Ubuntu:24.04/noble-security [i386]) [x:i386 ]
Conf libc6:i386 (2.39-0ubuntu8.14 Ubuntu:24.04/noble-updates [i386])
Inst nano [7.2-2] (7.2-3 Debian:13.1/stable [amd64])
Inst linux-image-6.8.0-101-generic (6.8.0-101.101 Debian-Security:13/stable-security [amd64])
";

    #[test]
    fn reads_the_plan() {
        let packages: Vec<_> = PLAN.lines().filter_map(planned).collect();
        let short: Vec<_> = packages
            .iter()
            .map(|p| (&*p.name, p.old.as_deref(), &*p.new, p.security))
            .collect();
        let expected = [
            (
                "libc6:i386",
                Some("2.39-0ubuntu8.13"),
                "2.39-0ubuntu8.14",
                true,
            ),
            ("nano", Some("7.2-2"), "7.2-3", false),
            ("linux-image-6.8.0-101-generic", None, "6.8.0-101.101", true),
        ];
        assert_eq!(short, expected);
        assert_eq!(held(PLAN), 3);
        assert_eq!(held("nothing"), 0);
    }

    #[test]
    fn takes_the_words_of_the_package() {
        let shown = "\
Package: nano
Version: 7.2-2
Size: 1
Description-en: the old one

Package: nano
Architecture: amd64
Version: 7.2-3
Size: 281234
Depends: libc6,
 libncursesw6
Description-en: small, friendly text editor
 GNU nano is an easy-to-use text editor.
 It has:
  * colours
  * search
 .
 It is small.
Description-md5: 04397a7cc45e02bc3a9900a7fbed769c
Homepage: https://www.nano-editor.org/

Package: libc6
Version: 2.39-0ubuntu8.14
Description: GNU C Library
Homepage:
";
        let mut packages: Vec<_> = PLAN.lines().filter_map(planned).collect();
        describe(&mut packages, shown);
        let [libc, nano, kernel] = &packages[..] else {
            panic!("{packages:?}")
        };
        assert_eq!(nano.title, "small, friendly text editor");
        assert_eq!(
            nano.about,
            "GNU nano is an easy-to-use text editor. It has:\n* colours\n* search\n\nIt is small."
        );
        assert_eq!(nano.size, Some(281_234));
        assert_eq!(
            nano.homepage.as_deref(),
            Some("https://www.nano-editor.org/")
        );
        assert_eq!((&*libc.title, &*libc.about), ("GNU C Library", ""));
        assert_eq!((libc.size, &libc.homepage), (None, &None));
        assert_eq!(kernel.title, "");
    }

    #[test]
    fn notes_stop_at_what_is_installed() {
        let log = "\
nano (7.2-3) unstable; urgency=medium

  * Fix a crash.

 -- A B <a@example.org>  Wed, 23 Dec 2026 10:00:00 +0000

nano (7.2-2) unstable; urgency=medium

  * Something old.

 -- A B <a@example.org>  Tue, 01 Dec 2026 10:00:00 +0000
";
        let notes = since(log, |version| version == "7.2-2");
        assert_eq!(notes.as_deref(), Some("7.2-3\n\n  * Fix a crash."));
        assert_eq!(since(log, |_| true), None);
        assert_eq!(since("no log at all", |_| false), None);
        let long = "a (1) b; urgency=low\n  * x\n".repeat(20);
        let notes = since(&long, |_| false).unwrap();
        assert_eq!(notes.matches("* x").count(), defaults::MOST_VERSIONS);
    }
}
