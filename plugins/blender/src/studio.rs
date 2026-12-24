//! Everything the plugin does for one person: their projects, the queue, and what comes back
//! from Blender. A project only changes here, after its job ended well, and never by a job.

use std::{
    collections::HashMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use plugin_kit::{By, Caller, Events, Refusal};
use serde_json::{Map, Value, json};

use crate::{
    blender::{self, Ability},
    files::{Files, load, make_folder, now, save, write},
    folder::{Folder, file_of, is_project, remove_all, work_file},
    record::{self, Job, Kind, Lane, Picture, Progress, Status},
    runner::{Order, RESULTS},
    settings::{
        Agents, HELD_FOR, KEPT_JOBS, LONGEST_SCRIPT, LOOK_EVERY, Live, MOST_ASKING, OLDEST, WAIT,
        rewrite,
    },
    versions::{Step, Versions},
    work::{self, Cancel, News},
};

/// How often news about a log is sent to the page.
const LOG_NEWS: Duration = Duration::from_millis(400);
/// A scene has to fit in one answer to the page.
const LONGEST_SCENE: u64 = 7 * 1024 * 1024;

pub struct State {
    pub jobs: Vec<Job>,
    next: u64,
    pub paused: bool,
    pub live: Live,
    pub ability: Ability,
    /// Projects with the stamp of their file.
    pub projects: Vec<(String, String)>,
    /// What went wrong when a project was opened, and which version of it that was.
    failed_scenes: HashMap<String, (String, String)>,
    running: HashMap<u64, Arc<Cancel>>,
    asked: HashMap<u64, Instant>,
}

pub struct Studio {
    pub files: Files,
    pub folder: Folder,
    pub events: Events,
    /// The sockets of the locked-away services, for the long and the short jobs.
    sockets: PathBuf,
    /// Where Blender is looked for. Only the tests look elsewhere than in "/".
    root: PathBuf,
    state: Mutex<State>,
    news: Condvar,
}

type Done<T = ()> = Result<T, Refusal>;

fn refused(what: &str, error: impl std::fmt::Display) -> Refusal {
    Refusal::new(format!("{what}: {error}."))
}

impl Studio {
    /// `sockets` is the path of the sockets for jobs without their last part, `1.sock`.
    pub fn open(files: Files, folder: Folder, sockets: PathBuf, root: &Path) -> Arc<Self> {
        let live = Live::load(&files.settings, &files.state.join("last-good.yaml"), None);
        let queue: Value = load(&files.state.join("queue.json")).unwrap_or_default();
        let studio = Self {
            state: Mutex::new(State {
                jobs: Vec::new(),
                next: queue["next"].as_u64().unwrap_or(1),
                paused: queue["paused"] == true,
                live,
                ability: Ability::default(),
                projects: Vec::new(),
                failed_scenes: HashMap::new(),
                running: HashMap::new(),
                asked: HashMap::new(),
            }),
            files,
            folder,
            events: Events::default(),
            sockets,
            root: root.into(),
            news: Condvar::new(),
        };
        studio.load_jobs();
        studio.look();
        studio.try_out(false);
        Arc::new(studio)
    }

    /// Starts the threads that do the work.
    pub fn start(self: &Arc<Self>) {
        for lane in [Lane::Long, Lane::Short] {
            let studio = self.clone();
            thread::spawn(move || {
                loop {
                    let id = studio.wait_for_job(lane);
                    studio.perform(id);
                }
            });
        }
        let studio = self.clone();
        thread::spawn(move || {
            loop {
                thread::sleep(LOOK_EVERY);
                studio.look();
                studio.let_go(HELD_FOR);
            }
        });
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        // A request that crashed must not take the queue with it
        self.state
            .lock()
            .unwrap_or_else(|broken| broken.into_inner())
    }

    // ------------------------------------------------------------ keeping jobs

    fn load_jobs(&self) {
        let mut jobs: Vec<Job> = fs::read_dir(self.files.state.join("jobs"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| load(&e.path()))
            .collect();
        jobs.sort_by_key(|job| job.id);
        jobs.retain(|job| job.kind.is_listed());
        for job in &mut jobs {
            if job.status != Status::Running {
                continue;
            }
            if job.kind == Kind::Render {
                // What is finished stays, and it goes on with the next frame
                job.status = Status::Queued;
                job.progress = None;
            } else {
                job.status = Status::Failed;
                job.ended = Some(now());
                job.error = Some(
                    "The Blender plugin was restarted while this ran. Look at the project before \
                     you do it again."
                        .into(),
                );
                let _ = self.folder.remove(&work_file(&job.project, job.id));
            }
            self.keep(job);
        }
        let mut state = self.state();
        let last = jobs.last().map_or(0, |job| job.id);
        state.next = state.next.max(last + 1);
        for job in jobs.iter().filter(|job| job.held) {
            state.asked.insert(job.id, Instant::now());
        }
        state.jobs = jobs;
    }

    fn keep(&self, job: &Job) {
        if job.kind.is_listed()
            && let Err(error) = save(&self.files.job(job.id), job)
        {
            eprintln!("job {} could not be saved: {error}", job.id);
        }
    }

    fn keep_queue(&self, state: &State) -> io::Result<()> {
        let queue = json!({ "next": state.next, "paused": state.paused });
        save(&self.files.state.join("queue.json"), &queue)
    }

    /// Changes a job, saves it, and tells the page.
    fn update(&self, id: u64, change: impl FnOnce(&mut Job)) {
        let mut state = self.state();
        if let Some(job) = state.jobs.iter_mut().find(|job| job.id == id) {
            change(job);
            self.keep(job);
            self.tell(job);
        }
        drop(state);
        self.news.notify_all();
    }

    fn tell(&self, job: &Job) {
        if job.kind.is_listed() {
            self.events.push("job", job.summary());
        }
    }

    /// Finished jobs beyond the limit leave the list. Their pictures stay.
    fn tidy(&self, state: &mut State) {
        let over = state.jobs.iter().filter(|job| job.status.is_over()).count();
        let mut extra = over.saturating_sub(KEPT_JOBS);
        state.jobs.retain(|job| {
            let goes = job.status.is_over() && (extra > 0 || !job.kind.is_listed());
            if goes {
                extra = extra.saturating_sub(1);
                self.forget(job.id);
            }
            !goes
        });
    }

    fn forget(&self, id: u64) {
        let _ = fs::remove_file(self.files.job(id));
        let _ = fs::remove_file(self.files.log(id));
    }

    // ------------------------------------------------------------ projects and settings

    /// Looks for changes in the projects folder and the settings file.
    pub fn look(&self) {
        let names = self.folder.projects().unwrap_or_default();
        let projects: Vec<_> = names
            .into_iter()
            .filter_map(|name| {
                let stamp = self.folder.stamp(&file_of(&name)).ok()?;
                Some((name, stamp))
            })
            .collect();
        let mut state = self.state();
        if state.projects != projects {
            state.projects = projects;
            self.events.push("projects", self.projects(&state));
        }
        let text = fs::read_to_string(&self.files.settings).unwrap_or_default();
        if text != state.live.text || (text.is_empty() && !self.files.settings.exists()) {
            self.load_settings(&mut state);
        }
    }

    fn load_settings(&self, state: &mut State) {
        let good = self.files.state.join("last-good.yaml");
        let before = state.live.settings.clone();
        state.live = Live::load(&self.files.settings, &good, Some(&before));
        self.events.push("settings", self.settings(state));
        if state.live.settings.blender != before.blender {
            self.add_try(state, true);
        }
    }

    pub fn projects(&self, state: &State) -> Value {
        let list = state.projects.iter().map(|(name, stamp)| {
            let history = self.versions(name).history();
            json!({ "name": name, "stamp": stamp,
                "undo": history.undo.last().map(|s| &s.what),
                "redo": history.redo.last().map(|s| &s.what) })
        });
        list.collect()
    }

    pub fn settings(&self, state: &State) -> Value {
        json!({ "settings": state.live.settings, "text": state.live.text,
            "problem": state.live.problem, "file": "~/.config/mainlib/blender.yaml" })
    }

    /// Changes single settings, or the whole text of the file.
    pub fn set(&self, caller: &Caller, request: &Value) -> Done<Value> {
        only_people(caller, "change the settings")?;
        self.look();
        let mut state = self.state();
        let text = match (&request["set"], &request["text"]) {
            (Value::Object(set), _) => rewrite(&state.live.text, set).map_err(Refusal::new)?,
            (_, Value::String(text)) => {
                if request["before"].as_str() != Some(&state.live.text) {
                    return Err(Refusal::new("The file was changed in the meantime.")
                        .hint("Look at the new text and change it again."));
                }
                crate::settings::Settings::parse(text).map_err(Refusal::new)?;
                text.clone()
            }
            _ => return Err(Refusal::new("There is nothing to set.")),
        };
        write(&self.files.settings, &text)
            .map_err(|e| refused("The settings could not be saved", e))?;
        self.load_settings(&mut state);
        Ok(self.settings(&state))
    }

    fn versions(&self, project: &str) -> Versions {
        Versions::new(self.files.versions(project))
    }

    /// The stamp of a project now, or that there is none.
    fn stamp_of(&self, project: &str) -> Done<String> {
        if !is_project(project) {
            return Err(Refusal::new("This is not the name of a project.").field("project"));
        }
        self.folder.stamp(&file_of(project)).map_err(|_| {
            Refusal::new(format!("There is no project named {project}."))
                .field("project")
                .hint("Ask for the list of projects, or make a new one.")
        })
    }

    /// Puts a project back to before the last change, or forward again.
    pub fn step(&self, caller: &Caller, project: &str, back: bool) -> Done<Value> {
        self.stamp_of(project)?;
        let state = self.state();
        let busy = |job: &&Job| {
            job.project == project && job.kind.changes_project() && is_waiting(job.status)
        };
        if state.jobs.iter().any(|job| busy(&job)) {
            return Err(Refusal::new("This project is being changed.")
                .hint("Wait until that is done, or cancel it."));
        }
        let versions = self.versions(project);
        let history = versions.history();
        let word = if back { "undo" } else { "redo" };
        let steps = if back { &history.undo } else { &history.redo };
        let Some(last) = steps.last() else {
            return Err(Refusal::new(format!("There is nothing to {word}.")));
        };
        if !caller.is_person() && last.by != caller.by {
            return Err(Refusal::new(format!(
                "An agent can only {word} its own changes, and {} made this one.",
                last.by.name
            )));
        }
        let done = versions.go(&self.folder, &file_of(project), back);
        drop(state);
        let done = done.map_err(|e| refused("The earlier version could not be put back", e))?;
        self.look();
        Ok(json!({ "what": done.map(|step| step.what) }))
    }

    // ------------------------------------------------------------ new jobs

    fn blank(kind: Kind, project: &str, by: &By) -> Job {
        Job {
            id: 0,
            kind,
            project: project.into(),
            by: by.clone(),
            status: Status::Queued,
            created: now(),
            started: None,
            ended: None,
            options: Map::new(),
            frames: None,
            progress: None,
            pictures: Vec::new(),
            error: None,
            line: None,
            result: None,
            content: Value::Null,
            key: None,
            held: false,
        }
    }

    fn renders_of(project: &str, id: u64) -> PathBuf {
        Path::new("renders").join(project).join(id.to_string())
    }

    /// Puts a job in the queue and gives what the page shows of it.
    fn add(&self, state: &mut State, mut job: Job) -> Done<Value> {
        let waiting = |job: &&Job| job.kind.is_listed() && job.status == Status::Queued;
        let limit = state.live.settings.limits.waiting;
        if job.kind.is_listed() && state.jobs.iter().filter(waiting).count() >= limit {
            return Err(Refusal::new(format!("{limit} jobs are already waiting."))
                .hint("Wait for one, or raise the limit in the settings."));
        }
        job.id = state.next;
        if job.kind == Kind::Render {
            // Pictures of a job that is no longer known are not written over
            while self
                .folder
                .path
                .join(Self::renders_of(&job.project, job.id))
                .exists()
            {
                job.id += 1;
            }
            // It renders the project as it is now, also if it changes while the job waits
            let (from, to) = (file_of(&job.project), work_file(&job.project, job.id));
            self.folder
                .second_name(&from, &to)
                .map_err(|e| refused("The project could not be prepared", e))?;
        }
        state.next = job.id + 1;
        self.keep_queue(state)
            .map_err(|e| refused("The queue could not be saved", e))?;
        if job.held {
            state.asked.insert(job.id, Instant::now());
        }
        self.keep(&job);
        self.tell(&job);
        let summary = job.summary();
        state.jobs.push(job);
        self.tidy(state);
        self.news.notify_all();
        Ok(summary)
    }

    pub fn render(&self, caller: &Caller, request: &Value) -> Done<Value> {
        let project = text(request, "id");
        self.stamp_of(project)?;
        let empty = Map::new();
        let options = request["options"].as_object().unwrap_or(&empty);
        record::check_options(options)?;
        let mut job = Self::blank(Kind::Render, project, &caller.by);
        job.frames = record::check_frames(&request["frames"])?;
        job.options = options.clone();
        job.held = request["held"] == true;
        job.key = request["key"].as_str().map(str::to_string);
        let mut state = self.state();
        state.ability.check()?;
        state.ability.options(options)?;
        if let Some(key) = &job.key {
            // The same key is the same job, unless nobody waited for it any more
            let same = |j: &&Job| j.key.as_ref() == Some(key) && j.status != Status::Cancelled;
            if let Some(known) = state.jobs.iter().find(same) {
                let known = known.summary();
                let id = known["id"].as_u64().unwrap_or_default();
                state.asked.insert(id, Instant::now());
                return Ok(known);
            }
        }
        self.add(&mut state, job)
    }

    pub fn edit(&self, caller: &Caller, project: &str, changes: &Value) -> Done<Value> {
        self.stamp_of(project)?;
        record::check_changes(changes)?;
        let mut job = Self::blank(Kind::Edit, project, &caller.by);
        job.content = changes.clone();
        let mut state = self.state();
        state.ability.check()?;
        self.add(&mut state, job)
    }

    pub fn new_project(&self, caller: &Caller, project: &str) -> Done<Value> {
        if !is_project(project) {
            return Err(Refusal::new("This cannot be the name of a project.")
                .field("id")
                .hint("Use a name such as robot, or film/shot 1 for one in a folder."));
        }
        if self.stamp_of(project).is_ok() {
            return Err(
                Refusal::new(format!("There already is a project named {project}.")).field("id"),
            );
        }
        let mut state = self.state();
        state.ability.check()?;
        self.add(&mut state, Self::blank(Kind::New, project, &caller.by))
    }

    pub fn script(&self, caller: &Caller, project: &str, script: &str) -> Done<Value> {
        self.stamp_of(project)?;
        if script.trim().is_empty() {
            return Err(Refusal::new("The script is empty.").field("script"));
        }
        if script.len() > LONGEST_SCRIPT {
            return Err(Refusal::new("The script is too long.").field("script"));
        }
        let mut job = Self::blank(Kind::Script, project, &caller.by);
        job.content = script.into();
        let mut state = self.state();
        state.ability.check()?;
        let rights = &state.live.settings.scripts;
        if !rights.on {
            return Err(Refusal::new("Scripts are switched off.")
                .hint("A person can switch them on in the settings of the Blender page."));
        }
        if !caller.is_person() {
            match rights.agents {
                Agents::Allow => {}
                Agents::Off => {
                    return Err(Refusal::new("Agents may not run scripts here.")
                        .hint("Use the other commands, or ask a person."));
                }
                Agents::Ask => {
                    let asking = |job: &&Job| job.status == Status::Asking;
                    if state.jobs.iter().filter(asking).count() >= MOST_ASKING {
                        return Err(Refusal::new("Too many scripts already wait for a person."));
                    }
                    job.status = Status::Asking;
                }
            }
        }
        self.add(&mut state, job)
    }

    /// A person's answer to an agent that asked to run a script.
    pub fn answer(&self, caller: &Caller, id: u64, yes: bool) -> Done {
        only_people(caller, "allow a script")?;
        self.expect(id, "waits for an answer", |s| s == Status::Asking)?;
        self.update(id, |job| {
            if yes {
                job.status = Status::Queued;
            } else {
                job.status = Status::Cancelled;
                job.ended = Some(now());
                job.error = Some(format!("{} did not allow it.", caller.by.name));
            }
        });
        Ok(())
    }

    /// The job, if it is in one of these states.
    fn expect(&self, id: u64, words: &str, fits: impl Fn(Status) -> bool) -> Done<Job> {
        let state = self.state();
        let job = state.jobs.iter().find(|j| j.id == id && j.kind.is_listed());
        let job = job.ok_or_else(|| Refusal::new(format!("There is no job {id}.")))?;
        match fits(job.status) {
            true => Ok(job.clone()),
            false => Err(Refusal::new(format!("Job {id} no longer {words}."))),
        }
    }

    // ------------------------------------------------------------ the queue

    pub fn cancel(&self, caller: &Caller, id: u64) -> Done {
        let job = self.expect(id, "goes on", |s| !s.is_over())?;
        if !caller.is_person() && job.by != caller.by {
            return Err(Refusal::new("An agent can only cancel its own jobs."));
        }
        self.cancel_now(id, &format!("Cancelled by {}.", caller.by.name));
        Ok(())
    }

    fn cancel_now(&self, id: u64, why: &str) {
        let running = self.state().running.get(&id).cloned();
        if let Some(cancel) = running {
            // Its own thread writes down how it ended
            return cancel.cancel();
        }
        self.update(id, |job| {
            if !job.status.is_over() {
                job.status = Status::Cancelled;
                job.ended = Some(now());
                job.error = Some(why.into());
                let _ = self.folder.remove(&work_file(&job.project, id));
            }
        });
    }

    /// Cancels jobs that someone waited for, and no longer does.
    pub fn let_go(&self, after: Duration) {
        let left: Vec<u64> = {
            let state = self.state();
            let held = state.jobs.iter().filter(|j| j.held && !j.status.is_over());
            held.filter(|j| {
                state
                    .asked
                    .get(&j.id)
                    .is_none_or(|at| at.elapsed() >= after)
            })
            .map(|job| job.id)
            .collect()
        };
        for id in left {
            self.cancel_now(id, "Cancelled, because nobody waited for it any more.");
        }
    }

    /// Lets a waiting job go before the others.
    pub fn first(&self, caller: &Caller, id: u64) -> Done {
        only_people(caller, "change the order")?;
        self.expect(id, "waits", |s| s == Status::Queued)?;
        let mut state = self.state();
        if let Some(at) = state.jobs.iter().position(|job| job.id == id) {
            let job = state.jobs.remove(at);
            let queued = |job: &Job| job.status == Status::Queued;
            let to = state.jobs.iter().position(queued).unwrap_or(at);
            state.jobs.insert(to, job);
        }
        self.events.push("again", Value::Null);
        Ok(())
    }

    /// Takes a finished job off the list, and its pictures away if wanted.
    pub fn remove(&self, caller: &Caller, id: u64, pictures: bool) -> Done {
        only_people(caller, "remove jobs")?;
        let job = self.expect(id, "can be removed", |_| true)?;
        if !job.status.is_over() {
            return Err(Refusal::new("This job is not done yet.").hint("Cancel it first."));
        }
        if pictures && job.kind == Kind::Render {
            match remove_all(&self.folder, &Self::renders_of(&job.project, id)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    return Err(refused("The pictures could not be removed", e));
                }
                _ => {}
            }
        }
        self.state().jobs.retain(|job| job.id != id);
        self.forget(id);
        self.events.push("removed", json!({ "id": id }));
        Ok(())
    }

    /// Renders wait while paused. Small changes still go on.
    pub fn pause(&self, caller: &Caller, on: bool) -> Done {
        only_people(caller, "pause the queue")?;
        let mut state = self.state();
        state.paused = on;
        self.keep_queue(&state)
            .map_err(|e| refused("The queue could not be saved", e))?;
        self.events.push("paused", json!({ "paused": on }));
        drop(state);
        self.news.notify_all();
        Ok(())
    }

    /// Renders or runs the same again, with the project as it is now.
    pub fn again(&self, caller: &Caller, id: u64) -> Done<Value> {
        let job = self.expect(id, "can be done again", Status::is_over)?;
        match job.kind {
            Kind::Render => self.render(
                caller,
                &json!({ "id": job.project, "options": job.options, "frames": job.frames }),
            ),
            Kind::Script => {
                let script = job.content.as_str().unwrap_or_default();
                self.script(caller, &job.project, script)
            }
            _ => Err(Refusal::new("Only renders and scripts can be done again.")),
        }
    }

    /// Waits a while for a job to end. Gives the job as it is then.
    pub fn wait(&self, id: u64, most: Duration) -> Done<Value> {
        let until = Instant::now() + most.min(WAIT);
        let mut state = self.state();
        loop {
            state.asked.insert(id, Instant::now());
            let job = state.jobs.iter().find(|job| job.id == id);
            let job = job.ok_or_else(|| Refusal::new(format!("There is no job {id}.")))?;
            let left = until.saturating_duration_since(Instant::now());
            if job.status.is_over() || left.is_zero() {
                return Ok(self.with_files(job));
            }
            let waited = self.news.wait_timeout(state, left);
            state = waited.unwrap_or_else(|broken| broken.into_inner()).0;
        }
    }

    /// A job with the folder of its pictures.
    pub fn with_files(&self, job: &Job) -> Value {
        let mut all = job.summary();
        if job.kind == Kind::Render {
            let folder = self
                .folder
                .path
                .join(Self::renders_of(&job.project, job.id));
            all["folder"] = json!(folder);
        }
        all
    }

    pub fn job(&self, id: u64) -> Done<Job> {
        self.expect(id, "", |_| true)
    }

    // ------------------------------------------------------------ what the page looks at

    /// What a project looks like, or that it is still being worked out.
    pub fn scene(&self, project: &str, by: &By) -> Done<Value> {
        let stamp = self.stamp_of(project)?;
        let folder = self.files.scene(project);
        let read = |name: &str| fs::read_to_string(folder.join(name));
        if read("stamp").is_ok_and(|s| s == stamp)
            && let Ok(text) = read("scene.json")
            && let Ok(scene) = serde_json::from_str::<Value>(&text)
        {
            let size = fs::metadata(folder.join("scene.bin")).map_or(0, |m| m.len());
            return Ok(json!({ "stamp": stamp, "scene": scene, "size": size }));
        }
        let mut state = self.state();
        if let Some((of, why)) = state.failed_scenes.get(project)
            && *of == stamp
        {
            return Ok(json!({ "stamp": stamp, "failed": why }));
        }
        if !state.ability.known {
            // The page asks again when that is done
            return Ok(json!({ "stamp": stamp, "waiting": true }));
        }
        state.ability.check()?;
        let same = |job: &&Job| {
            job.project == project
                && !matches!(job.kind, Kind::Render)
                && matches!(job.status, Status::Queued | Status::Running)
        };
        // A change gives a new scene at its end, so it is not opened on top of that
        if !state.jobs.iter().any(|job| same(&job)) {
            self.add(&mut state, Self::blank(Kind::Open, project, by))?;
        }
        Ok(json!({ "stamp": stamp, "waiting": true }))
    }

    /// Opens a project again after it failed.
    pub fn open_again(&self, project: &str, by: &By) -> Done<Value> {
        self.state().failed_scenes.remove(project);
        self.scene(project, by)
    }

    /// The shapes of a scene, for the version that the page has.
    pub fn shapes(&self, project: &str, stamp: &str) -> Done<fs::File> {
        let folder = self.files.scene(project);
        // Opened first, so that it cannot be replaced between the check and the reading
        let file = fs::File::open(folder.join("scene.bin"));
        if fs::read_to_string(folder.join("stamp")).is_ok_and(|s| s == stamp)
            && let Ok(file) = file
        {
            return Ok(file);
        }
        Err(Refusal::new("The project has changed since.").hint("Load the scene again."))
    }

    /// A picture of a render: as it was rendered, or a copy that every browser can show.
    pub fn picture(&self, id: u64, frame: i64, original: bool) -> Done<(fs::File, String)> {
        let job = self.job(id)?;
        let picture = job.pictures.iter().find(|p| p.frame == frame);
        let picture = picture
            .ok_or_else(|| Refusal::new(format!("There is no picture of frame {frame} yet.")))?;
        let folder = Self::renders_of(&job.project, id);
        let file = match original {
            true => folder.join(&picture.file),
            false => folder.join(".small").join(format!("{frame:04}.jpg")),
        };
        let open = self.folder.read(&file);
        let open = open.map_err(|_| {
            Refusal::new("The picture is no longer in the projects folder.")
                .hint(format!("It was at {}", file.display()))
        })?;
        Ok((open, picture.file.clone()))
    }

    // ------------------------------------------------------------ doing a job

    fn wait_for_job(&self, lane: Lane) -> u64 {
        let mut state = self.state();
        loop {
            let ready = |job: &&Job| {
                job.lane() == lane
                    && job.status == Status::Queued
                    && !(lane == Lane::Long && (state.paused || !state.ability.known))
            };
            if let Some(id) = state.jobs.iter().find(ready).map(|job| job.id) {
                state.running.insert(id, Arc::default());
                return id;
            }
            let waited = self.news.wait(state);
            state = waited.unwrap_or_else(|broken| broken.into_inner());
        }
    }

    fn perform(&self, id: u64) {
        let (job, cancel) = {
            let state = self.state();
            let job = state.jobs.iter().find(|job| job.id == id).cloned();
            (job, state.running.get(&id).cloned())
        };
        let (Some(job), Some(cancel)) = (job, cancel) else {
            return;
        };
        self.update(id, |job| {
            job.status = Status::Running;
            job.started = Some(now());
        });
        let end = match job.kind {
            Kind::Try => self.do_try(&job, &cancel),
            Kind::Render => self.do_render(&job, &cancel),
            Kind::Open => self.do_open(&job, &cancel),
            Kind::Script | Kind::Edit | Kind::New => self.do_change(&job, &cancel),
        };
        self.state().running.remove(&id);
        if let Err(error) = &end {
            self.files.add_to_log(id, error);
        }
        self.update(id, |job| {
            job.ended = Some(now());
            job.status = match (&end, cancel.is_cancelled()) {
                (Ok(()), _) => Status::Done,
                (_, true) => Status::Cancelled,
                _ => Status::Failed,
            };
            // What Blender itself said tells more than how it ended
            if let Err(error) = end {
                job.error.get_or_insert(error);
            }
        });
        self.tidy(&mut self.state());
    }

    /// Runs Blender for a job and takes in what it says.
    fn blender(
        &self,
        job: &Job,
        open: Option<&Path>,
        request: Value,
        cancel: &Cancel,
        report: &mut dyn FnMut(&Value),
    ) -> Result<PathBuf, String> {
        let results = self.files.state.join("work").join(job.id.to_string());
        let _ = fs::remove_dir_all(&results);
        make_folder(&results).map_err(|e| e.to_string())?;
        let (program, limits) = {
            let state = self.state();
            (
                state.ability.path.clone(),
                state.live.settings.limits.clone(),
            )
        };
        let order = Order {
            blender: program,
            open: open.map(|file| self.folder.path.join(file)),
            request,
            seconds: limits.minutes * 60,
            memory: limits.memory_gb.map_or(u64::MAX, |gb| gb << 30),
        };
        let mut told: Option<Instant> = None;
        let mut why = None;
        let mut hear = |news: News| match news {
            News::Log(line) => {
                self.files.add_to_log(job.id, &line);
                why = why.take().or_else(|| missing_library(&line));
                if job.kind.is_listed() && told.is_none_or(|at| at.elapsed() > LOG_NEWS) {
                    told = Some(Instant::now());
                    self.events.push("log", json!({ "id": job.id }));
                }
            }
            News::Report(said) if said["report"] == "failed" => {
                let words = said["error"].as_str().unwrap_or("It failed.");
                why = Some(words.chars().take(1000).collect::<String>());
                let line = said["line"].as_u64();
                self.update(job.id, |job| job.line = line);
            }
            News::Report(said) => report(&said),
        };
        let socket = format!("{}{}.sock", self.sockets.display(), job.lane() as u8);
        let end = work::run(Path::new(&socket), &order, &results, cancel, &mut hear);
        if job.kind.is_listed() {
            self.events.push("log", json!({ "id": job.id }));
        }
        match end {
            Ok(()) => Ok(results),
            Err(error) => {
                let _ = fs::remove_dir_all(&results);
                Err(why.filter(|_| !cancel.is_cancelled()).unwrap_or(error))
            }
        }
    }

    fn do_render(&self, job: &Job, cancel: &Cancel) -> Result<(), String> {
        let work = work_file(&job.project, job.id);
        let result = self.do_frames(job, &work, cancel);
        let _ = self.folder.remove(&work);
        let _ = fs::remove_dir_all(self.files.state.join("work").join(job.id.to_string()));
        result
    }

    fn do_frames(&self, job: &Job, work: &Path, cancel: &Cancel) -> Result<(), String> {
        let ability = self.state().ability.clone();
        let words = |r: Refusal| r.error;
        ability.check().map_err(words)?;
        let options = ability.options(&job.options).map_err(words)?;
        let to = Self::renders_of(&job.project, job.id);
        self.folder
            .make_folder(&to)
            .map_err(|e| format!("The folder for the pictures could not be made: {e}."))?;
        // After a restart it goes on after the last picture
        let frames = match (job.frames, job.pictures.last()) {
            (Some([_, last]), Some(done)) if done.frame >= last => return Ok(()),
            (Some([_, last]), Some(done)) => Some([done.frame + 1, last]),
            (frames, _) => frames,
        };
        let request = json!({ "job": "render", "to": self.folder.path.join(&to), "frames": frames,
            "options": options, "eevee": ability.eevee.is_some() });
        let mut report = |said: &Value| {
            let number = |name: &str| said[name].as_i64().unwrap_or_default();
            let samples = |name: &str| said[name].as_u64().unwrap_or_default();
            self.update(job.id, |job| match said["report"].as_str() {
                Some("begin") => {
                    let [first, last] = [number("first"), number("last")];
                    // Known only now if the project itself says which frame it is at
                    let all = *job.frames.get_or_insert([first, last]);
                    job.progress = Some(Progress {
                        first: all[0],
                        last: all[1],
                        frame: first,
                        sample: 0,
                        samples: samples("samples"),
                    });
                }
                Some("progress") => {
                    if let Some(progress) = &mut job.progress {
                        progress.frame = number("frame");
                        progress.sample = samples("sample");
                        progress.samples = samples("samples");
                    }
                }
                Some("frame") => {
                    let file = said["file"].as_str().unwrap_or_default();
                    let frame = number("frame");
                    let known = job.pictures.iter().any(|p| p.frame == frame);
                    // It is opened by this name later, so it must be a plain name
                    if !known && !file.is_empty() && !file.contains('/') {
                        let seconds = said["seconds"].as_f64().unwrap_or_default();
                        job.pictures.push(Picture {
                            frame,
                            file: file.into(),
                            seconds,
                        });
                    }
                    if let Some(progress) = &mut job.progress {
                        progress.sample = 0;
                    }
                }
                _ => {}
            });
        };
        self.blender(job, Some(work), request, cancel, &mut report)?;
        let state = self.state();
        let done = state.jobs.iter().find(|j| j.id == job.id);
        match done.is_some_and(|job| !job.pictures.is_empty()) {
            true => Ok(()),
            false => Err("Blender ended without a picture.".into()),
        }
    }

    fn do_open(&self, job: &Job, cancel: &Cancel) -> Result<(), String> {
        let file = file_of(&job.project);
        let stamp = self.folder.stamp(&file).map_err(|e| e.to_string())?;
        let request = json!({ "job": "open" });
        let done = self
            .blender(job, Some(&file), request, cancel, &mut |_| {})
            .and_then(|results| self.keep_scene(&job.project, &stamp, &results));
        if let Err(error) = &done {
            let failed = (stamp, error.clone());
            let mut state = self.state();
            state.failed_scenes.insert(job.project.clone(), failed);
        }
        self.events.push("scene", json!({ "project": job.project }));
        done
    }

    /// Keeps what the page shows of a project.
    fn keep_scene(&self, project: &str, stamp: &str, results: &Path) -> Result<(), String> {
        let words = |e: io::Error| format!("The scene could not be kept: {e}.");
        let size = fs::metadata(results.join(RESULTS[0])).map_err(words)?.len();
        if size > LONGEST_SCENE {
            let _ = fs::remove_dir_all(results);
            return Err("This project has too many objects to show here.".into());
        }
        let folder = self.files.scene(project);
        write(&results.join("stamp"), stamp).map_err(words)?;
        write(&results.join("project"), project).map_err(words)?;
        let _ = fs::remove_dir_all(&folder);
        folder.parent().map_or(Ok(()), make_folder).map_err(words)?;
        fs::rename(results, &folder).map_err(words)
    }

    /// A script, changes to objects, or a new project. Blender works on a file of its own, which
    /// takes the place of the project only if all went well.
    fn do_change(&self, job: &Job, cancel: &Cancel) -> Result<(), String> {
        let work = work_file(&job.project, job.id);
        let result = self.do_change_in(job, &work, cancel);
        // Not there any more if it went well
        let _ = self.folder.remove(&work);
        self.look();
        self.events.push("scene", json!({ "project": job.project }));
        result
    }

    fn do_change_in(&self, job: &Job, work: &Path, cancel: &Cancel) -> Result<(), String> {
        let file = file_of(&job.project);
        let is_new = job.kind == Kind::New;
        let words = |what: &str, e: io::Error| format!("{what}: {e}.");
        let mut request = json!({ "file": self.folder.path.join(work) });
        let before = match is_new {
            true => {
                if let Some(parent) = file.parent().filter(|p| !p.as_os_str().is_empty()) {
                    let made = self.folder.make_folder(parent);
                    made.map_err(|e| words("The folder could not be made", e))?;
                }
                String::new()
            }
            false => {
                let made = self.folder.second_name(&file, work);
                made.map_err(|e| words("The project could not be prepared", e))?;
                request["compress"] = self.is_compressed(work).into();
                self.folder.stamp(work).map_err(|e| e.to_string())?
            }
        };
        request["job"] = json!(job.kind);
        match job.kind {
            Kind::Script => request["script"] = job.content.clone(),
            Kind::Edit => request["changes"] = job.content.clone(),
            _ => {}
        }
        let mut result = Value::Null;
        let mut report = |said: &Value| {
            if said["report"] == "done" {
                result = said.clone();
            }
        };
        let open = (!is_new).then_some(work);
        let results = self.blender(job, open, request, cancel, &mut report)?;

        // Nothing else changes projects while this holds
        let state = self.state();
        let now_there = self.folder.stamp(&file).unwrap_or_default();
        if now_there != before {
            return Err(
                "Someone else changed the project in the meantime, so this was not \
                 saved. Do it again."
                    .into(),
            );
        }
        let after = self.folder.stamp(work);
        let after = after.map_err(|e| words("Blender did not save the project", e))?;
        if after == before {
            return Err("Blender did not save the project.".into());
        }
        let versions = self.versions(&job.project);
        let kept = match is_new {
            true => None,
            false => {
                let content = self.folder.read(&file);
                let kept = content.and_then(|mut file| versions.keep(&mut file));
                Some(kept.map_err(|e| {
                    words(
                        "The version before could not be kept, so nothing was changed",
                        e,
                    )
                })?)
            }
        };
        let renamed = self.folder.rename(work, &file);
        renamed.map_err(|e| words("The project could not be saved", e))?;
        if let Some(n) = kept {
            let step = Step {
                n,
                what: job.words(),
                by: job.by.clone(),
                at: now(),
            };
            let most = state.live.settings.undo;
            if let Err(error) = versions.changed(step, most) {
                eprintln!("undo of {} could not be saved: {error}", job.project);
            }
        }
        drop(state);
        // The change is made. A scene that cannot be kept is only drawn again later.
        let _ = self.keep_scene(&job.project, &after, &results);
        let _ = fs::remove_dir_all(&results);
        if let Some(result) = result.as_object_mut() {
            result.remove("report");
        }
        self.update(job.id, |job| job.result = Some(result));
        Ok(())
    }

    /// Whether a .blend file is packed, so that it is saved the same way.
    fn is_compressed(&self, file: &Path) -> bool {
        let mut start = [0; 4];
        let read = self
            .folder
            .read(file)
            .and_then(|mut f| f.read_exact(&mut start));
        // The marks of the two ways that Blender has used
        read.is_ok() && (start == [0x28, 0xb5, 0x2f, 0xfd] || start[..2] == [0x1f, 0x8b])
    }

    // ------------------------------------------------------------ what works on this server

    /// Finds out what works, if that is not known yet or if a person asks.
    pub fn try_out(&self, anew: bool) {
        let mut state = self.state();
        self.add_try(&mut state, anew);
    }

    fn add_try(&self, state: &mut State, anew: bool) {
        let file = self.files.state.join("ability.json");
        let wanted = state.live.settings.blender.clone();
        let path = match blender::find(wanted.as_deref(), &self.root) {
            Ok(path) => path,
            Err(problem) => {
                state.ability = Ability {
                    problem: Some(problem),
                    known: true,
                    ..Ability::default()
                };
                return self.events.push("ability", json!(state.ability));
            }
        };
        let of = blender::mark(&path);
        if !anew
            && let Some(known) = load::<Ability>(&file)
            && known.of == of
        {
            state.ability = known;
            return;
        }
        state.ability = Ability {
            of,
            path,
            ..Ability::default()
        };
        self.events.push("ability", json!(state.ability));
        if !state
            .jobs
            .iter()
            .any(|job| job.kind == Kind::Try && job.status == Status::Queued)
        {
            let by = Caller::person("dashboard").by;
            let _ = self.add(state, Self::blank(Kind::Try, "", &by));
        }
    }

    fn do_try(&self, job: &Job, cancel: &Cancel) -> Result<(), String> {
        let mut ability = self.state().ability.clone();
        let mut trying = None;
        let mut skip: Vec<String> = Vec::new();
        // A graphics driver can take Blender down with it. Then the others get their turn.
        let end = loop {
            let request = json!({ "job": "try", "what": "cycles", "skip": skip });
            let mut learn = |said: &Value| ability.learn(said, &mut trying);
            let end = self.blender(job, None, request, cancel, &mut learn);
            skip.extend(ability.devices.iter().map(|d| d.kind.clone()));
            match trying.take() {
                Some(crashed) if end.is_err() && skip.len() < 10 => skip.push(crashed),
                _ => break end,
            }
        };
        if ability.version.is_empty() || ability.devices.is_empty() {
            let why = end.err().unwrap_or("it rendered nothing".into());
            ability.problem = Some(format!("Blender does not work here. {why}"));
        } else if ability.is_too_old() {
            let (major, minor) = OLDEST;
            ability.problem = Some(format!(
                "Blender {} is too old. This needs {major}.{minor} or newer.",
                ability.version
            ));
        } else {
            let request = json!({ "job": "try", "what": "eevee" });
            let mut learn = |said: &Value| ability.learn(said, &mut trying);
            // Without a graphics system Blender just ends, and that is an answer too
            let _ = self.blender(job, None, request, cancel, &mut learn);
        }
        ability.known = true;
        let mut state = self.state();
        if state.ability.of != ability.of {
            return Ok(()); // Another Blender was chosen in the meantime
        }
        // A problem may go away without the program changing, so it is not remembered
        if ability.problem.is_none() {
            let _ = save(&self.files.state.join("ability.json"), &ability);
        }
        state.ability = ability;
        self.events.push("ability", json!(state.ability));
        drop(state);
        self.news.notify_all();
        Ok(())
    }
}

/// What the system says when a program needs a library that is not there, in plain words.
fn missing_library(line: &str) -> Option<String> {
    let (_, rest) = line.split_once("error while loading shared libraries: ")?;
    let name = rest.split(':').next()?;
    Some(format!(
        "Blender needs {name}, which is not on this server. To see what to install, run in a \
         terminal: sudo mainlib-blender get"
    ))
}

fn is_waiting(status: Status) -> bool {
    matches!(status, Status::Queued | Status::Running)
}

fn only_people(caller: &Caller, what: &str) -> Done {
    match caller.is_person() {
        true => Ok(()),
        false => Err(Refusal::new(format!("Only a person can {what}."))),
    }
}

pub fn text<'a>(request: &'a Value, name: &str) -> &'a str {
    request[name].as_str().unwrap_or_default()
}
