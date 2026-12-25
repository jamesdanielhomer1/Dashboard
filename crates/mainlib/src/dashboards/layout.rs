//! What a dashboard file may contain. The tables here are the only list of tile types and
//! their settings on the server: the check, the forms on the page and the published schema
//! all use them.

use serde::Serialize;
use serde_json::{Map, Value, json};

use super::yaml::{Data, Item, Key, Mistake};
use crate::{
    actions, defaults, logs,
    logs::Log,
    sources::METRICS,
    web::{live, scripts},
};

/// What a setting accepts.
#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Accepts {
    Text,
    Number,
    Metric,
    /// A list of metrics, as many as a chart has colours for.
    Metrics,
    History,
    Condition,
    /// `selected`, `all`, `kernel`, `container:NAME` or `service:NAME`.
    Log,
    /// One of `SHOW`.
    Show,
    /// The name of a container.
    Container,
    /// One of `UNITS` that fits the metric.
    Unit,
    /// What a click on the tile does. See `click()`.
    Click,
    /// Several lines for a program such as `sh`.
    Script,
    /// How many seconds from one run to the next.
    Seconds,
    /// The name of a live tile in its web address.
    Address,
    /// What a live tile shows. One of the kinds in `web/live/kinds.rs`.
    Style,
    /// One of `UPDATED_BY`.
    Feed,
    /// A web address that answers with an update.
    Url,
    /// Actions with what they are done to, such as `container.restart films`.
    Buttons,
}

#[derive(Clone, Copy, Serialize)]
pub struct Setting {
    pub name: &'static str,
    pub accepts: Accepts,
    pub required: bool,
}

const fn setting(name: &'static str, accepts: Accepts) -> Setting {
    Setting {
        name,
        accepts,
        required: false,
    }
}

const fn required(name: &'static str, accepts: Accepts) -> Setting {
    Setting {
        name,
        accepts,
        required: true,
    }
}

#[derive(Serialize)]
pub struct TileType {
    pub name: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    /// Its own settings. Every type also has those in `COMMON`.
    pub settings: &'static [Setting],
}

/// To add a tile type, add it here and give it a folder in `web/tiles/`.
pub const TILE_TYPES: [TileType; 28] = [
    TileType {
        name: "stat",
        label: "Number",
        about: "One reading as a large number with a scale",
        settings: &[
            required("metric", Accepts::Metric),
            setting("unit", Accepts::Unit),
            setting("min", Accepts::Number),
            setting("max", Accepts::Number),
            setting("warning", Accepts::Number),
            setting("critical", Accepts::Number),
        ],
    },
    TileType {
        name: "gauge",
        label: "Gauge",
        about: "One reading on a round scale",
        settings: &[
            required("metric", Accepts::Metric),
            setting("unit", Accepts::Unit),
            setting("min", Accepts::Number),
            setting("max", Accepts::Number),
            setting("warning", Accepts::Number),
            setting("critical", Accepts::Number),
        ],
    },
    TileType {
        name: "chart",
        label: "Chart",
        about: "Up to three readings over time",
        settings: &[
            required("metrics", Accepts::Metrics),
            setting("history", Accepts::History),
            setting("min", Accepts::Number),
            setting("max", Accepts::Number),
        ],
    },
    TileType {
        name: "heatmap",
        label: "Heat map",
        about: "One reading by day, over the last 12 months",
        settings: &[required("metric", Accepts::Metric)],
    },
    TileType {
        name: "timeline",
        label: "State timeline",
        about: "When containers, services or virtual machines ran, stopped or failed",
        settings: &[
            setting("show", Accepts::Show),
            setting("history", Accepts::History),
        ],
    },
    TileType {
        name: "system",
        label: "System",
        about: "Facts about this server",
        settings: &[],
    },
    TileType {
        name: "filesystems",
        label: "File systems",
        about: "Free space on each file system",
        settings: &[],
    },
    TileType {
        name: "launcher",
        label: "Your services",
        about: "The services you use, with links to their web pages",
        settings: &[],
    },
    TileType {
        name: "containers",
        label: "Containers",
        about: "Docker containers with their state, processor and memory",
        settings: &[],
    },
    TileType {
        name: "services",
        label: "Services",
        about: "What systemd runs, and what failed",
        settings: &[],
    },
    TileType {
        name: "timers",
        label: "Timers",
        about: "Work that starts at set times",
        settings: &[],
    },
    TileType {
        name: "processes",
        label: "Processes",
        about: "What runs, how busy it is, and a way to end it",
        settings: &[],
    },
    TileType {
        name: "status",
        label: "Status",
        about: "One small box for each container, service or virtual machine",
        settings: &[setting("show", Accepts::Show)],
    },
    TileType {
        name: "pools",
        label: "Pools",
        about: "Health and space of ZFS, Btrfs and RAID",
        settings: &[],
    },
    TileType {
        name: "drives",
        label: "Drives",
        about: "Health, temperature and age of each drive",
        settings: &[],
    },
    TileType {
        name: "shares",
        label: "Shares",
        about: "Folders shared over SMB and NFS, and who uses them",
        settings: &[],
    },
    TileType {
        name: "vms",
        label: "Virtual machines",
        about: "Stats, IP, power and console",
        settings: &[],
    },
    TileType {
        name: "gpu",
        label: "Graphics card",
        about: "Load, memory and power of the graphics card",
        settings: &[],
    },
    TileType {
        name: "ups",
        label: "UPS",
        about: "Battery, load and how long it lasts",
        settings: &[],
    },
    TileType {
        name: "logs",
        label: "Logs",
        about: "Lines of a log as they are written",
        settings: &[setting("source", Accepts::Log)],
    },
    TileType {
        name: "detail",
        label: "Details",
        about: "Everything about what you selected in another tile",
        settings: &[],
    },
    TileType {
        name: "actions",
        label: "Actions",
        about: "Buttons that start, stop or restart what you choose",
        settings: &[setting("buttons", Accepts::Buttons)],
    },
    TileType {
        name: "script",
        label: "Custom script",
        about: "What your own script says, run again and again",
        settings: &[
            setting("script", Accepts::Script),
            setting("every", Accepts::Seconds),
        ],
    },
    TileType {
        name: "live",
        label: "Live tile",
        about: "Text, number, table and more, updated by webhook",
        settings: &[
            setting("style", Accepts::Style),
            required("address", Accepts::Address),
            setting("updated_by", Accepts::Feed),
            setting("url", Accepts::Url),
            setting("script", Accepts::Script),
            setting("every", Accepts::Seconds),
        ],
    },
    TileType {
        name: "terminal",
        label: "Terminal",
        about: "A shell on this server, or inside a container",
        settings: &[setting("container", Accepts::Container)],
    },
    TileType {
        name: "updates",
        label: "Updates",
        about: "Packages that can be updated, and what they are",
        settings: &[],
    },
    TileType {
        name: "alerts",
        label: "Alerts",
        about: "What needs attention now",
        settings: &[],
    },
    TileType {
        name: "audit",
        label: "Action log",
        about: "Who did what, and when",
        settings: &[],
    },
];

pub const COMMON: [Setting; 3] = [
    setting("title", Accepts::Text),
    setting("on_click", Accepts::Click),
    setting("only_when", Accepts::Condition),
];

/// The page knows how long each one is.
pub const HISTORY: [&str; 7] = [
    "5 min", "15 min", "1 hour", "6 hours", "24 hours", "7 days", "30 days",
];

/// Other ways to show a reading than the usual one.
pub const UNITS: [(&str, &[&str]); 5] = [
    ("memp", &["free", "used", "%"]),
    ("disk", &["free", "used", "%"]),
    ("temp", &["°C", "°F"]),
    ("rx", &["B/s", "bit/s"]),
    ("tx", &["B/s", "bit/s"]),
];

/// What fits in one tile.
const MOST_BUTTONS: usize = 24;

/// What fills a live tile: whoever has its token, a web address, or a script.
pub const UPDATED_BY: [&str; 3] = ["push", "url", "script"];

/// What a status tile can show.
pub const SHOW: [&str; 3] = ["containers", "services", "vms"];

pub const LISTS: [&str; 3] = ["columns", "rows", "tabs"];
const MOST_METRICS: usize = 3;
const DEEPEST: usize = 12;
const MOST_PARTS: usize = 300;
const LONGEST_NAME: usize = 40;
const LONGEST_TITLE: usize = 60;

/// One part of a layout: a tile, or a list of parts.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Settings by name, with `size` and without the list.
    pub settings: Map<String, Value>,
    /// `columns`, `rows` or `tabs` with its parts. Nothing for a tile.
    pub list: Option<(&'static str, Vec<Node>)>,
    /// In a file: its number, counted from the top. From the page: the number of the part it
    /// was before, so that its comments can stay with it.
    pub from: Option<usize>,
    /// Where it starts in the file.
    pub line: usize,
    pub column: usize,
    /// Where the name of its list is.
    pub list_line: usize,
    pub list_column: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dashboard {
    pub name: String,
    /// Nothing for an empty dashboard.
    pub layout: Option<Node>,
}

impl Node {
    pub fn parts(&self) -> &[Node] {
        self.list.as_ref().map_or(&[], |(_, parts)| parts)
    }

    pub fn to_json(&self) -> Value {
        let mut map = self.settings.clone();
        if let Some((name, parts)) = &self.list {
            let parts = parts.iter().map(Self::to_json).collect();
            map.insert(name.to_string(), Value::Array(parts));
        }
        if let Some(from) = self.from {
            map.insert("from".into(), from.into());
        }
        Value::Object(map)
    }

    /// Whether both mean the same, wherever they came from.
    pub fn same(&self, other: &Self) -> bool {
        self.settings == other.settings
            && self.list.as_ref().map(|l| l.0) == other.list.as_ref().map(|l| l.0)
            && self.parts().len() == other.parts().len()
            && self
                .parts()
                .iter()
                .zip(other.parts())
                .all(|(a, b)| a.same(b))
    }
}

/// Checks a whole file.
pub fn check(item: &Item) -> Result<Dashboard, Mistake> {
    const SHAPE: &str = "a dashboard has a name and a layout";
    let Data::Map(entries) = &item.data else {
        return Err(Mistake::new(item.line, SHAPE));
    };
    let mut name = None;
    let mut layout = None;
    for (key, value) in entries {
        match key.name.as_str() {
            "version" if plain(value) == Some(&json!(1)) => {}
            "version" => return Err(Mistake::new(value.line, "version: use 1")),
            "name" => name = Some(text(key, value, LONGEST_NAME)?),
            "layout" => layout = Some(value),
            other => {
                let words = format!("\"{other}\" does not belong here; {SHAPE}");
                return Err(Mistake::new(key.line, words));
            }
        }
    }
    let (Some(name), Some(layout)) = (name, layout) else {
        return Err(Mistake::new(item.line, SHAPE));
    };
    if name.trim().is_empty() {
        return Err(Mistake::new(item.line, "name: give the dashboard a name"));
    }
    let layout = layout_of(layout)?;
    Ok(Dashboard { name, layout })
}

/// Checks a layout alone. Its parts are numbered in the order of the file.
pub fn layout_of(item: &Item) -> Result<Option<Node>, Mistake> {
    if item.is_empty() {
        return Ok(None);
    }
    part(item, 0, &mut 0).map(Some)
}

fn plain(item: &Item) -> Option<&Value> {
    match &item.data {
        Data::Plain(value) => Some(value),
        _ => None,
    }
}

fn text(key: &Key, item: &Item, longest: usize) -> Result<String, Mistake> {
    let text = match plain(item) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => {
            let words = format!("{} must be text; put it in quotes", key.name);
            return Err(Mistake::new(item.line, words));
        }
    };
    if text.chars().count() > longest || text.chars().any(char::is_control) {
        let words = format!("{}: use one line of at most {longest} letters", key.name);
        return Err(Mistake::new(item.line, words));
    }
    Ok(text)
}

fn number(key: &Key, item: &Item) -> Result<Value, Mistake> {
    match plain(item).and_then(Value::as_f64) {
        // Whole numbers look the same with and without a point, so they are kept as one kind.
        Some(n) if n.fract() == 0.0 && n.abs() < 1e15 => Ok(json!(n as i64)),
        Some(n) => Ok(json!(n)),
        None => Err(Mistake::new(
            item.line,
            format!("{} must be a number", key.name),
        )),
    }
}

fn one_of(key: &Key, item: &Item, choices: &[&str]) -> Result<Value, Mistake> {
    match plain(item).and_then(Value::as_str) {
        Some(value) if choices.contains(&value) => Ok(value.into()),
        _ => Err(Mistake::new(
            item.line,
            format!("{}: use one of {}", key.name, choices.join(", ")),
        )),
    }
}

/// In place of a metric: a UPS that runs on its battery, and alerts that nobody has seen.
const CONDITIONS: [&str; 2] = ["ups", "alerts"];

fn condition(key: &Key, item: &Item) -> Result<Value, Mistake> {
    let shape = || {
        Mistake::new(
            item.line,
            "only_when needs ups, alerts, or a metric, is (above or below) and value",
        )
    };
    if let Some(word) = plain(item).and_then(Value::as_str) {
        let known = CONDITIONS.contains(&word);
        return known.then(|| word.into()).ok_or_else(shape);
    }
    let Data::Map(entries) = &item.data else {
        return Err(shape());
    };
    let mut made = Map::new();
    for (key, value) in entries {
        let value = match key.name.as_str() {
            "metric" => one_of(key, value, &METRICS)?,
            "is" => one_of(key, value, &["above", "below"])?,
            "value" => number(key, value)?,
            _ => return Err(shape()),
        };
        made.insert(key.name.clone(), value);
    }
    if made.len() != 3 {
        return Err(Mistake::new(key.line, shape().text));
    }
    Ok(Value::Object(made))
}

/// `zoom`, `terminal`, `updates`, `dashboard:ID`, a thing such as `container:films`, an action
/// such as `container.restart films`, or the address of a web page.
fn click(key: &Key, item: &Item) -> Result<Value, Mistake> {
    let wanted = text(key, item, 300)?;
    let of = |start: &str| wanted.strip_prefix(start).is_some_and(logs::is_name);
    let page = ["http://", "https://"].iter().any(|start| {
        let rest = wanted.strip_prefix(start);
        rest.is_some_and(|rest| !rest.is_empty() && !rest.contains([' ', '"', '\\']))
    });
    let (op, target) = wanted.split_once(' ').unwrap_or((&wanted, ""));
    let good = CLICKS.contains(&&*wanted)
        || CLICK_THINGS.iter().any(|start| of(start))
        || page
        || actions::for_dashboards().any(|one| one.name == op && one.takes(target));
    if good {
        return Ok(wanted.into());
    }
    let words = format!(
        "{}: use {}, dashboard:ID, container:NAME, service:NAME, vm:NAME, pool:NAME, drive:NAME, an action such as container.restart films, or a web address",
        key.name,
        CLICKS.join(", ")
    );
    Err(Mistake::new(item.line, words))
}

const CLICKS: [&str; 3] = ["zoom", "terminal", "updates"];
const CLICK_THINGS: [&str; 6] = [
    "dashboard:",
    "container:",
    "service:",
    "vm:",
    "pool:",
    "drive:",
];

/// A unit that the metric does not have would show nothing useful.
fn fitting_unit(node: &Node) -> Result<(), String> {
    let (Some(unit), Some(metric)) = (node.settings.get("unit"), node.settings.get("metric"))
    else {
        return Ok(());
    };
    let units = UNITS.iter().find(|(name, _)| metric == name);
    let units = units.map_or(&[][..], |(_, units)| units);
    if units.iter().any(|one| unit == one) {
        return Ok(());
    }
    let metric = metric.as_str().unwrap_or_default();
    Err(if units.is_empty() {
        format!("unit: {metric} has only one unit, so leave this out")
    } else {
        format!("unit: use one of {} with {metric}", units.join(", "))
    })
}

fn accept(accepts: Accepts, key: &Key, item: &Item) -> Result<Value, Mistake> {
    match accepts {
        Accepts::Text => text(key, item, LONGEST_TITLE).map(Value::String),
        Accepts::Number => number(key, item),
        Accepts::Metric => one_of(key, item, &METRICS),
        Accepts::History => one_of(key, item, &HISTORY),
        Accepts::Condition => condition(key, item),
        Accepts::Show => one_of(key, item, &SHOW),
        Accepts::Log => {
            let source = text(key, item, 300)?;
            if source != "selected" && Log::parse(&source).is_none() {
                let words = format!(
                    "{}: use selected, all, kernel, container:NAME or service:NAME",
                    key.name
                );
                return Err(Mistake::new(item.line, words));
            }
            Ok(source.into())
        }
        Accepts::Container => {
            let name = text(key, item, 200)?;
            if !logs::is_name(&name) {
                let words = format!("{}: use the name of a container", key.name);
                return Err(Mistake::new(item.line, words));
            }
            Ok(name.into())
        }
        Accepts::Address => {
            let address = text(key, item, 40)?;
            if !live::is_address(&address) {
                let words = format!("{}: use small letters, digits and dashes", key.name);
                return Err(Mistake::new(item.line, words));
            }
            Ok(address.into())
        }
        Accepts::Style => one_of(key, item, &live::KINDS.map(|kind| kind.name)),
        Accepts::Feed => one_of(key, item, &UPDATED_BY),
        Accepts::Url => {
            let url = text(key, item, 300)?;
            if !scripts::is_url(&url) {
                let words = format!(
                    "{}: use an address such as https://localhost:9000/status.json",
                    key.name
                );
                return Err(Mistake::new(item.line, words));
            }
            Ok(url.into())
        }
        Accepts::Unit => text(key, item, 10).map(Value::String),
        Accepts::Script => {
            let longest = defaults::LONGEST_SCRIPT;
            let odd = |c: char| c.is_control() && !matches!(c, '\n' | '\t');
            match plain(item) {
                Some(Value::String(text))
                    if text.chars().count() <= longest && !text.contains(odd) =>
                {
                    Ok(text.clone().into())
                }
                _ => {
                    let words = format!(
                        "{}: use lines of text after a |, at most {longest} letters",
                        key.name
                    );
                    Err(Mistake::new(item.line, words))
                }
            }
        }
        Accepts::Seconds => {
            let range = defaults::SCRIPT_EVERY;
            let seconds = plain(item).and_then(Value::as_i64);
            let seconds = seconds.filter(|seconds| range.contains(seconds));
            seconds.map(Value::from).ok_or_else(|| {
                let (least, most) = range.into_inner();
                let words = format!("{}: use {least} to {most} seconds", key.name);
                Mistake::new(item.line, words)
            })
        }
        Accepts::Click => click(key, item),
        Accepts::Buttons => buttons(key, item),
        Accepts::Metrics => match &item.data {
            Data::List(list) if (1..=MOST_METRICS).contains(&list.len()) => list
                .iter()
                .map(|item| one_of(key, item, &METRICS))
                .collect(),
            _ => Err(Mistake::new(
                item.line,
                format!("{}: use a list of 1 to {MOST_METRICS} metrics", key.name),
            )),
        },
    }
}

fn buttons(key: &Key, item: &Item) -> Result<Value, Mistake> {
    let Data::List(list) = &item.data else {
        let words = format!("{}: use a list such as [container.restart films]", key.name);
        return Err(Mistake::new(item.line, words));
    };
    if !(1..=MOST_BUTTONS).contains(&list.len()) {
        let words = format!("{}: use 1 to {MOST_BUTTONS} buttons", key.name);
        return Err(Mistake::new(item.line, words));
    }
    let one = |item: &Item| {
        let button = text(key, item, 300)?;
        let (name, target) = button.split_once(' ').unwrap_or((&button, ""));
        match actions::for_dashboards().find(|op| op.name == name) {
            Some(op) if op.takes(target) => Ok(Value::String(button)),
            Some(_) if target.is_empty() => Err(Mistake::new(
                item.line,
                format!("{name} needs a name after it, such as {name} films"),
            )),
            Some(_) => Err(Mistake::new(
                item.line,
                format!("{name} cannot be done to \"{target}\""),
            )),
            None => {
                let names: Vec<_> = actions::for_dashboards().map(|op| op.name).collect();
                let words = format!("{}: use one of {}", key.name, names.join(", "));
                Err(Mistake::new(item.line, words))
            }
        }
    };
    list.iter().map(one).collect()
}

/// Checks one part and everything in it. `count` numbers the parts.
fn part(item: &Item, depth: usize, count: &mut usize) -> Result<Node, Mistake> {
    const SHAPE: &str = "each part of a layout is a tile with a type, or has columns, rows or tabs";
    let Data::Map(entries) = &item.data else {
        return Err(Mistake::new(item.line, SHAPE));
    };
    if depth > DEEPEST {
        let words = format!("a layout can be at most {DEEPEST} levels deep");
        return Err(Mistake::new(item.line, words));
    }
    let mut node = Node {
        settings: Map::new(),
        list: None,
        from: Some(*count),
        line: item.line,
        column: item.column,
        list_line: 0,
        list_column: 0,
    };
    *count += 1;
    if *count > MOST_PARTS {
        let words = format!("a dashboard can have at most {MOST_PARTS} parts");
        return Err(Mistake::new(item.line, words));
    }
    let find = |name: &str| entries.iter().find(|(key, _)| key.name == name);
    let list = LISTS.into_iter().find(|name| find(name).is_some());
    if item.line == 0 {
        let from = find("from").and_then(|(_, item)| plain(item)?.as_u64());
        node.from = from.map(|n| n as usize);
    }
    if let Some(name) = list {
        let (key, value) = find(name).unwrap();
        for (key, value) in entries {
            let value = match key.name.as_str() {
                other if other == name => continue,
                "size" => size(key, value)?,
                "from" if item.line == 0 => continue,
                "open_tab" if name == "tabs" => number(key, value)?,
                other => {
                    let words = format!("\"{other}\" cannot be beside {name}");
                    return Err(Mistake::new(key.line, words));
                }
            };
            node.settings.insert(key.name.clone(), value);
        }
        let parts = match &value.data {
            Data::List(parts) if !parts.is_empty() => parts,
            _ => {
                let words = format!("{name} needs a list of tiles");
                return Err(Mistake::new(value.line, words));
            }
        };
        let parts: Result<Vec<_>, _> = parts.iter().map(|p| part(p, depth + 1, count)).collect();
        let parts = parts?;
        if name == "tabs"
            && let Some(bad) = parts.iter().find(|p| p.list.is_some())
        {
            return Err(Mistake::new(bad.line, "tabs can only hold tiles"));
        }
        node.list = Some((name, parts));
        (node.list_line, node.list_column) = (key.line, key.column);
        return Ok(node);
    }
    let Some((_, kind)) = find("type") else {
        return Err(Mistake::new(item.line, SHAPE));
    };
    let name = plain(kind).and_then(Value::as_str).unwrap_or_default();
    let tile = TILE_TYPES.iter().find(|t| t.name == name);
    // A tile of a plugin is named plugin/tile. A plugin that is missing is not a mistake in
    // the file: its tile says so, and keeps its settings.
    let of_plugin = name.split_once('/').is_some_and(|(plugin, tile)| {
        let good = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        !plugin.is_empty() && !tile.is_empty() && (plugin.to_string() + tile).chars().all(good)
    });
    if tile.is_none() && !of_plugin {
        let names: Vec<_> = TILE_TYPES.iter().map(|t| t.name).collect();
        let words = format!("type: use one of {}", names.join(", "));
        return Err(Mistake::new(kind.line, words));
    }
    let own = tile.map_or(&[][..], |t| t.settings);
    for (key, value) in entries {
        let known = COMMON.iter().chain(own).find(|s| s.name == key.name);
        let value = match (key.name.as_str(), known) {
            ("type", _) => name.into(),
            ("size", _) => size(key, value)?,
            ("from", _) if item.line == 0 => continue,
            (_, Some(setting)) => accept(setting.accepts, key, value)?,
            (_, None) if of_plugin => to_json(value),
            (other, None) => {
                let names: Vec<_> = COMMON.iter().chain(own).map(|s| s.name).collect();
                let words = format!(
                    "\"{other}\" is not a setting of {name}; it has {}",
                    names.join(", ")
                );
                return Err(Mistake::new(key.line, words));
            }
        };
        node.settings.insert(key.name.clone(), value);
    }
    if let Some(missing) = own
        .iter()
        .find(|s| s.required && !node.settings.contains_key(s.name))
    {
        let words = format!("this {name} tile needs a {}", missing.name);
        return Err(Mistake::new(item.line, words));
    }
    if tile.is_some()
        && let Err(words) = fitting_unit(&node)
    {
        let line = find("unit").map_or(item.line, |(key, _)| key.line);
        return Err(Mistake::new(line, words));
    }
    Ok(node)
}

fn size(key: &Key, item: &Item) -> Result<Value, Mistake> {
    let size = number(key, item)?;
    if size.as_f64().is_some_and(|n| n > 0.0 && n <= 1e6) {
        return Ok(size);
    }
    Err(Mistake::new(item.line, "size must be a number above 0"))
}

fn to_json(item: &Item) -> Value {
    match &item.data {
        Data::Plain(value) => value.clone(),
        Data::List(list) => list.iter().map(to_json).collect(),
        Data::Map(map) => map
            .iter()
            .map(|(key, value)| (key.name.clone(), to_json(value)))
            .collect::<Map<_, _>>()
            .into(),
    }
}

/// A JSON Schema for dashboard files, so text editors can suggest names and check them.
pub fn schema() -> Value {
    let accepts = |accepts| match accepts {
        Accepts::Text => json!({ "type": "string", "maxLength": LONGEST_TITLE }),
        Accepts::Number => json!({ "type": "number" }),
        Accepts::Metric => json!({ "enum": METRICS }),
        Accepts::History => json!({ "enum": HISTORY }),
        Accepts::Show => json!({ "enum": SHOW }),
        Accepts::Log => json!({
            "type": "string", "pattern": "^(selected|all|kernel|(container|service):.+)$",
        }),
        Accepts::Container => json!({ "type": "string" }),
        Accepts::Script => json!({ "type": "string", "maxLength": defaults::LONGEST_SCRIPT }),
        Accepts::Seconds => json!({
            "type": "integer", "minimum": defaults::SCRIPT_EVERY.start(),
            "maximum": defaults::SCRIPT_EVERY.end(),
        }),
        Accepts::Address => json!({ "type": "string", "pattern": "^[a-z0-9-]{1,40}$" }),
        Accepts::Style => json!({ "enum": live::KINDS.map(|kind| kind.name) }),
        Accepts::Feed => json!({ "enum": UPDATED_BY }),
        Accepts::Url => json!({
            "type": "string", "maxLength": 300, "pattern": "^https?://[^\\s'\"`\\\\]+$",
        }),
        Accepts::Unit => {
            let units: std::collections::BTreeSet<_> =
                UNITS.iter().flat_map(|(_, units)| units.iter()).collect();
            json!({ "enum": units })
        }
        Accepts::Click => json!({
            "type": "string",
            "pattern": "^(zoom|terminal|updates|(dashboard|container|service|vm|pool|drive):.+|https?://.+|server\\.(reboot|shutdown)|(container|service|vm|timer|pool|drive)\\.[a-z]+ .+)$",
        }),
        Accepts::Buttons => json!({
            "type": "array", "minItems": 1, "maxItems": MOST_BUTTONS,
            "items": {
                "type": "string",
                "pattern": "^(server\\.(reboot|shutdown)|(container|service|vm|timer|pool|drive)\\.[a-z]+ .+)$",
            },
        }),
        Accepts::Metrics => json!({
            "type": "array", "items": { "enum": METRICS },
            "minItems": 1, "maxItems": MOST_METRICS,
        }),
        Accepts::Condition => json!({ "anyOf": [
            { "enum": CONDITIONS },
            {
                "type": "object", "additionalProperties": false,
                "required": ["metric", "is", "value"],
                "properties": {
                    "metric": { "enum": METRICS },
                    "is": { "enum": ["above", "below"] },
                    "value": { "type": "number" },
                },
            },
        ] }),
    };
    let size = json!({ "type": "number", "exclusiveMinimum": 0 });
    let mut parts: Vec<Value> = TILE_TYPES
        .iter()
        .map(|tile| {
            let mut settings = Map::new();
            settings.insert("type".into(), json!({ "const": tile.name }));
            settings.insert("size".into(), size.clone());
            for setting in COMMON.iter().chain(tile.settings) {
                settings.insert(setting.name.into(), accepts(setting.accepts));
            }
            let needed = tile.settings.iter().filter(|s| s.required).map(|s| s.name);
            let needed: Vec<_> = ["type"].into_iter().chain(needed).collect();
            json!({
                "title": tile.label, "description": tile.about, "type": "object",
                "properties": settings, "required": needed, "additionalProperties": false,
            })
        })
        .collect();
    parts.push(json!({
        "title": "Tile of a plugin", "type": "object", "required": ["type"],
        "properties": { "type": { "type": "string", "pattern": "^[a-z0-9-]+/[a-z0-9-]+$" } },
    }));
    for name in LISTS {
        let list = json!({ "type": "array", "minItems": 1, "items": { "$ref": "#/$defs/part" } });
        let mut settings = json!({ name: list, "size": size });
        if name == "tabs" {
            settings["open_tab"] = json!({ "type": "integer", "minimum": 1 });
        }
        parts.push(json!({
            "title": name, "type": "object", "properties": settings,
            "required": [name], "additionalProperties": false,
        }));
    }
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "Dashboard",
        "type": "object",
        "properties": {
            "version": { "const": 1 },
            "name": { "type": "string", "maxLength": LONGEST_NAME },
            "layout": { "anyOf": [
                { "$ref": "#/$defs/part" },
                { "type": "null" },
                { "type": "object", "maxProperties": 0 },
            ] },
        },
        "required": ["name", "layout"],
        "additionalProperties": false,
        "$defs": { "part": { "anyOf": parts } },
    })
}

#[cfg(test)]
mod tests {
    use super::{super::yaml::read, *};

    fn parse(text: &str) -> Result<Dashboard, Mistake> {
        check(&read(text)?)
    }

    #[test]
    fn mistakes_are_named_with_their_line() {
        let tile = |lines: &str| format!("name: A\nlayout:\n  type: {lines}\n");
        let deep = format!(
            "name: A\nlayout: {}{{type: audit}}{}\n",
            "{rows: [".repeat(13),
            "]}".repeat(13)
        );
        let cases = [
            ("- a\n".to_string(), 1, "a name and a layout"),
            ("name: A\n".into(), 1, "a name and a layout"),
            ("name: A\nlayout: {}\ncolour: red\n".into(), 3, "colour"),
            ("version: 2\nname: A\nlayout: {}\n".into(), 1, "use 1"),
            ("name: ' '\nlayout: {}\n".into(), 1, "give the"),
            ("name: true\nlayout: {}\n".into(), 1, "quotes"),
            ("name: A\nlayout: 5\n".into(), 2, "is a tile"),
            ("name: A\nlayout:\n  rows: []\n".into(), 3, "list of tiles"),
            ("name: A\nlayout:\n  size: 5\n".into(), 3, "is a tile"),
            (
                "name: A\nlayout:\n  rows:\n    - type: audit\n  title: x\n".into(),
                5,
                "beside rows",
            ),
            (
                "name: A\nlayout:\n  tabs:\n    - rows: [{type: audit}]\n".into(),
                4,
                "only hold tiles",
            ),
            (tile("graph"), 3, "use one of stat"),
            (tile("stat"), 3, "needs a metric"),
            (tile("stat\n  metric: heat"), 4, "use one of cpu"),
            (tile("stat\n  metric: cpu\n  max: big"), 5, "a number"),
            (
                tile("stat\n  metric: cpu\n  metrics: [cpu]"),
                5,
                "not a setting",
            ),
            (tile("stat\n  metric: cpu\n  size: 0"), 5, "above 0"),
            (
                tile("chart\n  metrics: [cpu, memp, temp, load]"),
                4,
                "1 to 3",
            ),
            (tile("chart\n  metrics: []"), 4, "1 to 3"),
            (
                tile("chart\n  metrics: [cpu]\n  history: 2 weeks"),
                5,
                "15 min",
            ),
            (
                tile("audit\n  only_when: {metric: cpu, is: above}"),
                4,
                "only_when needs",
            ),
            (tile("audit\n  only_when: cpu"), 4, "only_when needs"),
            (tile("audit\n  title: \"a\\nb\""), 4, "one line"),
            (tile("audit\n  from: 3"), 4, "not a setting"),
            (tile("/x"), 3, "use one of"),
            (deep, 2, "12 levels"),
        ];
        for (text, line, words) in cases {
            let mistake = parse(&text).unwrap_err();
            assert!(mistake.text.contains(words), "{text}\n{mistake}");
            assert_eq!(mistake.line, line, "{text}\n{mistake}");
        }
        let many = "\n    - type: audit".repeat(300);
        assert!(parse(&format!("name: A\nlayout:\n  rows:{many}\n")).is_err());
    }

    #[test]
    fn a_click_leads_to_something_known() {
        let tile = |click: &str| {
            let text = format!("name: A\nlayout:\n  type: audit\n  on_click: \"{click}\"\n");
            parse(&text).map(|made| made.layout.unwrap().settings["on_click"].clone())
        };
        for good in [
            "zoom",
            "terminal",
            "updates",
            "dashboard:home",
            "container:films",
            "service:a@b",
            "pool:tank",
            "drive:sda",
            "vm:win11",
            "vm.start Windows 11",
            "container.restart films",
            "server.reboot",
            "https://example.org/a?b=c",
        ] {
            assert_eq!(tile(good), Ok(json!(good)));
        }
        for bad in [
            "explode",
            "dashboard:",
            "container:-a",
            "container.restart",
            "server.reboot now",
            "https://",
            "https://a b",
            "javascript:alert",
            "person.allow kim",
        ] {
            let mistake = tile(bad).unwrap_err();
            assert!(mistake.text.contains("a web address"), "{mistake}");
            assert_eq!(mistake.line, 4);
        }
    }

    #[test]
    fn units_fit_the_reading() {
        let tile = |lines: &str| {
            parse(&format!(
                "name: A\nlayout:\n  type: gauge\n  metric: {lines}\n"
            ))
        };
        for good in [
            "memp\n  unit: used",
            "temp\n  unit: °F",
            "rx\n  unit: bit/s",
            "cpu",
        ] {
            assert!(tile(good).is_ok(), "{good}");
        }
        for (bad, words) in [
            ("memp\n  unit: °F", "one of free, used, % with memp"),
            ("cpu\n  unit: free", "only one unit"),
        ] {
            let mistake = tile(bad).unwrap_err();
            assert!(mistake.text.contains(words), "{mistake}");
            assert_eq!(mistake.line, 5);
        }
    }

    #[test]
    fn buttons_are_actions_that_exist() {
        let tile = |buttons: &str| {
            parse(&format!(
                "name: A\nlayout:\n  type: actions\n  buttons: {buttons}\n"
            ))
        };
        let good = tile("[container.restart films, server.reboot]").unwrap();
        assert_eq!(
            good.layout.unwrap().to_json()["buttons"],
            json!(["container.restart films", "server.reboot"])
        );
        for (buttons, words) in [
            ("server.reboot", "use a list"),
            ("[]", "1 to"),
            ("[container.restart]", "needs a name"),
            ("[container.restart -a]", "cannot be done to"),
            ("[server.reboot now]", "cannot be done to"),
            ("[explode films]", "use one of container"),
        ] {
            let mistake = tile(buttons).unwrap_err();
            assert!(mistake.text.contains(words), "{buttons}: {mistake}");
            assert_eq!(mistake.line, 4);
        }
        let most = |count| tile(&format!("[{}]", vec!["server.reboot"; count].join(", ")));
        assert!(most(MOST_BUTTONS).is_ok());
        assert!(most(MOST_BUTTONS + 1).is_err());
    }

    #[test]
    fn a_tile_can_wait_for_the_ups_or_for_alerts() {
        let with = |when: &str| {
            let text = format!("name: A\nlayout: {{type: audit, only_when: {when}}}\n");
            parse(&text).map(|one| one.layout.unwrap().to_json()["only_when"].clone())
        };
        assert_eq!(with("ups").unwrap(), "ups");
        assert_eq!(with("alerts").unwrap(), "alerts");
        assert!(with("disk").unwrap_err().text.contains("ups, alerts"));
    }

    #[test]
    fn reads_every_kind_of_part_and_numbers_them() {
        let text = "\
version: 1
name: 2027
layout:
  columns:
    - {type: stat, metric: cpu, size: 25.0, max: 90.5}
    - open_tab: 2
      tabs:
        - {type: chart, metrics: [cpu], only_when: {metric: temp, is: below, value: 5}}
        - {type: agent-tasks/task, colour: red}
";
        let dashboard = parse(text).unwrap();
        assert_eq!(dashboard.name, "2027");
        let expected = json!({ "from": 0, "columns": [
            { "from": 1, "type": "stat", "metric": "cpu", "size": 25, "max": 90.5 },
            { "from": 2, "open_tab": 2, "tabs": [
                { "from": 3, "type": "chart", "metrics": ["cpu"],
                  "only_when": { "metric": "temp", "is": "below", "value": 5 } },
                { "from": 4, "type": "agent-tasks/task", "colour": "red" },
            ] },
        ] });
        let layout = dashboard.layout.unwrap();
        assert_eq!(layout.to_json(), expected);
        let again = layout_of(&Item::from_json(&expected)).unwrap().unwrap();
        assert!(again.same(&layout));
        assert_eq!(again.parts()[1].from, Some(2));
        assert!(parse("name: A\nlayout: {}\n").unwrap().layout.is_none());
        assert!(parse("name: A\nlayout:\n").unwrap().layout.is_none());
    }

    #[test]
    fn the_schema_lists_every_type_and_setting() {
        let schema = schema().to_string();
        for tile in &TILE_TYPES {
            assert!(schema.contains(&format!("{{\"const\":\"{}\"}}", tile.name)));
            for setting in tile.settings {
                assert!(schema.contains(&format!("\"{}\":", setting.name)));
            }
        }
    }

    #[test]
    fn the_page_has_every_tile_type_and_length_of_history() {
        let page = include_str!("../../../../web/settings.js");
        for name in HISTORY {
            assert!(page.contains(&format!("\"{name}\":")), "{name}");
        }
        let tiles = include_str!("../../../../web/tiles/index.js");
        for tile in &TILE_TYPES {
            assert!(tiles.contains(&format!("./{}/tile.js", tile.name)));
        }
    }

    #[test]
    fn only_equal_layouts_are_the_same() {
        let layout = |text: &str| {
            let text = format!("name: A\nlayout: {text}\n");
            parse(&text).unwrap().layout.unwrap()
        };
        let one = layout("{columns: [{type: audit}, {type: system}]}");
        assert!(one.same(&layout("{columns: [{type: audit}, {type: system}]}")));
        for other in [
            "{size: 50, columns: [{type: audit}, {type: system}]}",
            "{rows: [{type: audit}, {type: system}]}",
            "{columns: [{type: audit}, {type: system}, {type: audit}]}",
            "{columns: [{type: audit}, {type: audit}]}",
            "{columns: [{type: system}, {type: audit}]}",
        ] {
            assert!(!one.same(&layout(other)), "{other}");
            assert!(!layout(other).same(&one), "{other}");
        }
    }

    #[test]
    fn limits_are_as_large_as_they_say() {
        let named = |n: usize| parse(&format!("name: {}\nlayout:\n", "é".repeat(n)));
        assert!(named(LONGEST_NAME).is_ok());
        assert!(named(LONGEST_NAME + 1).is_err());

        let nested = |levels: usize| {
            let (open, close) = ("{rows: [".repeat(levels), "]}".repeat(levels));
            parse(&format!("name: A\nlayout: {open}{{type: audit}}{close}\n"))
        };
        assert!(nested(DEEPEST).is_ok());
        assert!(nested(DEEPEST + 1).is_err());

        // The list itself counts as one part.
        let many = |tiles: usize| {
            let tiles = "  - type: audit\n".repeat(tiles);
            parse(&format!("name: A\nlayout:\n  rows:\n{tiles}"))
        };
        assert!(many(MOST_PARTS - 1).is_ok());
        assert!(many(MOST_PARTS).is_err());
    }

    #[test]
    fn settings_for_the_page_alone_are_refused_in_a_file() {
        for part in [
            "{from: 0, rows: [{type: audit}]}",
            "{open_tab: 1, rows: [{type: audit}]}",
        ] {
            let text = format!("name: A\nlayout: {part}\n");
            assert!(parse(&text).is_err(), "{part}");
        }
    }
}
