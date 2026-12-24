//! Fedora, Red Hat, AlmaLinux, Rocky Linux and others with dnf: version 4 as well as 5, which
//! differ in what they write.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::{Manager, Package, Waiting, ask, flow, some};
use crate::defaults;

pub struct Dnf;

/// Between the fields of a package and after each package, because descriptions have lines.
const FIELD: char = '\x1f';
const END: char = '\x1e';

impl Manager for Dnf {
    fn name(&self) -> &'static str {
        "dnf"
    }

    fn install(&self) -> &'static str {
        "sudo dnf upgrade"
    }

    fn refresh(&self) -> &'static str {
        "sudo dnf makecache"
    }

    fn marks_security(&self) -> bool {
        true
    }

    fn lists(&self) -> &'static [&'static str] {
        &["var/cache/libdnf5", "var/cache/dnf"]
    }

    fn installed(&self) -> &'static [&'static str] {
        // Whether dnf is there, then the list of packages where it is and where it used to be
        &[
            "usr/bin/dnf",
            "usr/lib/sysimage/rpm/rpmdb.sqlite",
            "usr/lib/sysimage/rpm/rpmdb.sqlite-wal",
            "var/lib/rpm/rpmdb.sqlite",
            "var/lib/rpm/rpmdb.sqlite-wal",
        ]
    }

    fn waiting(&self) -> Result<Waiting, String> {
        let fields = ["name", "arch", "evr", "downloadsize", "url", "summary"];
        let mut format = fields.map(|name| format!("%{{{name}}}{FIELD}")).concat();
        format.push_str(&format!("%{{description}}{END}"));
        let format = format!("--queryformat={format}");
        // -C reads the lists that the server already has, and fetches nothing.
        // Some places keep every version. Only the newest one gets installed.
        let latest = "--latest-limit=1";
        let args = ["-q", "-C", "repoquery", "--upgrades", latest, &format];
        let found = ask("dnf", &args, defaults::UPDATES_TIME)?.good("dnf")?;
        let mut packages = upgrades(&found);
        if packages.is_empty() {
            return Ok(Waiting::default());
        }
        let args = ["-qa", "--qf", "%{NAME}.%{ARCH}\t%{EVR}\n"];
        let installed = ask("rpm", &args, defaults::UPDATES_TIME)?.good("rpm")?;
        let args = ["-q", "-C", "updateinfo", "list", "--security"];
        // Some places that packages come from say nothing about security.
        let security = ask("dnf", &args, defaults::UPDATES_TIME)?.text;
        complete(&mut packages, &installed, &security);
        for package in &mut packages {
            // Only needed to tell two of the same name apart, such as 32-bit ones.
            let (name, _) = package.name.rsplit_once('.').unwrap_or_default();
            package.name = name.into();
        }
        merge(&mut packages);
        Ok(Waiting { packages, held: 0 })
    }

    fn notes(&self, name: &str, _old: Option<&str>, _new: &str) -> Result<Option<String>, String> {
        let which = format!("--contains-pkgs={name}");
        let args = [
            "-q",
            "-C",
            "advisory",
            "info",
            "--updates",
            &which,
            "--json",
        ];
        let answer = ask("dnf", &args, defaults::NOTES_TIME)?;
        if answer.code == Some(0) {
            return Ok(advisories(&answer.text));
        }
        let args = ["-q", "-C", "updateinfo", "info", "--updates", name];
        let answer = ask("dnf", &args, defaults::NOTES_TIME)?.good("dnf")?;
        Ok(old_advisories(&answer))
    }
}

/// Reads the answer of repoquery. The names still have their architecture.
fn upgrades(found: &str) -> Vec<Package> {
    let mut packages: Vec<Package> = Vec::new();
    for one in found.split(END) {
        let fields: Vec<_> = one.trim_start().split(FIELD).collect();
        let [name, arch, new, size, url, title, about] = fields[..] else {
            continue;
        };
        packages.push(Package {
            name: format!("{name}.{arch}"),
            new: new.trim_start_matches("0:").into(),
            title: title.into(),
            about: flow(&about.lines().collect::<Vec<_>>()),
            homepage: some(url),
            size: size.parse().ok(),
            ..Package::default()
        });
    }
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    packages
}

/// One entry for each name. It closes a security hole if any of them does.
fn merge(packages: &mut Vec<Package>) {
    packages.dedup_by(|next, kept| {
        let same = next.name == kept.name;
        kept.security |= same && next.security;
        same
    });
}

/// Adds what is installed now, and which of them close a security hole.
fn complete(packages: &mut [Package], installed: &str, security: &str) {
    let mut now: HashMap<&str, &str> = HashMap::new();
    for line in installed.lines() {
        if let Some((name, version)) = line.split_once('\t') {
            // Several kernels can be there. The newest one comes last.
            now.insert(name, version);
        }
    }
    // `FEDORA-2026-1 Important/Sec. bash-5.3-2.fc45.x86_64`, with more words after it in version 5
    let holes: HashSet<_> = security
        .lines()
        .flat_map(str::split_whitespace)
        .filter_map(|word| {
            let (rest, arch) = word.rsplit_once('.')?;
            let name = rest.rsplitn(3, '-').nth(2)?;
            Some(format!("{name}.{arch}"))
        })
        .collect();
    for package in packages {
        package.old = now.get(&*package.name).map(|version| version.to_string());
        package.security = holes.contains(&package.name);
    }
}

/// The descriptions of the notices about a package, as version 5 gives them.
fn advisories(answer: &str) -> Option<String> {
    let all: Vec<Value> = serde_json::from_str(answer).ok()?;
    let text = |one: &Value, name: &str| one[name].as_str().unwrap_or_default().trim().to_string();
    let parts = all.iter().filter_map(|one| {
        let about = text(one, "Description");
        (!about.is_empty()).then(|| format!("{}\n{about}", text(one, "Title")))
    });
    some(&parts.collect::<Vec<_>>().join("\n\n"))
}

/// The same from version 4, which draws them for people.
fn old_advisories(answer: &str) -> Option<String> {
    let mut notes = String::new();
    // The title stands between two lines of ====.
    let mut title = "";
    let mut inside = false;
    let mut before = "";
    for line in answer.lines() {
        let (name, value) = line.split_once(": ").unwrap_or((line, ""));
        if line.starts_with("====") && !before.is_empty() {
            title = before.trim();
        }
        match name.trim() {
            "Description" => {
                notes.push_str(&format!("\n\n{title}\n{value}"));
                inside = true;
            }
            "" | ":" if inside => notes.push_str(&format!("\n{value}")),
            _ => inside = false,
        }
        before = line;
    }
    some(&notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Version 4 begins a new line after each package, and version 5 does not.
    const FOUND: &str = "hello-tool\x1fnoarch\x1f1.2-1\x1f5789\x1fhttps://example.org\x1fSays hello\x1fA small tool\nthat says hello.\n\nAnother part.\x1e
bash\x1fx86_64\x1f0:5.3-2\x1f\x1f\x1fA shell\x1f\x1e\n";

    #[test]
    fn two_kinds_of_one_package_are_one_update() {
        let one = |name: &str, new: &str, security| Package {
            name: name.into(),
            new: new.into(),
            security,
            ..Package::default()
        };
        let mut packages = vec![
            one("bash", "2", false),
            one("glibc", "3", false),
            one("glibc", "4", true),
            one("less", "5", false),
            one("nano", "6", true),
        ];
        merge(&mut packages);
        let good = [
            one("bash", "2", false),
            one("glibc", "3", true),
            one("less", "5", false),
            one("nano", "6", true),
        ];
        assert_eq!(packages, good);
    }

    #[test]
    fn reads_what_waits() {
        let mut packages = upgrades(FOUND);
        let installed = "bash.x86_64\t5.2-9\nbash.x86_64\t5.3-1\nbash.i686\t1\nbad line\n";
        let security = "Name Type Severity Package Issued\n\
                        TEST-1 security Important hello-tool-1.2-1.noarch 2026-12-23 00:00:00\n";
        complete(&mut packages, installed, security);
        let [bash, hello] = &packages[..] else {
            panic!("{packages:?}")
        };
        assert_eq!((&*bash.name, &*bash.new), ("bash.x86_64", "5.3-2"));
        assert_eq!(bash.old.as_deref(), Some("5.3-1"));
        assert_eq!(
            (bash.size, &bash.homepage, bash.security),
            (None, &None, false)
        );
        assert_eq!(hello.old, None);
        assert_eq!(hello.title, "Says hello");
        assert_eq!(hello.homepage.as_deref(), Some("https://example.org"));
        assert_eq!(
            hello.about,
            "A small tool that says hello.\n\nAnother part."
        );
        assert_eq!((hello.size, hello.security), (Some(5789), true));
        // Version 4 writes the same without columns.
        let mut packages = upgrades(FOUND);
        complete(
            &mut packages,
            "",
            "TEST-1 Important/Sec. bash-5.3-2.x86_64\n",
        );
        assert!(packages[0].security && !packages[1].security);
    }

    #[test]
    fn reads_notices_of_both_versions() {
        let new = r#"[{"Title":"hello-1.2","Description":"Fixes a hole.\nInstall it."},
                      {"Title":"hello-1.1","Description":""}]"#;
        assert_eq!(
            advisories(new).as_deref(),
            Some("hello-1.2\nFixes a hole.\nInstall it.")
        );
        assert_eq!(advisories("[]"), None);
        assert_eq!(advisories("what?"), None);
        let old = "\
===============================================================================
  hello-1.2
===============================================================================
  Update ID: TEST-1
       Type: security
Description: Fixes a hole.
           : Install it.
   Severity: Important

===============================================================================
  hello-1.1
===============================================================================
Description: Earlier.
";
        assert_eq!(
            old_advisories(old).as_deref(),
            Some("hello-1.2\nFixes a hole.\nInstall it.\n\nhello-1.1\nEarlier.")
        );
        assert_eq!(old_advisories(""), None);
    }
}
