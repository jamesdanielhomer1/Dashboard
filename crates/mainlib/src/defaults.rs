//! Every default time, limit and path in one place.

use std::time::Duration;

pub const CONFIG_FILE: &str = "/etc/mainlib/config.yaml";
pub const TLS_DIR: &str = "/etc/mainlib/tls";
pub const DATA_DIR: &str = "/var/lib/mainlib";
pub const HELPER_DATA_DIR: &str = "/var/lib/mainlib-helper";
pub const HELPER_SOCKET: &str = "/run/mainlib-helper.sock";
/// One socket for each person who is signed in.
pub const SESSION_FOLDER: &str = "/run/mainlib-session";
/// The Linux user the web service runs as, and the PAM service name.
pub const SERVICE_NAME: &str = "mainlib";

pub const SESSION_MINUTES: u64 = 15;
pub const SESSION_MINUTES_CHOICES: [u64; 4] = [5, 15, 30, 60];
pub const MAX_SESSIONS_PER_USER: usize = 20;

/// Failed tries for one name from one address, and for one address with any name.
pub const NAME_LIMITS: rules::Limits = rules::Limits {
    tries: 5,
    first_lock: 30_000,
    longest_lock: 3_600_000,
    forget_after: 24 * 3_600_000,
    max_entries: 10_000,
};
pub const ADDRESS_LIMITS: rules::Limits = rules::Limits {
    tries: 20,
    ..NAME_LIMITS
};
/// Every refused sign-in takes this long, so the time taken gives nothing away.
pub const REFUSAL_TIME: Duration = Duration::from_secs(2);
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(20);
pub const SIGN_INS_AT_ONCE: usize = 8;

pub const MAX_REQUEST: usize = 16 * 1024;
/// A dashboard as text and as a layout, and room to spare.
pub const MAX_FILE_REQUEST: usize = 1024 * 1024;
pub const SESSION_ANSWER_TIME: Duration = Duration::from_secs(10);
/// A session process with nothing to do ends after this. The next request starts it again.
pub const SESSION_IDLE_TIME: Duration = Duration::from_secs(300);
/// How long a new or idle connection may stay open without sending a request.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(20);
pub const SEND_TIMEOUT: Duration = Duration::from_secs(10);

pub const READ_EVERY: Duration = Duration::from_secs(2);
/// A reading older than this is stale: three intervals.
pub const STALE_AFTER: Duration = Duration::from_secs(6);
/// Longest wait between tries of a data source that keeps failing.
pub const LONGEST_RETRY: Duration = Duration::from_secs(60);
/// One hour of readings.
pub const READINGS_KEPT: usize = 1800;
pub const HISTORY_KEPT_MS: u64 = 24 * 3_600_000;
pub const LOG_KEPT_MS: u64 = 365 * 24 * 3_600_000;
pub const STORE_TIMEOUT: Duration = Duration::from_secs(5);
pub const STORE_RETRY_MS: u64 = 30_000;

/// Settings of each plugin, its files, and the sockets of its program.
pub const PLUGIN_SETTINGS: &str = "/etc/mainlib/plugins";
pub const PLUGIN_FILES: &str = "/usr/local/lib/mainlib/plugins";
pub const PLUGIN_PROGRAMS: &str = "/usr/local/bin";
/// Folders that locked-away jobs of plugins may write in, one for each plugin and person.
pub const PLUGIN_WORK: &str = "/var/lib/dashboard-plugins";
pub const PLUGIN_SOCKETS: &str = "/run/mainlib-plugin";
pub const UNITS: &str = "/etc/systemd/system";
/// Longest time the program of a plugin may take for one answer.
pub const PLUGIN_ANSWER_TIME: Duration = Duration::from_secs(20);
pub const PLUGIN_ANSWER_SIZE: u64 = 8 * 1024 * 1024;
/// Open pages with live events of one plugin, for one person.
pub const PLUGIN_PAGES: usize = 16;
