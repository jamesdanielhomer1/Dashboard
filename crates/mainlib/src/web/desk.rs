//! What agents want from a person, and what they did: requests that wait for an answer,
//! changes to dashboards that can be taken back, and short notes. It is kept in memory only, so
//! after a restart an agent has to ask again.

use std::collections::VecDeque;

use serde::Serialize;
use tokio::sync::watch;

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Waiting,
    /// Allowed, and being done.
    Allowed,
    Done,
    Failed,
    Declined,
    Cancelled,
}

#[derive(Clone, Debug, Serialize)]
pub struct Request {
    pub id: String,
    #[serde(skip)]
    pub uid: u32,
    pub agent: String,
    pub op: &'static str,
    pub target: String,
    pub why: String,
    pub warning: Option<String>,
    pub at: u64,
    pub state: Stage,
    /// What came of it, in words.
    pub result: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Change {
    pub id: String,
    #[serde(skip)]
    pub uid: u32,
    pub agent: String,
    /// The file name of the dashboard, and its name.
    pub dashboard: String,
    pub name: String,
    /// What was done, such as "added a tile to Overview".
    pub what: String,
    pub at: u64,
    pub undone: bool,
    /// The text from before. Nothing if the dashboard is new.
    #[serde(skip)]
    pub before: Option<String>,
    /// The version it left behind. Nothing if it was deleted.
    #[serde(skip)]
    pub after: Option<String>,
    /// The choices from before and after, for a change of the tabs or the theme.
    #[serde(skip)]
    pub choices: Option<[Choices; 2]>,
}

/// The order of the tabs, or the theme. Only one of them is there.
#[derive(Clone, Debug, PartialEq)]
pub struct Choices {
    pub tabs: Option<Vec<String>>,
    pub theme: Option<Option<String>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Note {
    pub id: u64,
    #[serde(skip)]
    pub uid: u32,
    pub agent: Option<String>,
    pub text: String,
    /// What the note offers to open: a service, or `dashboard:ID`.
    pub open: Option<String>,
    pub at: u64,
}

#[derive(Default)]
struct Inside {
    last: u64,
    requests: VecDeque<Request>,
    changes: VecDeque<Change>,
    notes: VecDeque<Note>,
    /// Which dashboard a person is editing, and until when that counts.
    editing: HashMap<u32, (String, u64)>,
}

pub struct Desk {
    inside: Mutex<Inside>,
    news: watch::Sender<()>,
}

impl Default for Desk {
    fn default() -> Self {
        Self {
            inside: Mutex::default(),
            news: watch::channel(()).0,
        }
    }
}

const KEPT: usize = 200;

fn keep<T>(list: &mut VecDeque<T>, one: T) {
    list.push_back(one);
    if list.len() > KEPT {
        list.pop_front();
    }
}

impl Desk {
    pub fn news(&self) -> watch::Receiver<()> {
        self.news.subscribe()
    }

    /// What a page of this person shows: all that waits, and what happened lately.
    pub fn view(&self, uid: u32) -> Value {
        let inside = self.inside.lock().unwrap();
        let last = |n: usize, list: Vec<Value>| list[list.len().saturating_sub(n)..].to_vec();
        let requests: Vec<_> = inside.requests.iter().filter(|r| r.uid == uid).collect();
        // Whatever waits is always there, however old it is.
        let ended = |r: &&&Request| r.state != Stage::Waiting;
        let over = requests.iter().filter(ended).count().saturating_sub(40);
        let mut ends = 0;
        let requests = requests.iter().filter(|r| {
            ends += u32::from(ended(r));
            !ended(r) || ends as usize > over
        });
        let changes = inside.changes.iter().filter(|c| c.uid == uid);
        let notes = inside.notes.iter().filter(|n| n.uid == uid);
        json!({
            "requests": requests.map(|r| json!(r)).collect::<Vec<_>>(),
            "changes": last(20, changes.map(|c| json!(c)).collect()),
            "notes": last(10, notes.map(|n| json!(n)).collect()),
        })
    }

    /// Adds a request. Too many at once are refused, because nobody could judge them.
    pub fn ask(&self, mut request: Request) -> Result<Request, ApiError> {
        let mut inside = self.inside.lock().unwrap();
        let waiting = |r: &&Request| r.uid == request.uid && r.state == Stage::Waiting;
        if inside.requests.iter().filter(waiting).count() >= defaults::MOST_WAITING {
            let words = format!("{} requests are waiting already.", defaults::MOST_WAITING);
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, &words)
                .hint("Wait until a person answers them, or cancel some of yours."));
        }
        let same = |r: &&Request| {
            waiting(r)
                && r.agent == request.agent
                && r.op == request.op
                && r.target == request.target
        };
        if let Some(same) = inside.requests.iter().find(same) {
            return Ok(same.clone());
        }
        inside.last += 1;
        request.id = format!("r{}", inside.last);
        // Those that still wait are never pushed out.
        if inside.requests.len() >= KEPT
            && let Some(old) = inside
                .requests
                .iter()
                .position(|r| r.state != Stage::Waiting)
        {
            inside.requests.remove(old);
        }
        inside.requests.push_back(request.clone());
        drop(inside);
        self.news.send_replace(());
        Ok(request)
    }

    /// The requests this person, or this agent of theirs, may see.
    pub fn requests(&self, uid: u32, agent: Option<&str>) -> Vec<Request> {
        let inside = self.inside.lock().unwrap();
        let mine = |r: &&Request| r.uid == uid && agent.is_none_or(|name| name == r.agent);
        inside.requests.iter().filter(mine).cloned().collect()
    }

    /// Moves a request on, if it is at one of the stages `from`. Gives it as it is now.
    pub fn step(
        &self,
        uid: u32,
        agent: Option<&str>,
        id: &str,
        from: Stage,
        to: Stage,
        result: Option<String>,
    ) -> Result<Request, ApiError> {
        let mut inside = self.inside.lock().unwrap();
        let mine = |r: &&mut Request| {
            r.uid == uid && r.id == id && agent.is_none_or(|name| name == r.agent)
        };
        let Some(request) = inside.requests.iter_mut().find(mine) else {
            let words = "There is no such request.";
            return Err(ApiError::new(StatusCode::NOT_FOUND, words).field("id"));
        };
        if request.state != from {
            let words = "This request does not wait any more.";
            return Err(ApiError::new(StatusCode::CONFLICT, words).field("id"));
        }
        request.state = to;
        if result.is_some() {
            request.result = result;
        }
        let request = request.clone();
        drop(inside);
        self.news.send_replace(());
        Ok(request)
    }

    /// Writes down what an agent changed. Gives the name of the change.
    pub fn changed(&self, mut change: Change) -> String {
        let mut inside = self.inside.lock().unwrap();
        inside.last += 1;
        change.id = format!("c{}", inside.last);
        let id = change.id.clone();
        keep(&mut inside.changes, change);
        drop(inside);
        self.news.send_replace(());
        id
    }

    pub fn change(&self, uid: u32, id: &str) -> Option<Change> {
        let inside = self.inside.lock().unwrap();
        let mut changes = inside.changes.iter();
        changes.find(|c| c.uid == uid && c.id == id).cloned()
    }

    pub fn changes(&self, uid: u32) -> Vec<Change> {
        let inside = self.inside.lock().unwrap();
        inside
            .changes
            .iter()
            .filter(|c| c.uid == uid)
            .cloned()
            .collect()
    }

    pub fn undone(&self, uid: u32, id: &str) {
        let mut inside = self.inside.lock().unwrap();
        let mine = |c: &&mut Change| c.uid == uid && c.id == id;
        if let Some(change) = inside.changes.iter_mut().find(mine) {
            change.undone = true;
        }
        drop(inside);
        self.news.send_replace(());
    }

    pub fn note(&self, uid: u32, agent: Option<String>, text: &str, open: Option<String>) {
        let mut inside = self.inside.lock().unwrap();
        inside.last += 1;
        let note = Note {
            id: inside.last,
            uid,
            agent,
            text: text.into(),
            open,
            at: now(),
        };
        keep(&mut inside.notes, note);
        drop(inside);
        self.news.send_replace(());
    }

    /// The page says this again and again while someone edits, so a closed page is forgotten.
    pub fn edits(&self, uid: u32, dashboard: Option<String>) {
        let mut inside = self.inside.lock().unwrap();
        match dashboard {
            Some(id) => inside
                .editing
                .insert(uid, (id, now() + defaults::EDITING_MS)),
            None => inside.editing.remove(&uid),
        };
    }

    pub fn is_edited(&self, uid: u32) -> bool {
        let inside = self.inside.lock().unwrap();
        inside
            .editing
            .get(&uid)
            .is_some_and(|(_, until)| now() < *until)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    allow: bool,
    #[serde(default)]
    password: Option<String>,
}

/// A person allows or declines what an agent asked for. Only someone signed in on the page
/// gets here, never a key.
pub async fn decide(
    State(app): State<Arc<App>>,
    connection: ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(decision): Json<Decision>,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, true)?;
    let address = address_of(connection);
    let uid = session.uid;
    let step = |from, to, result| app.desk.step(uid, None, &id, from, to, result);
    if !decision.allow {
        let request = step(Stage::Waiting, Stage::Declined, None)?;
        let what = format!("{} {}", request.op, request.target);
        sign_in::log_done(
            &app,
            &session.user,
            &address,
            "decline a request",
            &format!("{} of agent {}", what.trim(), request.agent),
        )
        .await;
        return Ok(Json(json!({ "ok": true })));
    }
    let request = step(Stage::Waiting, Stage::Allowed, None)?;
    let mut asker = actions::Asker::person(&session, &address);
    asker.agent = Some(request.agent.clone());
    let wanted = actions::Wanted {
        id: format!("request-{}-{}", request.id, request.at),
        op: request.op.into(),
        target: request.target.clone(),
        confirm: true,
        password: decision.password,
    };
    let task = {
        let (app, id) = (app.clone(), id.clone());
        // It goes on when the browser goes away, so that the agent learns how it ended.
        tokio::spawn(async move {
            loop {
                let answer = actions::perform(&app, &asker, wanted.clone()).await;
                let step = |to, result| app.desk.step(uid, None, &id, Stage::Allowed, to, result);
                match &answer {
                    Ok(answer) if answer["done"] == false => continue,
                    Ok(answer) => {
                        let words = answer["text"].as_str().map(str::to_string);
                        let _ = step(Stage::Done, words);
                    }
                    // Nothing ran yet, for want of a password or because something is in the way.
                    // The person can still allow it.
                    Err(error) if error.status != StatusCode::UNPROCESSABLE_ENTITY => {
                        let _ = step(Stage::Waiting, None);
                    }
                    Err(error) => {
                        let part = |name: &str| error.body[name].as_str().unwrap_or_default();
                        let words = format!("{} {}", part("error"), part("hint"));
                        let _ = step(Stage::Failed, Some(words.trim().into()));
                    }
                }
                return answer;
            }
        })
    };
    match tokio::time::timeout(defaults::ACTION_ANSWER_TIME, task).await {
        Ok(Ok(answer)) => answer.map(Json),
        // The page sees the end in its list of requests.
        Err(_) => Ok(Json(json!({ "ok": true, "done": false }))),
        Ok(Err(_)) => Err(ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "This stopped halfway.",
        )),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Editing {
    dashboard: Option<String>,
}

/// The page says which dashboard is being edited, so that agents keep off it. It does so by itself,
/// so this is no sign that someone is there.
pub async fn editing(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(editing): Json<Editing>,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, false)?;
    app.desk.edits(session.uid, editing.dashboard);
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(uid: u32, agent: &str, target: &str) -> Request {
        Request {
            id: String::new(),
            uid,
            agent: agent.into(),
            op: "container.restart",
            target: target.into(),
            why: String::new(),
            warning: None,
            at: now(),
            state: Stage::Waiting,
            result: None,
        }
    }

    #[test]
    fn twenty_can_wait_and_the_same_one_only_once() {
        let desk = Desk::default();
        let first = desk.ask(request(7, "a", "films")).ok().unwrap();
        assert_eq!(
            desk.ask(request(7, "a", "films")).ok().unwrap().id,
            first.id
        );
        for i in 1..defaults::MOST_WAITING {
            assert!(desk.ask(request(7, "a", &format!("c{i}"))).is_ok());
        }
        assert!(desk.ask(request(7, "a", "one-more")).is_err());
        assert!(desk.ask(request(8, "a", "films")).is_ok(), "someone else's");
        let step = |agent, from, to| desk.step(7, agent, &first.id, from, to, None);
        assert!(step(Some("b"), Stage::Waiting, Stage::Cancelled).is_err());
        assert!(step(Some("a"), Stage::Waiting, Stage::Cancelled).is_ok());
        assert!(
            step(None, Stage::Waiting, Stage::Allowed).is_err(),
            "too late"
        );
        assert!(desk.ask(request(7, "a", "one-more")).is_ok());
        assert_eq!(desk.requests(7, Some("b")).len(), 0);
        assert_eq!(desk.requests(7, None).len(), defaults::MOST_WAITING + 1);
        assert_eq!(desk.view(8)["requests"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn what_waits_is_always_shown() {
        let desk = Desk::default();
        let old = desk.ask(request(7, "a", "old")).unwrap();
        for i in 0..45 {
            let one = desk.ask(request(7, "a", &format!("c{i}"))).unwrap();
            let to = Stage::Cancelled;
            desk.step(7, None, &one.id, Stage::Waiting, to, None)
                .unwrap();
        }
        let view = desk.view(7);
        let shown = view["requests"].as_array().unwrap();
        assert_eq!(shown.len(), 41);
        assert_eq!(shown[0]["id"], old.id);
        assert_eq!(shown[1]["target"], "c5");
        assert_eq!(shown[40]["target"], "c44");
    }

    #[test]
    fn everyone_sees_only_their_own() {
        let desk = Desk::default();
        desk.note(7, Some("a".into()), "Hello", None);
        assert_eq!(desk.view(7)["notes"][0]["text"], "Hello");
        assert_eq!(desk.view(8)["notes"], json!([]));
        assert!(!desk.is_edited(7));
        desk.edits(7, Some("overview".into()));
        assert!(desk.is_edited(7) && !desk.is_edited(8));
        desk.edits(7, None);
        assert!(!desk.is_edited(7));
    }
}
