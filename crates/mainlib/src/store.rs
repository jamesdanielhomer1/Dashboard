//! The database: history by the minute, and the action log. If it cannot be used, the page
//! says so and everything that does not need it carries on.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use rusqlite::{Connection, ErrorCode, params};
use serde::Serialize;
use tokio::sync::Mutex as AsyncMutex;

use crate::{defaults, hub::Values, now, sources::METRICS, web::alerts::Event};

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS history (
  name TEXT NOT NULL, at INTEGER NOT NULL, value REAL NOT NULL,
  PRIMARY KEY (name, at)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS quarters (
  name TEXT NOT NULL, at INTEGER NOT NULL, value REAL NOT NULL,
  PRIMARY KEY (name, at)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS states (
  kind TEXT NOT NULL, name TEXT NOT NULL, at INTEGER NOT NULL, state TEXT NOT NULL,
  PRIMARY KEY (kind, name, at)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS log (
  id INTEGER PRIMARY KEY, at INTEGER NOT NULL, user TEXT NOT NULL, via TEXT NOT NULL,
  address TEXT NOT NULL, action TEXT NOT NULL, target TEXT NOT NULL, result TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS scripts (
  user TEXT NOT NULL, script TEXT NOT NULL, PRIMARY KEY (user, script)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS alerts (user TEXT PRIMARY KEY, now TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS alert_events (
  user TEXT NOT NULL, at INTEGER NOT NULL, text TEXT NOT NULL, level TEXT NOT NULL,
  PRIMARY KEY (user, at, text)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS live (
  user TEXT NOT NULL, address TEXT NOT NULL, version INTEGER NOT NULL, tile TEXT NOT NULL,
  PRIMARY KEY (user, address)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS log_at ON log (at);
UPDATE log SET result = 'stopped before it finished' WHERE result = 'started';
";

/// One line of the action log.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LogLine {
    pub id: i64,
    pub at: u64,
    pub user: String,
    /// Who asked: a person, an agent or a script.
    pub via: String,
    pub address: String,
    pub action: String,
    pub target: String,
    pub result: String,
}

#[derive(Clone)]
pub struct Store {
    file: PathBuf,
    /// One job at a time. A job that hangs on a broken drive holds this, so the next ones
    /// give up waiting instead of piling up.
    connection: Arc<AsyncMutex<Option<Connection>>>,
    problem: Arc<Mutex<Option<Problem>>>,
}

struct Problem {
    at: u64,
    text: String,
}

/// An earlier program kept only minutes. What it left is where the longer history begins.
const FIRST_QUARTERS: &str = "INSERT INTO quarters
  SELECT name, at / ?1 * ?1 AS quarter, avg(value) FROM history GROUP BY name, quarter";

fn open(file: &Path) -> rusqlite::Result<Connection> {
    let connection = Connection::open(file)?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.execute_batch(TABLES)?;
    let any = "SELECT EXISTS (SELECT 1 FROM quarters)";
    if !connection.query_row(any, [], |row| row.get::<_, bool>(0))? {
        connection.execute(FIRST_QUARTERS, [defaults::QUARTER_MS as i64])?;
    }
    Ok(connection)
}

fn is_damaged(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

/// Opens the file. A damaged one is kept under another name and a new one started.
fn open_or_replace(file: &Path) -> rusqlite::Result<Connection> {
    match open(file) {
        Err(error) if is_damaged(&error) => {
            set_aside(file).map_err(|_| error)?;
            open(file)
        }
        other => other,
    }
}

/// Renames a damaged database, with the two files SQLite keeps beside it.
fn set_aside(file: &Path) -> std::io::Result<()> {
    let kept = file.with_extension(format!("damaged-{}", now()));
    eprintln!("the database is damaged; keeping it as {}", kept.display());
    let beside = |file: &Path, end: &str| PathBuf::from(format!("{}{end}", file.display()));
    for end in ["-wal", "-shm"] {
        // Usually they are not there.
        let _ = std::fs::rename(beside(file, end), beside(&kept, end));
    }
    std::fs::rename(file, kept)
}

impl Store {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            file: data_dir.join("mainlib.db"),
            connection: Arc::default(),
            problem: Arc::default(),
        }
    }

    /// Why history and actions are not being saved, if they are not.
    pub fn problem(&self) -> Option<String> {
        self.problem
            .lock()
            .unwrap()
            .as_ref()
            .map(|p| p.text.clone())
    }

    fn set_problem(&self, text: Option<String>) {
        if let Some(text) = &text {
            eprintln!("database: {text}");
        }
        *self.problem.lock().unwrap() = text.map(|text| Problem { at: now(), text });
    }

    async fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T, String> {
        let work = async {
            let mut slot = self.connection.clone().lock_owned().await;
            if slot.is_none()
                && let Some(problem) = &*self.problem.lock().unwrap()
                && now().saturating_sub(problem.at) < defaults::STORE_RETRY_MS
            {
                return Err(problem.text.clone());
            }
            let file = self.file.clone();
            let task = tokio::task::spawn_blocking(move || {
                let connection = match slot.as_mut() {
                    Some(connection) => connection,
                    None => slot.insert(open_or_replace(&file)?),
                };
                let result = job(connection);
                if let Err(error) = &result {
                    // Open it afresh next time. Damage may only show once a job reads that part.
                    *slot = None;
                    if is_damaged(error) {
                        let _ = set_aside(&file);
                    }
                }
                result
            });
            let result = match task.await {
                Ok(Ok(value)) => Ok(value),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Err("a database job crashed".to_string()),
            };
            self.set_problem(result.as_ref().err().cloned());
            result
        };
        match tokio::time::timeout(defaults::STORE_TIMEOUT, work).await {
            Ok(result) => result,
            Err(_) => {
                let text = "the drive with the database is not answering".to_string();
                self.set_problem(Some(text.clone()));
                Err(text)
            }
        }
    }

    /// Saves one minute of averages and drops what is too old.
    pub async fn add_minute(&self, at: u64, values: Values) -> Result<(), String> {
        self.run(move |db| {
            let save = db.transaction()?;
            for (name, value) in METRICS.iter().zip(values) {
                if let Some(value) = value {
                    save.execute(
                        "INSERT OR REPLACE INTO history (name, at, value) VALUES (?1, ?2, ?3)",
                        params![name, at as i64, value],
                    )?;
                }
            }
            let oldest = at.saturating_sub(defaults::HISTORY_KEPT_MS) as i64;
            save.execute("DELETE FROM history WHERE at < ?1", [oldest])?;
            // The running quarter of an hour is worked out anew each time, so a restart loses nothing.
            let quarter = at / defaults::QUARTER_MS * defaults::QUARTER_MS;
            save.execute(
                "INSERT OR REPLACE INTO quarters (name, at, value)
                 SELECT name, ?1, avg(value) FROM history
                 WHERE at >= ?1 AND at < ?1 + ?2 GROUP BY name",
                params![quarter as i64, defaults::QUARTER_MS as i64],
            )?;
            let oldest = at.saturating_sub(defaults::QUARTERS_KEPT_MS) as i64;
            save.execute("DELETE FROM quarters WHERE at < ?1", [oldest])?;
            let oldest = at.saturating_sub(defaults::LOG_KEPT_MS) as i64;
            save.execute("DELETE FROM log WHERE at < ?1", [oldest])?;
            save.commit()
        })
        .await
    }

    /// Minute averages of one metric between two times, oldest first.
    pub async fn history(
        &self,
        name: &'static str,
        from: u64,
        to: u64,
    ) -> Result<Vec<(u64, f64)>, String> {
        self.run(move |db| {
            db.prepare_cached(
                "SELECT at, value FROM history WHERE name = ?1 AND at >= ?2 AND at < ?3 ORDER BY at",
            )?
            .query_map(params![name, from as i64, to as i64], |row| {
                Ok((row.get::<_, i64>(0)? as u64, row.get(1)?))
            })?
            .collect()
        })
        .await
    }

    /// Averages of a quarter of an hour of one metric between two times, oldest first.
    pub async fn long_history(
        &self,
        name: &'static str,
        from: u64,
        to: u64,
    ) -> Result<Vec<(u64, f64)>, String> {
        self.run(move |db| {
            db.prepare_cached(
                "SELECT at, value FROM quarters WHERE name = ?1 AND at >= ?2 AND at < ?3 ORDER BY at",
            )?
            .query_map(params![name, from as i64, to as i64], |row| {
                Ok((row.get::<_, i64>(0)? as u64, row.get(1)?))
            })?
            .collect()
        })
        .await
    }

    /// The average of each day since `from`, by the number of the day since 1970. `ahead` is how
    /// many milliseconds the clock that the days belong to is ahead of UTC.
    pub async fn days(
        &self,
        name: &'static str,
        from: u64,
        ahead: i64,
    ) -> Result<Vec<(i64, f64)>, String> {
        self.run(move |db| {
            db.prepare_cached(
                "SELECT (at + ?3) / 86400000 AS day, avg(value) FROM quarters
                 WHERE name = ?1 AND at >= ?2 GROUP BY day ORDER BY day",
            )?
            .query_map(params![name, from as i64, ahead], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect()
        })
        .await
    }

    /// Writes down that things of one kind are in another state now, and forgets what is old.
    pub async fn add_states(
        &self,
        kind: &'static str,
        at: u64,
        changed: Vec<(String, String)>,
    ) -> Result<(), String> {
        self.run(move |db| {
            let save = db.transaction()?;
            for (name, state) in changed {
                save.execute(
                    "INSERT OR REPLACE INTO states (kind, name, at, state) VALUES (?1, ?2, ?3, ?4)",
                    params![kind, name, at as i64, state],
                )?;
            }
            // The newest from before that time still says how things were from then on.
            let oldest = at.saturating_sub(defaults::STATES_KEPT_MS) as i64;
            save.execute(
                "DELETE FROM states WHERE at < ?1 AND EXISTS (
                   SELECT 1 FROM states AS newer WHERE newer.kind = states.kind
                   AND newer.name = states.name AND newer.at > states.at AND newer.at <= ?1)",
                [oldest],
            )?;
            save.commit()
        })
        .await
    }

    /// Notes for each thing that nobody looked at it since the last minute that was saved,
    /// because the dashboard was off. An empty state stands for that.
    pub async fn states_unknown(&self, now: u64) -> Result<(), String> {
        self.run(move |db| {
            db.execute(
                "INSERT OR IGNORE INTO states (kind, name, at, state)
                 SELECT kind, name, last.at + 60000, '' FROM states,
                   (SELECT max(at) AS at FROM history) AS last
                 WHERE last.at + 60000 < ?1
                 GROUP BY kind, name HAVING max(states.at) < last.at + 60000",
                [now as i64],
            )
            .map(|_| ())
        })
        .await
    }

    /// Every change of the things of one kind since `from`, and the one before it: name, time
    /// and state, in the order of the names and then of the time.
    pub async fn states(
        &self,
        kind: &'static str,
        from: u64,
    ) -> Result<Vec<(String, u64, String)>, String> {
        self.run(move |db| {
            db.prepare_cached(
                "SELECT name, at, state FROM states AS one WHERE kind = ?1 AND at >= ifnull(
                   (SELECT max(at) FROM states WHERE kind = ?1 AND name = one.name AND at <= ?2), 0)
                 ORDER BY name, at",
            )?
            .query_map(params![kind, from as i64], |row| {
                Ok((row.get(0)?, row.get::<_, i64>(1)? as u64, row.get(2)?))
            })?
            .collect()
        })
        .await
    }

    /// Writes an attempt before it runs, so a crash leaves a trace. Returns its number.
    pub async fn log_start(
        &self,
        user: &str,
        via: &str,
        address: &str,
        action: &str,
        target: &str,
    ) -> Result<i64, String> {
        let words = [user, via, address, action, target].map(str::to_string);
        self.run(move |db| {
            let [user, via, address, action, target] = words;
            db.execute(
                "INSERT INTO log (at, user, via, address, action, target, result)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'started')",
                params![now() as i64, user, via, address, action, target],
            )?;
            Ok(db.last_insert_rowid())
        })
        .await
    }

    pub async fn log_finish(&self, id: i64, result: &str) -> Result<(), String> {
        let result = result.to_string();
        self.run(move |db| {
            db.execute(
                "UPDATE log SET result = ?1 WHERE id = ?2",
                params![result, id],
            )
            .map(|_| ())
        })
        .await
    }

    /// Remembers that a person read a script and lets it run.
    pub async fn approve(&self, user: &str, script: &str) -> Result<(), String> {
        let (user, script) = (user.to_string(), script.to_string());
        self.run(move |db| {
            db.execute(
                "INSERT OR IGNORE INTO scripts VALUES (?1, ?2)",
                params![user, script],
            )
            .map(|_| ())
        })
        .await
    }

    pub async fn approved(&self, user: &str, script: &str) -> Result<bool, String> {
        let (user, script) = (user.to_string(), script.to_string());
        self.run(move |db| {
            db.prepare_cached("SELECT 1 FROM scripts WHERE user = ?1 AND script = ?2")?
                .exists(params![user, script])
        })
        .await
    }

    /// Keeps the alerts of one person, and what began or ended.
    pub async fn save_alerts(
        &self,
        user: &str,
        now: String,
        events: Vec<Event>,
    ) -> Result<(), String> {
        let user = user.to_string();
        self.run(move |db| {
            let save = db.transaction()?;
            save.execute(
                "INSERT OR REPLACE INTO alerts VALUES (?1, ?2)",
                params![user, now],
            )?;
            for Event { at, text, level } in events {
                save.execute(
                    "INSERT OR REPLACE INTO alert_events VALUES (?1, ?2, ?3, ?4)",
                    params![user, at as i64, text, level],
                )?;
                let oldest = at.saturating_sub(defaults::STATES_KEPT_MS) as i64;
                save.execute(
                    "DELETE FROM alert_events WHERE user = ?1 AND at < ?2",
                    params![user, oldest],
                )?;
            }
            save.commit()
        })
        .await
    }

    /// The alerts of everyone, as they were saved.
    pub async fn alerts(&self) -> Result<Vec<(String, String)>, String> {
        self.run(|db| {
            db.prepare("SELECT user, now FROM alerts")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
        .await
    }

    /// Keeps what a live tile has. An older version never takes the place of a newer one.
    pub async fn save_live(
        &self,
        user: &str,
        address: &str,
        tile: String,
        version: u64,
    ) -> Result<(), String> {
        let (user, address) = (user.to_string(), address.to_string());
        self.run(move |db| {
            db.prepare_cached(
                "INSERT INTO live (user, address, version, tile) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (user, address) DO UPDATE SET version = ?3, tile = ?4
                 WHERE version < ?3",
            )?
            .execute(params![user, address, version as i64, tile])
            .map(|_| ())
        })
        .await
    }

    pub async fn forget_live(&self, user: &str, address: &str) -> Result<(), String> {
        let (user, address) = (user.to_string(), address.to_string());
        self.run(move |db| {
            let gone = "DELETE FROM live WHERE user = ?1 AND address = ?2";
            db.execute(gone, params![user, address]).map(|_| ())
        })
        .await
    }

    /// The live tiles of everyone: person, address and tile.
    pub async fn lives(&self) -> Result<Vec<(String, String, String)>, String> {
        self.run(|db| {
            db.prepare("SELECT user, address, tile FROM live")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect()
        })
        .await
    }

    /// What began or ended for one person since then.
    pub async fn alert_events(&self, user: &str, from: u64) -> Result<Vec<Event>, String> {
        let user = user.to_string();
        self.run(move |db| {
            db.prepare_cached(
                "SELECT at, text, level FROM alert_events WHERE user = ?1 AND at >= ?2",
            )?
            .query_map(params![user, from as i64], |row| {
                Ok(Event {
                    at: row.get::<_, i64>(0)? as u64,
                    text: row.get(1)?,
                    level: row.get(2)?,
                })
            })?
            .collect()
        })
        .await
    }

    /// What was done since then and worked, whoever did it: time, action and target.
    pub async fn done_since(&self, from: u64) -> Result<Vec<(u64, String, String)>, String> {
        self.run(move |db| {
            db.prepare_cached(
                "SELECT at, action, target FROM log
                 WHERE at >= ?1 AND (result = 'ok' OR result LIKE 'ok, now %')",
            )?
            .query_map([from as i64], |row| {
                Ok((row.get::<_, i64>(0)? as u64, row.get(1)?, row.get(2)?))
            })?
            .collect()
        })
        .await
    }

    /// The newest lines this person may see.
    pub async fn log_for(&self, viewer: &str, count: u32) -> Result<Vec<LogLine>, String> {
        let viewer = viewer.to_string();
        let seen = move |user: &str| rules::may_see_log_of(&viewer, user);
        self.log_lines(seen, count).await
    }

    /// The newest lines of what this person did themselves.
    pub async fn own_log(&self, user: &str, count: u32) -> Result<Vec<LogLine>, String> {
        let user = user.to_string();
        self.log_lines(move |other| other == user, count).await
    }

    async fn log_lines(
        &self,
        of: impl Fn(&str) -> bool + Send + 'static,
        count: u32,
    ) -> Result<Vec<LogLine>, String> {
        self.run(move |db| {
            let mut query = db.prepare_cached(
                "SELECT id, at, user, via, address, action, target, result FROM log
                 ORDER BY id DESC",
            )?;
            let lines = query.query_map([], |row| {
                Ok(LogLine {
                    id: row.get(0)?,
                    at: row.get::<_, i64>(1)? as u64,
                    user: row.get(2)?,
                    via: row.get(3)?,
                    address: row.get(4)?,
                    action: row.get(5)?,
                    target: row.get(6)?,
                    result: row.get(7)?,
                })
            })?;
            lines
                .filter(|line| line.as_ref().map_or(true, |line| of(&line.user)))
                .take(count as usize)
                .collect()
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;

    const HOUR: u64 = 3_600_000;

    fn cpu(value: f64) -> Values {
        let mut values = Values::default();
        values[0] = Some(value);
        values
    }

    #[tokio::test]
    async fn a_script_is_approved_by_one_person() {
        let store = Store::new(&temp_dir());
        store.approve("pat", "echo 1").await.unwrap();
        store.approve("pat", "echo 1").await.unwrap();
        for (user, script, expected) in [
            ("pat", "echo 1", true),
            ("pat", "echo 2", false),
            ("alex", "echo 1", false),
        ] {
            assert_eq!(store.approved(user, script).await, Ok(expected));
        }
    }

    #[tokio::test]
    async fn keeps_one_day_of_minutes() {
        let store = Store::new(&temp_dir());
        store.add_minute(HOUR, cpu(1.0)).await.unwrap();
        store.add_minute(2 * HOUR, cpu(2.0)).await.unwrap();
        store.add_minute(25 * HOUR, cpu(3.0)).await.unwrap();
        let all = store.history("cpu", 0, 99 * HOUR).await.unwrap();
        assert_eq!(all, [(HOUR, 1.0), (2 * HOUR, 2.0), (25 * HOUR, 3.0)]);
        store.add_minute(26 * HOUR, cpu(4.0)).await.unwrap();
        let some = store.history("cpu", 0, 26 * HOUR).await.unwrap();
        assert_eq!(some, [(2 * HOUR, 2.0), (25 * HOUR, 3.0)]);
        assert!(
            store
                .history("memp", 0, 99 * HOUR)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(store.problem(), None);
    }

    #[tokio::test]
    async fn quarters_stay_when_the_minutes_are_gone() {
        let dir = temp_dir();
        let store = Store::new(&dir);
        store.add_minute(HOUR, cpu(1.0)).await.unwrap();
        store.add_minute(HOUR + 60_000, cpu(3.0)).await.unwrap();
        store
            .add_minute(HOUR + 14 * 60_000, cpu(5.0))
            .await
            .unwrap();
        store
            .add_minute(HOUR + 15 * 60_000, cpu(9.0))
            .await
            .unwrap();
        store.add_minute(99 * HOUR, cpu(2.0)).await.unwrap();
        let quarter = defaults::QUARTER_MS;
        let all = store.long_history("cpu", 0, 99 * HOUR).await.unwrap();
        assert_eq!(all, [(HOUR, 3.0), (HOUR + quarter, 9.0)]);
        let later = store.long_history("cpu", HOUR + 1, 999 * HOUR).await;
        assert_eq!(later.unwrap().len(), 2);
        // After more than a year they go too
        let year = defaults::QUARTERS_KEPT_MS + HOUR + 1;
        store.add_minute(year, cpu(2.0)).await.unwrap();
        let left = store.long_history("cpu", 0, 2 * year).await.unwrap();
        assert_eq!(left[0], (HOUR + quarter, 9.0));
        // An earlier program left only minutes
        let db = Connection::open(dir.join("mainlib.db")).unwrap();
        db.execute("DELETE FROM quarters", []).unwrap();
        drop((db, store));
        let left = Store::new(&dir).long_history("cpu", 0, 2 * year).await;
        assert_eq!(left.unwrap(), [(year / quarter * quarter, 2.0)]);
    }

    #[tokio::test]
    async fn states_say_what_was_when() {
        let store = Store::new(&temp_dir());
        let one = |name: &str, state: &str| (name.to_string(), state.to_string());
        let add = async |at, list| store.add_states("services", at, list).await.unwrap();
        add(100, vec![one("web", "running"), one("db", "running")]).await;
        add(200, vec![one("web", "failed")]).await;
        add(300, vec![one("web", "running")]).await;
        let seen = async |from| store.states("services", from).await.unwrap();
        let line = |name: &str, at, state: &str| (name.to_string(), at, state.to_string());
        let db = line("db", 100, "running");
        let [bad, good] = [line("web", 200, "failed"), line("web", 300, "running")];
        assert_eq!(seen(250).await, [db.clone(), bad.clone(), good.clone()]);
        assert_eq!(seen(200).await, [db.clone(), bad, good.clone()]);
        assert_eq!(seen(0).await.len(), 4);
        assert!(store.states("containers", 0).await.unwrap().is_empty());
        // The dashboard was off after the last minute that it saved
        store.add_minute(1000, cpu(1.0)).await.unwrap();
        store.states_unknown(60_999).await.unwrap();
        assert_eq!(seen(5000).await.len(), 2);
        store.states_unknown(90_000).await.unwrap();
        store.states_unknown(95_000).await.unwrap();
        let after = seen(60_000).await;
        assert_eq!(after[1], line("db", 61_000, ""));
        assert_eq!(after.len(), 4);
        // What is old goes, but not what still says how things are
        let much_later = defaults::STATES_KEPT_MS + 61_000;
        add(much_later, vec![one("web", "running")]).await;
        let left = [
            line("db", 61_000, ""),
            line("web", 61_000, ""),
            line("web", much_later, "running"),
        ];
        assert_eq!(seen(0).await, left);
    }

    #[tokio::test]
    async fn an_attempt_leaves_a_trace_after_a_crash() {
        let dir = temp_dir();
        let store = Store::new(&dir);
        let first = store
            .log_start("alex", "person", "::1", "sign in", "")
            .await
            .unwrap();
        store.log_finish(first, "ok").await.unwrap();
        store
            .log_start("alex", "person", "::1", "restart", "nginx")
            .await
            .unwrap();
        store
            .log_start("sam", "person", "::1", "sign in", "")
            .await
            .unwrap();
        drop(store);

        let store = Store::new(&dir);
        let lines = store.log_for("alex", 10).await.unwrap();
        let short: Vec<_> = lines.iter().map(|l| (&*l.action, &*l.result)).collect();
        assert_eq!(
            short,
            [("restart", "stopped before it finished"), ("sign in", "ok")]
        );
        assert_eq!(store.log_for("root", 10).await.unwrap().len(), 3);
        assert_eq!(store.log_for("root", 2).await.unwrap().len(), 2);
        // Root's own lines are found below those of the others
        let id = store.log_start("root", "web", "", "restart", "x").await;
        store.log_finish(id.unwrap(), "ok").await.unwrap();
        for _ in 0..3 {
            store.log_start("alex", "web", "", "a", "").await.unwrap();
        }
        let own = store.own_log("root", 2).await.unwrap();
        assert_eq!((own.len(), own[0].action.as_str()), (1, "restart"));
    }

    #[tokio::test]
    async fn a_damaged_file_is_kept_and_replaced() {
        let dir = temp_dir();
        std::fs::write(
            dir.join("mainlib.db"),
            "this is not a database, just some text".repeat(50),
        )
        .unwrap();
        let store = Store::new(&dir);
        store.add_minute(HOUR, cpu(1.0)).await.unwrap();
        assert_eq!(store.problem(), None);
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert!(
            names
                .iter()
                .any(|n| n.to_string_lossy().contains("damaged"))
        );
    }

    #[tokio::test]
    async fn damage_found_later_starts_a_new_file_too() {
        let dir = temp_dir();
        let file = dir.join("mainlib.db");
        let store = Store::new(&dir);
        store.add_minute(HOUR, cpu(1.0)).await.unwrap();
        drop(store);
        let page: i64 = Connection::open(&file)
            .unwrap()
            .query_row(
                "SELECT rootpage FROM sqlite_master WHERE name = 'history'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let mut bytes = std::fs::read(&file).unwrap();
        let start = (page as usize - 1) * 4096;
        bytes[start..start + 4096].fill(0xff);
        std::fs::write(&file, bytes).unwrap();

        let store = Store::new(&dir);
        assert!(
            store.log_for("root", 1).await.is_ok(),
            "the log still opens"
        );
        assert!(store.add_minute(2 * HOUR, cpu(2.0)).await.is_err());
        // The page shows the problem, and the next try works at once or after a short wait.
        store.set_problem(None);
        store.add_minute(3 * HOUR, cpu(3.0)).await.unwrap();
        assert_eq!(store.problem(), None);
    }

    #[tokio::test]
    async fn without_a_place_to_save_it_says_so() {
        let store = Store::new(Path::new("/nonexistent"));
        assert!(store.add_minute(1, cpu(1.0)).await.is_err());
        assert!(store.problem().is_some());
        assert!(store.log_for("root", 1).await.is_err());
    }
}
