//! Every model, time and limit of this program. Change them here.

use std::time::Duration;

/// Claude's models: the name it is called with, and the name people see. The first one is
/// chosen for a new agent.
pub const MODELS: [(&str, &str); 4] = [
    ("claude-opus-5-6", "Opus 5.6"),
    ("claude-sonnet-5-6", "Sonnet 5.6"),
    ("claude-haiku-5-5", "Haiku 5.5"),
    ("claude-fable-5-2", "Fable 5.2"),
];

pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

pub fn usual_effort(model: &str) -> &'static str {
    match model {
        "claude-fable-5-2" => "high",
        _ => "medium",
    }
}

/// A new agent may spend this much, in US dollars, and work this long on one message.
pub const LIMIT: f64 = 5.0;
pub const MINUTES: u32 = 60;
pub const HIGHEST_LIMIT: f64 = 1000.0;
pub const MOST_MINUTES: u32 = 24 * 60;

/// A run waits this long for an answer. Then it ends, and the answer starts a new one.
pub const PATIENCE: Duration = Duration::from_secs(600);
/// Time to stop by itself after being asked, before it is made to.
pub const STOPPING: Duration = Duration::from_secs(10);
/// Log lines kept in the record. The file has all of them.
pub const LOG_LINES: usize = 200;
/// Past chats that the list shows.
pub const CHATS_SHOWN: usize = 50;
pub const LONGEST_MESSAGE: usize = 100_000;
pub const LONGEST_LINE: usize = 200;
pub const MOST_STEPS: usize = 60;
pub const MOST_AGENTS: usize = 40;
/// Lines of one file's changes that the page gets.
pub const DIFF_LINES: usize = 3000;
/// A new local model may take this long for its trial: it has to be loaded first.
pub const TRY_FOR: Duration = Duration::from_secs(600);
/// One answer of a local model may take an hour, in milliseconds. The time limit of the
/// message still counts.
pub const SLOW_ANSWER_MS: &str = "3600000";
/// The changed files are looked up at most this often while an agent works.
pub const LOOK_EVERY: Duration = Duration::from_secs(2);

/// What every agent is told about working here, after Claude's own instructions.
pub const ABOUT_THE_PAGE: &str = "\
You work as an agent on a server. The person follows you on a web page and may be away for hours.

Report with the tools of the server called dashboard:
- For work with more than one part, call plan first: short steps, each with a goal that says when \
it is done. Skip the plan for a question you can answer at once.
- Call progress when you begin a step and when you are well into it. `about` is one or two plain \
sentences on what you do now and why; it is shown large.
- Call step_done as soon as a step is finished, with a note on its result. Your changed files are \
then committed for you, so do not commit them yourself.
- Call finish when the whole task is done, with a short summary.

Ask with AskUserQuestion before anything that cannot be undone, or when a choice is the person's to \
make. Tools that need permission are shown to them, and a refusal comes with their reason.
Only the person merges your branch. Push nothing anywhere unless they ask for it.
In a message you can point at a step by its id in square brackets, such as [s2].";

pub const GO_ON: &str = "Go on from where you stopped.";
pub const RESTARTED: &str = "The server or this program was restarted while you worked. Check what \
is there, then go on from where you stopped.";
