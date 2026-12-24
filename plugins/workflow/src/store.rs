//! The plugin's database: every run, and the workflows whose schedule or alert is on. A run is
//! saved before its steps start, so it can carry on after the program was started again.

use std::{path::Path, sync::Mutex};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::{
    run::{Run, RunState},
    workflow::Workflow,
};

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS runs (
  id INTEGER PRIMARY KEY AUTOINCREMENT, file TEXT NOT NULL, over INTEGER NOT NULL,
  kept INTEGER NOT NULL, started INTEGER NOT NULL, data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS runs_file ON runs (file, id);
CREATE TABLE IF NOT EXISTS turned_on (
  file TEXT PRIMARY KEY, version TEXT NOT NULL, workflow TEXT NOT NULL, last TEXT NOT NULL
) WITHOUT ROWID;
";
pub const RUNS_KEPT_MS: u64 = 90 * 24 * 3_600_000;

pub struct Store(Mutex<Connection>);

/// A workflow that starts by itself. It is a copy from when a person turned it on, so a later
/// change to the file runs only after a person turns that on too.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnedOn {
    pub file: String,
    pub version: String,
    pub workflow: Workflow,
    /// The minute its schedule last started a run.
    pub last: String,
}

/// The server's own time.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalTime {
    /// 0 is Sunday.
    pub weekday: usize,
    /// Such as "2026-03-01 04:30".
    pub minute: String,
}

/// One line in the list of runs.
#[derive(Debug, PartialEq, Serialize)]
pub struct Brief {
    pub id: i64,
    pub by: String,
    pub state: RunState,
    pub started: u64,
    pub ended: Option<u64>,
}

type Answer<T> = Result<T, String>;

fn words(error: rusqlite::Error) -> String {
    format!("the database cannot be used: {error}")
}

fn json<T: Serialize>(value: &T) -> Answer<String> {
    serde_json::to_string(value).map_err(|error| error.to_string())
}

impl Store {
    pub fn open(file: &Path) -> Answer<Self> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        let open = || {
            let db = Connection::open(file)?;
            db.pragma_update(None, "journal_mode", "WAL")?;
            db.execute_batch(TABLES)?;
            Ok(db)
        };
        open().map(|db| Self(Mutex::new(db))).map_err(words)
    }

    fn with<T>(&self, job: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Answer<T> {
        // A crash while it was locked cannot leave half a change, because SQLite undoes it.
        let db = self.0.lock().unwrap_or_else(|broken| broken.into_inner());
        job(&db).map_err(words)
    }

    /// A number for a new run. It is never used twice.
    pub fn new_run(&self, file: &str, now: u64) -> Answer<i64> {
        self.with(|db| {
            db.execute(
                "INSERT INTO runs (file, over, kept, started, data) VALUES (?1, 1, 0, ?2, '')",
                params![file, now as i64],
            )?;
            Ok(db.last_insert_rowid())
        })
    }

    pub fn save(&self, run: &Run) -> Answer<()> {
        let data = json(run)?;
        self.with(|db| {
            db.execute(
                "UPDATE runs SET over = ?2, kept = ?3, data = ?4 WHERE id = ?1",
                params![run.id, run.state.is_over(), run.is_kept(), data],
            )
            .map(|_| ())
        })
    }

    pub fn run(&self, id: i64) -> Answer<Option<Run>> {
        let data = self.with(|db| {
            let query = "SELECT data FROM runs WHERE id = ?1";
            db.query_row(query, [id], |row| row.get::<_, String>(0))
                .optional()
        })?;
        Ok(data.and_then(|data| serde_json::from_str(&data).ok()))
    }

    /// Runs that were not over when the program ended.
    pub fn unfinished(&self) -> Answer<Vec<Run>> {
        self.runs("SELECT data FROM runs WHERE over = 0 ORDER BY id", "")
    }

    /// The newest runs of one workflow, newest first.
    pub fn latest(&self, file: &str) -> Answer<Vec<Brief>> {
        let query =
            "SELECT data FROM runs WHERE file = ?1 AND data != '' ORDER BY id DESC LIMIT 30";
        let brief = |run: Run| Brief {
            id: run.id,
            by: run.by,
            state: run.state,
            started: run.started,
            ended: run.ended,
        };
        Ok(self.runs(query, file)?.into_iter().map(brief).collect())
    }

    /// Rows that this version cannot read are left out, so one of them never hides the rest.
    fn runs(&self, query: &str, file: &str) -> Answer<Vec<Run>> {
        let rows = self.with(|db| {
            let mut query = db.prepare_cached(query)?;
            let read = |row: &rusqlite::Row| row.get::<_, String>(0);
            match query.parameter_count() {
                0 => query.query_map([], read)?.collect::<Result<Vec<_>, _>>(),
                _ => query.query_map([file], read)?.collect(),
            }
        })?;
        Ok(rows
            .iter()
            .filter_map(|data| serde_json::from_str(data).ok())
            .collect())
    }

    pub fn delete_old(&self, now: u64) -> Answer<usize> {
        let oldest = now.saturating_sub(RUNS_KEPT_MS) as i64;
        self.with(|db| {
            let query = "DELETE FROM runs WHERE over AND NOT kept AND started < ?1";
            db.execute(query, [oldest])
        })
    }

    pub fn turn_on(&self, one: &TurnedOn) -> Answer<()> {
        let workflow = json(&one.workflow)?;
        self.with(|db| {
            db.execute(
                "INSERT OR REPLACE INTO turned_on (file, version, workflow, last)
                 VALUES (?1, ?2, ?3, ?4)",
                params![one.file, one.version, workflow, one.last],
            )
            .map(|_| ())
        })
    }

    /// Whether it was on.
    pub fn turn_off(&self, file: &str) -> Answer<bool> {
        self.with(|db| db.execute("DELETE FROM turned_on WHERE file = ?1", [file]))
            .map(|count| count > 0)
    }

    pub fn turned_on(&self) -> Answer<Vec<TurnedOn>> {
        let rows = self.with(|db| {
            db.prepare_cached("SELECT file, version, workflow, last FROM turned_on ORDER BY file")?
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get::<_, String>(2)?,
                        row.get(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()
        })?;
        let read = |(file, version, workflow, last): (_, _, String, _)| {
            let workflow = serde_json::from_str(&workflow).ok()?;
            Some(TurnedOn {
                file,
                version,
                workflow,
                last,
            })
        };
        Ok(rows.into_iter().filter_map(read).collect())
    }

    /// SQLite knows the server's time zone, so no other library has to.
    pub fn local_time(&self) -> Answer<LocalTime> {
        self.with(|db| {
            let query = "SELECT strftime('%w %Y-%m-%d %H:%M', 'now', 'localtime')";
            db.query_row(query, [], |row| {
                let text: String = row.get(0)?;
                let (weekday, minute) = text.split_once(' ').unwrap_or_default();
                Ok(LocalTime {
                    weekday: weekday.parse().unwrap_or_default(),
                    minute: minute.into(),
                })
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{flow, temp_dir};

    #[test]
    fn runs_are_kept_and_found_again() {
        let file = temp_dir().join("deep/workflow.db");
        let store = Store::open(&file).unwrap();
        let id = store.new_run("a", 5).unwrap();
        assert_eq!(store.run(id), Ok(None), "only a number yet");
        assert!(store.latest("a").unwrap().is_empty() && store.unfinished().unwrap().is_empty());
        let mut run = Run::new(id, "a", flow("a:logs"), "alex", 5);
        run.go_on(6);
        store.save(&run).unwrap();
        drop(store);
        let store = Store::open(&file).unwrap();
        assert_eq!(store.run(id), Ok(Some(run.clone())));
        assert_eq!(store.unfinished(), Ok(vec![run.clone()]));
        run.stop("alex", 7);
        store.save(&run).unwrap();
        assert_eq!(store.unfinished(), Ok(vec![]));
        let latest = store.latest("a").unwrap();
        assert_eq!(
            (latest.len(), latest[0].state, latest[0].ended),
            (1, RunState::Stopped, Some(7))
        );
        assert!(store.latest("b").unwrap().is_empty());
        assert!(store.new_run("a", 6).unwrap() > id);
        assert_eq!(store.run(99), Ok(None));
    }

    #[test]
    fn old_runs_go_unless_they_are_kept() {
        let store = Store::open(&temp_dir().join("a.db")).unwrap();
        let add = |keep: bool, over: bool, at: u64| {
            let mut made = flow("a:ask");
            if keep {
                made.cards[0]
                    .controls
                    .push(crate::cards::KEEP_RECORD.into());
            }
            let mut run = Run::new(store.new_run("a", at).unwrap(), "a", made, "alex", at);
            if over {
                run.stop("alex", at);
            }
            store.save(&run).unwrap();
        };
        add(false, true, 1);
        add(true, true, 1);
        add(false, false, 1);
        add(false, true, 1000);
        assert_eq!(store.delete_old(RUNS_KEPT_MS + 1), Ok(0));
        assert_eq!(store.delete_old(RUNS_KEPT_MS + 2), Ok(1));
        assert_eq!(store.latest("a").unwrap().len(), 3);
    }

    #[test]
    fn what_is_turned_on_is_a_copy() {
        let store = Store::open(&temp_dir().join("a.db")).unwrap();
        let mut one = TurnedOn {
            file: "a".into(),
            version: "1".into(),
            workflow: flow("a:sched"),
            last: String::new(),
        };
        store.turn_on(&one).unwrap();
        one.last = "now".into();
        store.turn_on(&one).unwrap();
        assert_eq!(store.turned_on(), Ok(vec![one]));
        assert_eq!(store.turn_off("a"), Ok(true));
        assert_eq!(store.turn_off("a"), Ok(false));
        assert_eq!(store.turned_on(), Ok(vec![]));
    }

    #[test]
    fn the_time_is_the_servers_own() {
        let store = Store::open(&temp_dir().join("a.db")).unwrap();
        let time = store.local_time().unwrap();
        assert!(time.weekday < 7);
        assert_eq!(time.minute.len(), "2026-03-01 04:30".len());
        assert!(time.minute.starts_with("20"));
    }

    #[test]
    fn a_file_that_is_no_database_is_an_error() {
        let file = temp_dir().join("a.db");
        std::fs::write(&file, "x".repeat(5000)).unwrap();
        assert!(Store::open(&file).err().unwrap().contains("cannot be used"));
    }
}
