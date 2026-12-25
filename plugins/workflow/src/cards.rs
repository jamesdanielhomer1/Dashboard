//! Every card type, control and setting. This is the only list of them: the check, the page,
//! the commands and the run all use it. To add a card type, add it to `TYPES`.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Ai,
    Human,
    System,
    Data,
    Touchpoint,
    /// Groups and notes. They do nothing when the workflow runs.
    Area,
}

/// What a setting accepts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Accepts {
    Text,
    /// A whole number between these two.
    Number(u64, u64),
    /// 24-hour time, such as 03:00.
    Time,
    Days,
    /// A list of short texts.
    List,
    OneOf(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Setting {
    pub name: &'static str,
    pub label: &'static str,
    pub accepts: Accepts,
    /// A run needs it. A workflow without it can still be saved.
    pub needed: bool,
}

const fn needed(name: &'static str, label: &'static str, accepts: Accepts) -> Setting {
    Setting {
        name,
        label,
        accepts,
        needed: true,
    }
}

const fn setting(name: &'static str, label: &'static str, accepts: Accepts) -> Setting {
    Setting {
        name,
        label,
        accepts,
        needed: false,
    }
}

#[derive(Debug, Serialize)]
pub struct CardType {
    pub name: &'static str,
    pub kind: Kind,
    pub label: &'static str,
    /// The name a new card gets.
    pub title: &'static str,
    pub about: &'static str,
    /// The data card that fits its result.
    pub gives: Option<&'static str>,
    /// Whether it changes something on the server.
    pub changes: bool,
    pub settings: &'static [Setting],
}

const fn card(
    name: &'static str,
    kind: Kind,
    label: &'static str,
    title: &'static str,
    about: &'static str,
) -> CardType {
    CardType {
        name,
        kind,
        label,
        title,
        about,
        gives: None,
        changes: false,
        settings: &[],
    }
}

impl CardType {
    const fn gives(mut self, data: &'static str) -> Self {
        self.gives = Some(data);
        self
    }
    const fn changes(mut self) -> Self {
        self.changes = true;
        self
    }
    const fn with(mut self, settings: &'static [Setting]) -> Self {
        self.settings = settings;
        self
    }
}

pub const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

use Kind::{Ai, Area, Data, Human, System, Touchpoint};

pub static TYPES: [CardType; 41] = [
    card(
        "plan",
        Ai,
        "Plan",
        "Plan the work",
        "Breaks a goal into steps",
    )
    .gives("list"),
    card(
        "classify",
        Ai,
        "Diagnose",
        "Find the cause",
        "Sorts or explains what went wrong",
    )
    .gives("text"),
    card(
        "embed",
        Ai,
        "Represent",
        "Embed the question",
        "Turns text into a searchable form",
    )
    .gives("embedding"),
    card(
        "retrieve",
        Ai,
        "Retrieve",
        "Find related pages",
        "Searches a collection by meaning",
    )
    .gives("list"),
    card(
        "generate",
        Ai,
        "Generate",
        "Write an answer",
        "Writes text from the inputs",
    )
    .gives("doc"),
    card(
        "code",
        Ai,
        "Write code",
        "Write a change",
        "Edits files in one folder and explains the change",
    )
    .gives("diff")
    .changes()
    .with(&[needed("folder", "Folder", Accepts::Text)]),
    card(
        "verify",
        Ai,
        "Verify",
        "Check the result",
        "Compares the result with its sources",
    )
    .gives("report"),
    card(
        "summary",
        Ai,
        "Summarise",
        "Write a summary",
        "Shortens the inputs to a few lines",
    )
    .gives("text"),
    card(
        "ask",
        Human,
        "Type input",
        "Ask a question",
        "A person types an answer",
    )
    .gives("text"),
    card(
        "approve",
        Human,
        "Approve",
        "Approve the change",
        "Waits until a person says yes or no",
    )
    .gives("decision"),
    card(
        "edit",
        Human,
        "Edit",
        "Edit the draft",
        "A person corrects the text it gets",
    )
    .gives("doc"),
    card(
        "choose",
        Human,
        "Choose",
        "Pick an option",
        "A person picks one of several",
    )
    .gives("decision")
    .with(&[needed("options", "Options", Accepts::List)]),
    card(
        "logs",
        System,
        "Read logs",
        "Read recent logs",
        "Collects the last lines of a container or service",
    )
    .gives("log")
    .with(&[setting("lines", "How many lines", Accepts::Number(1, 5000))]),
    card(
        "index",
        System,
        "Load index",
        "Load runbooks",
        "Opens a stored index of documents",
    )
    .gives("graph")
    .with(&[needed("folder", "Folder", Accepts::Text)]),
    card(
        "check",
        System,
        "Health check",
        "Check it is healthy",
        "Calls the health address and waits for OK",
    )
    .gives("report")
    .with(&[needed("address", "Web address", Accepts::Text)]),
    card(
        "test",
        System,
        "Run tests",
        "Run the tests",
        "Runs a command in a throwaway container",
    )
    .gives("report")
    .with(&[
        needed("image", "Container image", Accepts::Text),
        needed("command", "Command", Accepts::Text),
    ]),
    card(
        "snapshot",
        System,
        "Snapshot",
        "Take a snapshot",
        "Saves a point to go back to",
    )
    .gives("snap")
    .changes(),
    card(
        "update",
        System,
        "Update container",
        "Update the container",
        "Pulls the new image and recreates the container",
    )
    .gives("report")
    .changes(),
    card(
        "restart",
        System,
        "Restart",
        "Restart the container",
        "Stops and starts one container or service",
    )
    .gives("report")
    .changes(),
    card(
        "command",
        System,
        "Run command",
        "Run a command",
        "Runs one command on the server",
    )
    .gives("log")
    .changes()
    .with(&[needed("command", "Command", Accepts::Text)]),
    card(
        "render",
        System,
        "Render",
        "Render the frames",
        "Sends a job to the Blender queue",
    )
    .gives("image")
    .with(&[
        needed("project", "Project", Accepts::Text),
        setting("frames", "Frames, such as 1-48", Accepts::Text),
        setting("engine", "Engine", Accepts::OneOf(&["cycles", "eevee"])),
        setting("samples", "Samples", Accepts::Number(1, 65_536)),
        setting("size", "Size, such as 1920x1080", Accepts::Text),
    ]),
    card("text", Data, "Text", "Text", "Plain text"),
    card("log", Data, "Log lines", "Log lines", "Output with times"),
    card("doc", Data, "Document", "Document", "A file or draft"),
    card("list", Data, "List", "List", "Ordered items"),
    card(
        "embedding",
        Data,
        "Embedding",
        "Embedding",
        "Text in a searchable form",
    ),
    card(
        "graph",
        Data,
        "Knowledge index",
        "Knowledge index",
        "Pages and how they relate",
    ),
    card(
        "diff",
        Data,
        "Code change",
        "Code change",
        "Lines added and removed",
    ),
    card(
        "decision",
        Data,
        "Decision",
        "Decision",
        "What a person decided",
    ),
    card("report", Data, "Report", "Report", "Results of a check"),
    card(
        "snap",
        Data,
        "Restore point",
        "Restore point",
        "A state to go back to",
    ),
    card("image", Data, "Images", "Images", "Rendered pictures"),
    card("metric", Data, "Metrics", "Metrics", "Numbers over time"),
    card("chat", Touchpoint, "Chat", "Chat", "Messages with an agent"),
    card(
        "alert",
        Touchpoint,
        "Alert",
        "Container alert",
        "Starts a run when something stops or fails its health check",
    )
    .with(&[
        needed("service", "Container or service", Accepts::Text),
        needed(
            "when",
            "When it",
            Accepts::OneOf(&["stops", "fails its health check"]),
        ),
    ]),
    card(
        "hook",
        Touchpoint,
        "Webhook",
        "Webhook",
        "Another service starts the run",
    ),
    card(
        "sched",
        Touchpoint,
        "Schedule",
        "Every night",
        "Starts a run at a set time",
    )
    .with(&[
        needed("time", "Time", Accepts::Time),
        setting("days", "Days", Accepts::Days),
    ]),
    card(
        "notify",
        Touchpoint,
        "Notification",
        "Tell me",
        "Shows you a note",
    ),
    card(
        "tile",
        Touchpoint,
        "Dashboard tile",
        "Dashboard tile",
        "Shows the result on the Workflow tile",
    ),
    card("group", Area, "Group", "New group", "Keeps cards together"),
    // A note has text instead of a name
    card("note", Area, "Note", "Write a note", "Text on the canvas"),
];

#[derive(Debug, Serialize)]
pub struct Control {
    pub name: &'static str,
    pub about: &'static str,
    /// The setting that goes with it, and what counts when it is left out.
    pub setting: Option<Setting>,
    pub default: u64,
    /// Whether a run can keep to it. A run refuses the ones it cannot keep to.
    pub works: bool,
}

const fn control(name: &'static str, about: &'static str) -> Control {
    Control {
        name,
        about,
        setting: None,
        default: 0,
        works: true,
    }
}

const fn not_yet(name: &'static str, about: &'static str) -> Control {
    let mut control = control(name, about);
    control.works = false;
    control
}

pub const TOKEN_BUDGET: &str = "Token budget";
pub const RETRY_LIMIT: &str = "Retry limit";
pub const TIME_LIMIT: &str = "Time limit";
pub const READ_ONLY: &str = "Read-only";
pub const KEEP_RECORD: &str = "Keep a record";

pub static CONTROLS: [Control; 8] = [
    Control {
        setting: Some(setting(
            "tokens",
            "Tokens at most",
            Accepts::Number(100, 100_000_000),
        )),
        default: 50_000,
        ..control(TOKEN_BUDGET, "Stops an AI step at a set number of tokens")
    },
    Control {
        setting: Some(setting("tries", "Tries at most", Accepts::Number(1, 20))),
        default: 3,
        ..control(RETRY_LIMIT, "Tries again when it fails, up to a limit")
    },
    Control {
        setting: Some(setting(
            "minutes",
            "Minutes at most",
            Accepts::Number(1, 10_080),
        )),
        default: 30,
        ..control(TIME_LIMIT, "Stops the step if it takes too long")
    },
    control(READ_ONLY, "May look but not change"),
    control(KEEP_RECORD, "The run is not deleted after 90 days"),
    not_yet(
        "Role-based access",
        "Only the listed people may start or answer it",
    ),
    not_yet("Local network only", "Nothing leaves the network"),
    not_yet("Dry run first", "Shows what would change, and waits"),
];

pub const DIRECTIONS: [&str; 3] = ["Inbound", "Internal", "Outbound"];

pub fn card_type(name: &str) -> Option<&'static CardType> {
    TYPES.iter().find(|card| card.name == name)
}

pub fn control_called(name: &str) -> Option<&'static Control> {
    CONTROLS.iter().find(|control| control.name == name)
}

/// The settings of a card: those of its type, then those of its controls.
pub fn settings_for(card: &CardType, controls: &[String]) -> Vec<Setting> {
    let of_controls = controls
        .iter()
        .filter_map(|name| control_called(name)?.setting);
    card.settings.iter().copied().chain(of_controls).collect()
}
