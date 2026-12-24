//! Dashboard for one Linux server. One program with several roles; see AGENTS.md.

pub mod act;
pub mod actions;
pub mod agents;
pub mod assets;
pub mod care;
pub mod cert;
pub mod change;
pub mod command;
pub mod config;
pub mod dashboards;
pub mod defaults;
pub mod end;
pub mod helper;
pub mod hub;
pub mod logs;
mod pam;
pub mod people;
pub mod plugins;
pub mod runs;
pub mod schemas;
pub mod script;
pub mod session;
pub mod sessions;
pub mod sources;
pub mod store;
pub mod system;
pub mod terminal;
pub mod tool;
pub mod watch;
pub mod web;

/// Milliseconds since 1970.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
pub mod testing {
    use std::path::PathBuf;

    /// A new empty folder for one test.
    pub fn temp_dir() -> PathBuf {
        let name = format!("mainlib-test-{}", crate::sessions::random_hex(8));
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir(&dir).unwrap();
        dir
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn now_is_in_milliseconds() {
        let year_2026 = 1_767_225_600_000;
        assert!((year_2026..10 * year_2026).contains(&super::now()));
    }
}
