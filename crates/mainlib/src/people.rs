//! What Linux knows about the people who sign in.

use std::ffi::CString;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_have_names() {
        assert!(groups_of("root").contains(&"root".to_string()));
        assert!(groups_of("nobody-has-this-name").is_empty());
        assert!(groups_of("a\0b").is_empty());
    }
}
