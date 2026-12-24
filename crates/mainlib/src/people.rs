//! What Linux knows about the people who sign in.

use std::{ffi::CString, fs};

use nix::unistd::{Group, User, getgrouplist};

/// The names of all groups that `user` is in. Empty for someone who does not exist.
pub fn groups_of(user: &str) -> Vec<String> {
    let Ok(Some(person)) = User::from_name(user) else {
        return Vec::new();
    };
    let Ok(name) = CString::new(user) else {
        return Vec::new();
    };
    let ids = getgrouplist(&name, person.gid).unwrap_or_default();
    ids.into_iter()
        .filter_map(|id| Group::from_gid(id).ok()?.map(|group| group.name))
        .collect()
}

/// The people of this server who could sign in: root, those with an ordinary number and a shell,
/// and whoever is `allowed`, which can be someone from a directory server.
pub fn everyone(allowed: &[String]) -> Vec<String> {
    with_shells(
        &fs::read_to_string("/etc/passwd").unwrap_or_default(),
        allowed,
    )
}

fn with_shells(passwd: &str, allowed: &[String]) -> Vec<String> {
    let person = |line: &str| {
        let parts: Vec<_> = line.split(':').collect();
        let [name, _, uid, .., shell] = parts[..] else {
            return None;
        };
        let uid: u32 = uid.parse().ok()?;
        let real = uid == 0 || (1000..60_000).contains(&uid);
        let shuts = shell.ends_with("/nologin") || shell.ends_with("/false");
        (real && !shuts).then(|| name.to_string())
    };
    let mut names: Vec<_> = passwd.lines().filter_map(person).collect();
    for name in allowed {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_people_are_listed() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\ndaemon:x:1:1::/:/usr/sbin/nologin\n\
                      alex:x:1000:1000:Alex:/home/alex:/bin/zsh\nweb:x:1001:1001::/:/bin/false\n\
                      sync:x:999:1::/bin:/bin/sync\nnobody:x:65534:1::/:/bin/sh\nodd\n";
        let allowed = ["alex".to_string(), "far".to_string()];
        assert_eq!(with_shells(passwd, &allowed), ["root", "alex", "far"]);
    }

    #[test]
    fn groups_have_names() {
        assert!(groups_of("root").contains(&"root".to_string()));
        assert!(groups_of("nobody-has-this-name").is_empty());
        assert!(groups_of("a\0b").is_empty());
    }
}
