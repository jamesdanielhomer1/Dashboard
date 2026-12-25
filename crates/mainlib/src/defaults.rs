//! Every default time, limit and path in one place.

use std::time::Duration;

pub const CONFIG_FILE: &str = "/etc/mainlib/config.yaml";
pub const TLS_DIR: &str = "/etc/mainlib/tls";
pub const DATA_DIR: &str = "/var/lib/mainlib";
pub const HELPER_DATA_DIR: &str = "/var/lib/mainlib-helper";
pub const SERVICES_FILE: &str = "/etc/mainlib/services.yaml";
pub const AGENTS_FILE: &str = "/etc/mainlib/agents.yaml";
pub const AGENT_KEYS: &str = "/etc/mainlib/agent-keys";
/// Where the command line tool reaches the web service.
pub const COMMAND_SOCKET: &str = "/run/mainlib/commands.sock";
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
/// The longest answer of a person's act process: what a script said, with all letters written out.
pub const MAX_ACT_ANSWER: usize = 1024 * 1024;
/// A dashboard as text and as a layout, and room to spare.
pub const MAX_FILE_REQUEST: usize = 1024 * 1024;
pub const SESSION_ANSWER_TIME: Duration = Duration::from_secs(10);
/// A session process with nothing to do ends after this. The next request starts it again.
pub const SESSION_IDLE_TIME: Duration = Duration::from_secs(300);
/// How long a new or idle connection may stay open without sending a request.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(20);
pub const SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// Stopping a service can take systemd a minute and a half.
pub const ACTION_TIME: Duration = Duration::from_secs(100);
/// How long a page waits for the end of an action before it asks again.
pub const ACTION_ANSWER_TIME: Duration = Duration::from_secs(15);
/// How long the new state is waited for once an action ended.
pub const STATE_TIME: Duration = Duration::from_secs(8);
/// The answer to an action is kept this long, so that a repeat does not run it again.
pub const ACTIONS_KEPT_MS: u64 = 10 * 60_000;
/// Commands of the command line tool that are answered at the same time for one account.
pub const COMMANDS_AT_ONCE: usize = 16;
/// Requests of agents that can wait for one person at the same time.
pub const MOST_WAITING: usize = 20;
/// The page says every 20 seconds that someone is still editing.
pub const EDITING_MS: u64 = 45_000;
/// How long a command waits for the last lines of a log.
pub const LAST_LINES_TIME: Duration = Duration::from_secs(20);
/// How long a key is believed before the helper checks it again.
pub const KEY_KEPT_MS: u64 = 60_000;
pub const RIGHTS_KEPT: Duration = Duration::from_secs(20);
/// Terminals that can be open at the same time, by everyone together.
pub const TERMINALS_AT_ONCE: usize = 20;
/// The most that can be typed or pasted at once.
pub const MOST_TYPED: usize = 64 * 1024;

pub const READ_EVERY: Duration = Duration::from_secs(2);
pub const SERVICES_EVERY: Duration = Duration::from_secs(3);
pub const POOLS_EVERY: Duration = Duration::from_secs(10);
pub const DRIVES_ASKED_EVERY: Duration = Duration::from_secs(300);
/// While a drive tests itself, someone may be watching how far it is.
pub const TESTED_DRIVES_ASKED_EVERY: Duration = Duration::from_secs(20);
/// Written when something was done to a drive, so that all of them are asked again.
pub const DRIVES_CHANGED: &str = "/run/mainlib-drives";
/// How old the details of a service or container may get while nothing seems to change.
pub const DETAILS_EVERY: Duration = Duration::from_secs(20);
/// Asking a graphics card or a UPS starts a program each time.
pub const GPU_EVERY: Duration = Duration::from_secs(4);
pub const UPS_EVERY: Duration = Duration::from_secs(5);
/// So does asking about virtual machines, and about the address of each one.
pub const VMS_EVERY: Duration = Duration::from_secs(4);
pub const VM_ADDRESS_KEPT: Duration = Duration::from_secs(60);
pub const VM_ADDRESS_RETRY: Duration = Duration::from_secs(10);
pub const PROCESSES_EVERY: Duration = Duration::from_secs(3);
/// Processes that are shown, and letters of a command.
pub const MOST_PROCESSES: usize = 300;
pub const LONGEST_COMMAND: usize = 60;
/// How long a process may take to end by itself before it is ended.
pub const END_TIME: Duration = Duration::from_secs(3);
/// Counting what is in a shared folder can keep a drive busy for long.
pub const SHARE_SIZE_EVERY: Duration = Duration::from_secs(24 * 3600);
pub const SHARE_SIZE_TIME: Duration = Duration::from_secs(1800);
/// How often to see whether there are images to ask about, how long an answer is good, and how
/// long to wait after a failure. Docker Hub does not count these as downloads.
pub const IMAGES_EVERY: Duration = Duration::from_secs(60);
pub const IMAGE_ASKED_EVERY: Duration = Duration::from_secs(12 * 3600);
pub const IMAGE_ASKED_AGAIN: Duration = Duration::from_secs(3600);
pub const REGISTRY_TIME: Duration = Duration::from_secs(15);
/// For scripts in tiles: how long they and what they say may be, how long one may run, and how
/// long the last answer is kept.
pub const LONGEST_SCRIPT: usize = 4000;
/// One more than a live tile takes, so that too much is noticed.
pub const LONGEST_SCRIPT_ANSWER: usize = MAX_LIVE_UPDATE + 1;
pub const SCRIPT_TIME: Duration = Duration::from_secs(60);
pub const SCRIPTS_KEPT_MS: u64 = 3_600_000;
/// How often a script tile may run, in seconds.
pub const SCRIPT_EVERY: std::ops::RangeInclusive<i64> = 5..=86_400;
/// Of the tests that a drive did.
pub const MOST_TESTS: usize = 20;
/// Open files and connected computers that are shown for each share.
pub const MOST_OPEN_FILES: usize = 100;
/// Time for one answer about all services, which a small or busy server needs longer for.
pub const SERVICES_TIME: Duration = Duration::from_secs(40);
/// Time for one program such as `systemctl`, and for one answer of Docker.
pub const COMMAND_TIME: Duration = Duration::from_secs(5);
pub const WATCH_TIME: Duration = Duration::from_secs(15);
/// Asking the watcher again after a failure costs little.
pub const WATCH_RETRY: Duration = Duration::from_secs(5);
pub const MOST_WATCHED: u64 = 16 * 1024 * 1024;

/// Whether something changed is cheap to see. Asking the package manager again is not.
pub const UPDATES_EVERY: Duration = Duration::from_secs(30);
pub const UPDATES_ASKED_EVERY: Duration = Duration::from_secs(6 * 3600);
/// Time for one answer of a package manager.
pub const UPDATES_TIME: Duration = Duration::from_secs(60);
/// Notes about a package can come from the internet. The page waits a minute, which has room for
/// two answers and for waiting until others have theirs.
pub const NOTES_TIME: Duration = Duration::from_secs(20);
pub const NOTES_WAIT: Duration = Duration::from_secs(15);
pub const NOTES_AT_ONCE: usize = 2;
pub const NOTES_KEPT: usize = 500;
/// Letters of a description and of notes that are shown.
pub const MOST_ABOUT: usize = 600;
pub const MOST_NOTES: usize = 6000;
/// Versions of a change log that are shown.
pub const MOST_VERSIONS: usize = 8;
/// Where dnf keeps its copy of the lists for the web service.
pub const UPDATES_FOLDER: &str = "/var/lib/mainlib/updates";

/// The list of services is put together from what is known, so this is quick.
pub const LAUNCHER_EVERY: Duration = Duration::from_secs(1);
/// Web pages of services: how often, how long to wait, and how many at the same time.
pub const PAGES_EVERY: Duration = Duration::from_secs(30);
/// Ports that turned out to be something else than a web page.
pub const NO_PAGES_EVERY: Duration = Duration::from_secs(600);
pub const PAGE_TIME: Duration = Duration::from_secs(3);
/// How long the list waits for pages it asks for the first time.
pub const PAGE_PATIENCE: Duration = Duration::from_millis(500);
/// Answers to remember for each page, to show how fast it was lately.
pub const PAGE_TIMES: usize = 24;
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
/// After a day, averages of a quarter of an hour stay for a little more than a year.
pub const QUARTER_MS: u64 = 15 * 60_000;
pub const QUARTERS_KEPT_MS: u64 = 400 * 24 * 3_600_000;
/// When containers and services ran, stopped or failed, and how often that is looked at.
pub const STATES_KEPT_MS: u64 = 31 * 24 * 3_600_000;
pub const STATES_EVERY: Duration = Duration::from_secs(2);

/// How often to look for what needs attention, and over which time a number has to be too high.
pub const ALERTS_EVERY: Duration = Duration::from_secs(5);
pub const ALERTS_OVER_MS: u64 = 30_000;
/// An alert about a number ends when it is this much below the limit, or a tenth of the limit
/// if that is less.
pub const ALERT_ENDS_BELOW: f64 = 3.0;
/// What starts over and over runs for a moment in between. It has to do so for this long.
pub const ALERT_SETTLES_MS: u64 = 60_000;
/// Live tiles: the largest update, how much one tile keeps, and how many tiles one person has.
pub const MAX_LIVE_UPDATE: usize = 64 * 1024;
pub const MAX_LIVE_TILE: usize = 256 * 1024;
pub const MOST_LIVE_TILES: usize = 100;
/// Items in one list of a live tile, and the lines and points that stay.
pub const MOST_LIVE_ITEMS: usize = 500;
pub const LIVE_LINES: usize = 200;
/// So many updates may come for one tile in this time.
pub const LIVE_UPDATES: usize = 30;
pub const LIVE_UPDATES_IN_MS: u64 = 10_000;
/// So many marks in a chart are enough.
pub const MOST_EVENTS: usize = 300;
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
