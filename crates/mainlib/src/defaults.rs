//! Every default time, limit and path in one place.

use std::time::Duration;

pub const CONFIG_FILE: &str = "/etc/mainlib/config.yaml";
pub const TLS_DIR: &str = "/etc/mainlib/tls";
pub const DATA_DIR: &str = "/var/lib/mainlib";
pub const HELPER_DATA_DIR: &str = "/var/lib/mainlib-helper";
pub const SERVICES_FILE: &str = "/etc/mainlib/services.yaml";
pub const WATCH_SOCKET: &str = "/run/mainlib-watch.sock";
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
pub const SERVICES_EVERY: Duration = Duration::from_secs(3);
pub const POOLS_EVERY: Duration = Duration::from_secs(10);
pub const DRIVES_ASKED_EVERY: Duration = Duration::from_secs(300);
/// How old the details of a service or container may get while nothing seems to change.
pub const DETAILS_EVERY: Duration = Duration::from_secs(20);
/// Time for one program such as `systemctl`, and for one answer of Docker.
pub const COMMAND_TIME: Duration = Duration::from_secs(5);
pub const WATCH_TIME: Duration = Duration::from_secs(15);
/// Asking the watcher again after a failure costs little.
pub const WATCH_RETRY: Duration = Duration::from_secs(5);
pub const MOST_WATCHED: u64 = 16 * 1024 * 1024;

/// The list of services is put together from what is known, so this is quick.
pub const LAUNCHER_EVERY: Duration = Duration::from_secs(1);
/// Web pages of services: how often, how long to wait, and how many at the same time.
pub const PAGES_EVERY: Duration = Duration::from_secs(30);
/// Ports that turned out to be something else than a web page.
pub const NO_PAGES_EVERY: Duration = Duration::from_secs(600);
pub const PAGE_TIME: Duration = Duration::from_secs(3);
/// How long the list waits for pages it asks for the first time.
pub const PAGE_PATIENCE: Duration = Duration::from_millis(500);
pub const PAGES_AT_ONCE: usize = 32;

/// Lines of a log to begin with, and the most that can be asked for.
pub const LOG_LINES: u32 = 300;
pub const MOST_LOG_LINES: u32 = 2000;
pub const LONGEST_LOG_LINE: usize = 16 * 1024;
/// Logs that can be followed at the same time, by everyone together.
pub const LOGS_AT_ONCE: usize = 40;

/// A reading older than this is stale: three intervals.
pub const STALE_AFTER: Duration = Duration::from_secs(6);
/// Wait before looking again for something this server did not have.
pub const ABSENT_EVERY: Duration = Duration::from_secs(10);
/// Longest wait between tries of a data source that keeps failing.
pub const LONGEST_RETRY: Duration = Duration::from_secs(60);
/// One hour of readings.
pub const READINGS_KEPT: usize = 1800;
pub const HISTORY_KEPT_MS: u64 = 24 * 3_600_000;
pub const LOG_KEPT_MS: u64 = 365 * 24 * 3_600_000;
pub const STORE_TIMEOUT: Duration = Duration::from_secs(5);
pub const STORE_RETRY_MS: u64 = 30_000;
