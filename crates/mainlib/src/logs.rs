//! Lines of a log, in one shape whether they come from the journal or from a container.

use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::defaults;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Line {
    pub at: Option<u64>,
    /// How serious the program says it is: 0 to 3 is an error, 4 a warning, 7 the least.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    /// The program that wrote it, where a log has more than one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub text: String,
    /// Not from the log: something to know about it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub note: bool,
    /// Nothing more will come until something changes, so there is no use in asking again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub end: bool,
}

impl Line {
    pub fn note(text: &str) -> Self {
        Self {
            text: text.into(),
            note: true,
            ..Self::default()
        }
    }

    pub fn end(text: &str) -> Self {
        Self {
            end: true,
            ..Self::note(text)
        }
    }
}

/// Which log.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Log {
    /// The whole journal of the server.
    All,
    Kernel,
    Service(String),
    Container(String),
}

impl Log {
    /// Reads `all`, `kernel`, `service:NAME` or `container:NAME`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.split_once(':') {
            None if text == "all" => Some(Self::All),
            None if text == "kernel" => Some(Self::Kernel),
            Some(("service", name)) if is_name(name) => Some(Self::Service(name.into())),
            Some(("container", name)) if is_name(name) => Some(Self::Container(name.into())),
            _ => None,
        }
    }

    /// The arguments for `journalctl`, or nothing if the log is not in the journal.
    pub fn journal(&self) -> Option<Vec<String>> {
        let which = match self {
            Self::All => vec![],
            Self::Kernel => vec!["--dmesg".into()],
            // One word, so a name can never become an option.
            Self::Service(name) => vec![format!("--unit={name}.service")],
            Self::Container(_) => return None,
        };
        let mut args = vec![
            "--output=json".into(),
            "--follow".into(),
            // Else it leaves out the text of lines over 4096 letters.
            "--all".into(),
            format!("--lines={}", defaults::LOG_LINES),
        ];
        args.extend(which);
        Some(args)
    }
}

/// Names of services and containers. Systemd also uses `@`, `:` and `\`.
pub fn is_name(name: &str) -> bool {
    let good =
        |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '@' | ':' | '\\');
    (1..=255).contains(&name.len()) && !name.starts_with('-') && name.chars().all(good)
}

/// Takes out colours and other control codes that programs write for a terminal.
pub fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut letters = text.trim_end().chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '\u{1b}' if letters.next_if_eq(&'[').is_some() => {
                // Ends with the first letter after the numbers.
                letters.find(|c| ('@'..='~').contains(c));
            }
            '\t' => out.push_str("  "),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

pub const ONLY_YOURS: &str = "You only see your own lines. To see all of them, an administrator can add you to the group systemd-journal; then sign in again.";

/// Where the journal is, on disk or until the next start.
pub const JOURNALS: [&str; 2] = ["/var/log/journal", "/run/log/journal"];

/// Whether this program may not read the journal of the system. `journalctl` does not always
/// say so: systemd 262 is silent when the person has lines of their own.
pub fn is_kept_out(journals: &[&Path]) -> bool {
    let denied = |e: &io::Error| e.kind() == io::ErrorKind::PermissionDenied;
    journals.iter().any(|journal| match fs::read_dir(journal) {
        Ok(folder) => folder.flatten().any(|folder| {
            let file = fs::File::open(folder.path().join("system.journal"));
            file.is_err_and(|e| denied(&e))
        }),
        Err(error) => denied(&error),
    })
}

/// What `journalctl` says beside the lines, in words that help. Nothing if it only explains
/// what was said before.
pub fn journal_note(text: &str) -> Option<&str> {
    let text = text.trim();
    if text.contains("not seeing messages") || text.contains("insufficient permissions") {
        return Some(ONLY_YOURS);
    }
    let known = ["Users in", "Pass -q", "groups can"];
    (!text.is_empty() && !known.iter().any(|start| text.starts_with(start))).then_some(text)
}

/// Said when a person has no lines of their own, and may not read those of others.
pub const NOTHING: &str = "There are no lines of your own. To see all of them, an administrator can add you to the group systemd-journal; then sign in again.";

/// Whether `journalctl` says that it found nothing that this person may read, and stops.
pub fn sees_nothing(text: &str) -> bool {
    text.contains("No journal files were opened")
}

/// One line of `journalctl --output=json`.
pub fn from_journal(text: &str, one_service: bool) -> Option<Line> {
    let entry: Value = serde_json::from_str(text).ok()?;
    let number = |name: &str| entry[name].as_str()?.parse::<u64>().ok();
    let message = match &entry["MESSAGE"] {
        Value::String(text) => text.clone(),
        // The journal writes text with odd bytes in it as a list of numbers.
        Value::Array(bytes) => {
            let bytes: Vec<u8> = bytes
                .iter()
                .filter_map(|b| b.as_u64()?.try_into().ok())
                .collect();
            String::from_utf8_lossy(&bytes).into_owned()
        }
        _ => return None,
    };
    let from = ["SYSLOG_IDENTIFIER", "_COMM"]
        .iter()
        .find_map(|name| entry[*name].as_str());
    let mut text = clean(&message);
    if text.len() > defaults::LONGEST_LOG_LINE {
        text = text
            .chars()
            .take(defaults::LONGEST_LOG_LINE / 4)
            .collect::<String>()
            + "…";
    }
    Some(Line {
        at: number("__REALTIME_TIMESTAMP").map(|us| us / 1000),
        level: number("PRIORITY").and_then(|n| n.try_into().ok()),
        from: from.filter(|_| !one_service).map(clean),
        text,
        ..Line::default()
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn logs_are_named_and_nothing_else_is() {
        assert_eq!(Log::parse("all"), Some(Log::All));
        assert_eq!(Log::parse("kernel"), Some(Log::Kernel));
        let user = Log::parse("service:user@1000").unwrap();
        assert!(
            user.journal()
                .unwrap()
                .contains(&"--unit=user@1000.service".into())
        );
        let web = Log::parse("container:web-1").unwrap();
        assert_eq!((web.journal(), web), (None, Log::Container("web-1".into())));
        for bad in [
            "",
            "everything",
            "service:",
            "service:-x",
            "container:a/b",
            "service:a b",
            "file:x",
        ] {
            assert_eq!(Log::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn codes_for_a_terminal_are_taken_out() {
        assert_eq!(
            clean("\u{1b}[1;31mred\u{1b}[0m\tand\u{7} more \r\n"),
            "red  and more"
        );
        assert_eq!(clean("  kept"), "  kept");
        assert_eq!(clean("\u{1b}["), "");
    }

    #[test]
    fn it_is_known_who_may_not_read_the_journal() {
        use std::os::unix::fs::PermissionsExt;
        let name = format!("mainlib-journal-{}", std::process::id());
        let journal = std::env::temp_dir().join(name);
        assert!(!is_kept_out(&[&journal]), "there is no journal");
        fs::create_dir_all(journal.join("machine")).unwrap();
        assert!(!is_kept_out(&[&journal]), "it is empty");
        let file = journal.join("machine/system.journal");
        fs::write(&file, "").unwrap();
        assert!(!is_kept_out(&[&journal]));
        // Nothing is closed to root
        if !nix::unistd::geteuid().is_root() {
            let close = |path: &Path| {
                fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
            };
            close(&file);
            assert!(is_kept_out(&[&journal]));
            fs::remove_file(&file).unwrap();
            assert!(!is_kept_out(&[&journal]));
            close(&journal);
            assert!(is_kept_out(&[Path::new("/no/such"), &journal]));
            fs::set_permissions(&journal, fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::remove_dir_all(&journal).unwrap();
    }

    #[test]
    fn notes_of_the_journal_say_what_to_do() {
        let hint = "Hint: You are currently not seeing messages from other users and the system.";
        assert!(journal_note(hint).unwrap().contains("systemd-journal"));
        let more = "      Users in groups 'adm', 'systemd-journal' can see all messages.";
        assert_eq!(journal_note(more), None);
        assert_eq!(journal_note("      Pass -q to turn off this notice."), None);
        assert_eq!(journal_note(" "), None);
        assert_eq!(journal_note("disk error"), Some("disk error"));
        assert!(sees_nothing(
            "No journal files were opened due to insufficient permissions."
        ));
        assert!(!sees_nothing(hint));
    }

    #[test]
    fn journal_lines_keep_time_level_and_text() {
        let entry = json!({ "__REALTIME_TIMESTAMP": "1798088237604332", "PRIORITY": "3",
            "SYSLOG_IDENTIFIER": "nginx", "MESSAGE": "no space" });
        let line = from_journal(&entry.to_string(), false).unwrap();
        assert_eq!(line.at, Some(1_798_088_237_604));
        assert_eq!((line.level, &*line.text), (Some(3), "no space"));
        assert_eq!(line.from.as_deref(), Some("nginx"));
        assert_eq!(from_journal(&entry.to_string(), true).unwrap().from, None);
        let bytes = json!({ "MESSAGE": [104, 105, 255], "_COMM": "x" }).to_string();
        let line = from_journal(&bytes, false).unwrap();
        assert_eq!(
            (&*line.text, line.from.as_deref()),
            ("hi\u{fffd}", Some("x"))
        );
        let long = json!({ "MESSAGE": "é".repeat(20_000) }).to_string();
        let line = from_journal(&long, true).unwrap();
        assert!(line.text.len() < defaults::LONGEST_LOG_LINE && line.text.ends_with('…'));
        assert_eq!(from_journal("-- cursor", true), None);
        assert_eq!(from_journal("{}", true), None);
    }

    #[test]
    fn the_end_of_a_log_is_a_note_that_ends_it() {
        let end = Line::end("gone");
        assert!(end.end && end.note);
        assert!(!Line::note("still here").end);
        let whole = "a".repeat(defaults::LONGEST_LOG_LINE);
        let entry = json!({ "MESSAGE": whole, "__REALTIME_TIMESTAMP": "2001999" }).to_string();
        let line = from_journal(&entry, true).unwrap();
        assert_eq!((line.at, line.text.len()), (Some(2001), whole.len()));
    }
}
