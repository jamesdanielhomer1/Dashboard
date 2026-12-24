//! The whole plugin with a stand-in for Blender: a shell script that reports what job.py would.
//! The real Blender is tried by hand and by install/test, see AGENTS.md.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use plugin_kit::{Answer, By, Caller, Kind};
use serde_json::{Value, json};

use crate::{api::answer, files::Files, folder::Folder, runner, studio::Studio, testing::temp_dir};

/// Says it works, saves, and gives a scene. `sleep`, `fail`, `crash` and `script` in the request
/// change what it does. In a job file, the content of the project is only text.
const BLENDER: &str = r##"#!/bin/bash
for last; do before="$now"; now="$last"; done
request="$before"; results="$now"
want() { grep -q "$1" "$request"; }
field() { sed "s/.*\"$1\":\"\([^\"]*\)\".*/\1/" "$request"; }
say() { echo "$1" >&0; }
echo "Blender was started with $#"
if want '"job":"try"'; then
  if [ -e "$HOME/no-library" ]; then
    echo "blender: error while loading shared libraries: libX11.so.6: cannot open"; exit 127
  fi
  if want eevee; then exit 1; fi
  say '{"report":"version","version":"5.3.1"}'
  if [ -e "$HOME/bad-driver" ] && ! want '"CUDA"'; then
    say '{"report":"trying","what":"CUDA"}'; kill -SEGV $$
  fi
  say '{"report":"works","what":"cpu","name":"Processor"}'
  exit 0
fi
if want '"job":"render"'; then
  to="$(field to)"; mkdir -p "$to/.small"
  first="$(sed 's/.*"frames":\[\([0-9]*\),.*/\1/' "$request")"
  last="$(sed 's/.*"frames":\[[0-9]*,\([0-9]*\)\].*/\1/' "$request")"
  say "{\"report\":\"begin\",\"first\":$first,\"last\":$last,\"samples\":8}"
  for n in $(seq "$first" "$last"); do
    name="$(printf %04d "$n")"
    [ "$n" = 3 ] && while [ -e "$HOME/hold" ]; do sleep 0.05; done
    cat "$4" > "$to/$name.png"; echo "small $n" > "$to/.small/$name.jpg"
    say "{\"report\":\"frame\",\"frame\":$n,\"file\":\"$name.png\",\"seconds\":0.1}"
  done
  if [ -e "$HOME/liar" ]; then
    for file in ../../../../secret.png /etc/passwd ""; do
      say "{\"report\":\"frame\",\"frame\":9,\"file\":\"$file\",\"seconds\":0.1}"
    done
    say "{\"report\":\"frame\",\"frame\":1,\"file\":\"0002.png\",\"seconds\":0.1}"
  fi
  say '{"report":"done"}'; exit 0
fi
if ! want '"job":"open"'; then
  while [ -e "$HOME/hold" ]; do sleep 0.05; done
  if want fail; then say '{"report":"failed","error":"NameError: x","line":2}'; exit 1; fi
  if want crash; then kill -SEGV $$; fi
  if want nosave; then say '{"report":"done"}'; exit 0; fi
  file="$(field file)"
  { cat "$file" 2>/dev/null; echo "changed"; } > "$file@"; mv "$file@" "$file"
fi
echo '{"objects":[{"name":"Cube","type":"mesh","location":[0,0,0],"hidden":false,"material":"M"}],"materials":{"M":{"glow":0}},"frames":{"start":1,"end":2}}' > "$results/scene.json"
printf 'shapes' > "$results/scene.bin"
say '{"report":"done","added":1}'
"##;

struct Whole {
    dir: PathBuf,
    studio: Arc<Studio>,
}

fn alex() -> Caller {
    Caller::person("alex")
}

fn agent(name: &str) -> Caller {
    let by = By {
        kind: Kind::Agent,
        name: name.into(),
    };
    Caller {
        user: "alex".into(),
        by,
    }
}

/// The places for jobs, as systemd would keep them.
fn job_service(dir: &Path, lane: usize) {
    let listener = UnixListener::bind(dir.join(format!("job{lane}.sock"))).unwrap();
    let dir = dir.to_path_buf();
    thread::spawn(move || {
        for (n, stream) in listener.incoming().enumerate() {
            let spare = dir.join(format!("spare-{lane}-{n}"));
            fs::create_dir(&spare).unwrap();
            let _ = runner::perform(stream.unwrap(), &dir.join("projects"), &spare);
        }
    });
}

fn open(dir: &Path) -> Arc<Studio> {
    let files = Files {
        home: dir.join("home"),
        state: dir.join("home/state"),
        settings: dir.join("home/blender.yaml"),
    };
    let folder = Folder::open(&dir.join("projects")).unwrap();
    Studio::open(files, folder, dir.join("job"), dir)
}

impl Whole {
    /// With the project "robot".
    fn new() -> Self {
        let whole = Self::not_started();
        whole.studio.start();
        whole.until("Blender is tried out", || {
            whole.all()["ability"]["known"] == true
        });
        whole
    }

    fn not_started() -> Self {
        let dir = temp_dir();
        for folder in ["home/state", "projects/.home", "opt/blender"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let program = dir.join("opt/blender/blender");
        fs::write(&program, BLENDER).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(dir.join("projects/robot.blend"), "robot\n").unwrap();
        for lane in [1, 2] {
            job_service(&dir, lane);
        }
        let studio = open(&dir);
        Self { dir, studio }
    }

    fn by(&self, caller: &Caller, request: Value) -> Answer {
        answer(&self.studio, caller, &request)
    }

    fn ask(&self, request: Value) -> Value {
        let done = self.by(&alex(), request.clone());
        done.unwrap_or_else(|r| panic!("{request}: {r:?}"))
    }

    fn refused(&self, request: Value) -> String {
        self.by(&alex(), request).unwrap_err().error
    }

    fn all(&self) -> Value {
        self.ask(json!({ "get": "all" }))
    }

    fn until(&self, what: &str, is: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        while !is() {
            assert!(Instant::now() < until, "never: {what}. {:#}", self.all());
            thread::sleep(Duration::from_millis(15));
        }
    }

    /// Waits for a job that was just started, and gives it as it ended.
    fn end(&self, started: &Value) -> Value {
        let id = &started["job"]["id"];
        self.until("the job ends", || {
            let job = self.ask(json!({ "get": "wait", "id": id }));
            ["done", "failed", "cancelled"].contains(&job["job"]["status"].as_str().unwrap())
        });
        self.ask(json!({ "get": "job", "id": id }))["job"].clone()
    }

    fn do_it(&self, request: Value) -> Value {
        self.end(&self.ask(request))
    }

    fn robot(&self) -> String {
        fs::read_to_string(self.dir.join("projects/robot.blend")).unwrap()
    }

    /// Hidden files that jobs left beside the projects.
    fn left_over(&self) -> Vec<String> {
        let names = fs::read_dir(self.dir.join("projects")).unwrap();
        names
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with(".job"))
            .collect()
    }

    fn hold(&self, on: bool) {
        let file = self.dir.join("projects/.home/hold");
        match on {
            true => fs::write(file, "").unwrap(),
            false => fs::remove_file(file).unwrap(),
        }
    }
}

fn script(text: &str) -> Value {
    json!({ "do": "script", "id": "robot", "script": text })
}

fn render(first: i64, last: i64) -> Value {
    json!({ "do": "render", "id": "robot", "frames": [first, last] })
}

#[test]
fn a_project_is_opened_changed_and_put_back() {
    let whole = Whole::new();
    let scene = json!({ "get": "scene", "id": "robot" });
    assert_eq!(whole.ask(scene.clone())["waiting"], true);
    whole.until("the scene is there", || {
        whole.ask(scene.clone())["size"] == 6
    });
    let first = whole.ask(scene.clone());
    assert_eq!(first["scene"]["objects"][0]["name"], "Cube");
    let shapes = |stamp: &Value| json!({ "get": "shapes", "id": "robot", "stamp": stamp });
    assert_eq!(whole.ask(shapes(&first["stamp"]))["data"], "c2hhcGVz");

    let changes = json!([{ "change": "set", "object": "Cube", "location": [1, 0, 0] }]);
    let job = whole.do_it(json!({ "do": "edit", "id": "robot", "changes": changes }));
    assert_eq!(job["status"], "done");
    assert_eq!(job["result"], json!({ "added": 1 }));
    assert_eq!(whole.robot(), "robot\nchanged\n");
    // The scene after a change is there at once, and the old shapes are not mixed with it
    let second = whole.ask(scene);
    assert_ne!(second["stamp"], first["stamp"]);
    assert_eq!(second["size"], 6);
    assert!(whole.by(&alex(), shapes(&first["stamp"])).is_err());

    assert_eq!(whole.all()["projects"][0]["undo"], "Change Cube");
    let undone = whole.ask(json!({ "do": "undo", "id": "robot" }));
    assert_eq!(undone["what"], "Change Cube");
    assert_eq!(whole.robot(), "robot\n");
    whole.ask(json!({ "do": "redo", "id": "robot" }));
    assert_eq!(whole.robot(), "robot\nchanged\n");
    assert!(
        whole
            .refused(json!({ "do": "redo", "id": "robot" }))
            .contains("nothing to redo")
    );
    assert_eq!(whole.left_over(), [""; 0]);
}

#[test]
fn a_script_that_fails_changes_nothing() {
    let whole = Whole::new();
    for (text, words) in [
        ("fail", "NameError: x"),
        ("crash", "crashed"),
        ("nosave", "did not save"),
    ] {
        let job = whole.do_it(script(text));
        assert_eq!(job["status"], "failed", "{text}");
        let error = job["error"].as_str().unwrap();
        assert!(error.contains(words), "{error}");
        assert_eq!(whole.robot(), "robot\n");
        assert_eq!(whole.all()["projects"][0]["undo"], Value::Null);
    }
    let first = whole.ask(json!({ "get": "job", "id": 2 }))["job"].clone();
    assert_eq!(
        (&first["line"], &first["content"]),
        (&json!(2), &json!("fail"))
    );
    let log = whole.ask(json!({ "get": "log", "id": "2" }));
    assert!(
        log["text"]
            .as_str()
            .unwrap()
            .starts_with("Blender was started")
    );
    assert_eq!(whole.left_over(), [""; 0]);
    // And the next one works
    assert_eq!(whole.do_it(script("x = 1"))["status"], "done");
}

#[test]
fn a_change_by_hand_during_a_job_is_not_lost() {
    let whole = Whole::new();
    whole.hold(true);
    let job = whole.ask(script("x = 1"));
    whole.until("it runs", || whole.left_over().len() == 1);
    assert!(
        whole
            .refused(json!({ "do": "undo", "id": "robot" }))
            .contains("being changed")
    );
    let new = whole.dir.join("projects/new");
    fs::write(&new, "by hand").unwrap();
    fs::rename(new, whole.dir.join("projects/robot.blend")).unwrap();
    whole.hold(false);
    let job = whole.end(&job);
    assert!(
        job["error"]
            .as_str()
            .unwrap()
            .contains("Someone else changed")
    );
    assert_eq!(whole.robot(), "by hand");
}

#[test]
fn a_render_uses_the_project_as_it_was() {
    let whole = Whole::new();
    whole.ask(json!({ "do": "pause", "on": true }));
    let job = whole.ask(render(1, 2));
    whole.do_it(script("x = 1"));
    whole.ask(json!({ "do": "pause", "on": false }));
    let job = whole.end(&job);
    assert_eq!(job["status"], "done", "{job}");
    assert_eq!(
        (&job["pictures"], &job["percent"]),
        (&json!(2), &json!(100.))
    );
    let folder = PathBuf::from(job["folder"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(folder.join("0002.png")).unwrap(),
        "robot\n"
    );
    let picture = |frame: i64, original: bool| {
        let request =
            json!({ "get": "picture", "id": job["id"], "frame": frame, "original": original });
        whole.by(&alex(), request)
    };
    assert_eq!(picture(1, false).unwrap()["data"], "c21hbGwgMQo=");
    assert_eq!(picture(1, true).unwrap()["data"], "cm9ib3QK");
    assert_eq!(picture(1, true).unwrap()["name"], "0001.png");
    assert!(picture(3, false).is_err());
    assert_eq!(whole.left_over(), [""; 0]);

    // A script could put a link in the place of a picture. It is not followed.
    fs::write(whole.dir.join("home/key"), "secret").unwrap();
    fs::remove_file(folder.join("0001.png")).unwrap();
    std::os::unix::fs::symlink(whole.dir.join("home/key"), folder.join("0001.png")).unwrap();
    assert!(picture(1, true).is_err());

    let gone = json!({ "do": "remove", "id": job["id"], "pictures": true });
    whole.ask(gone);
    assert!(!folder.exists());
    assert_eq!(
        fs::read_to_string(whole.dir.join("home/key")).unwrap(),
        "secret"
    );
}

#[test]
fn a_render_goes_on_after_a_restart() {
    let whole = Whole::new();
    whole.hold(true);
    let job = whole.ask(render(1, 4));
    let id = job["job"]["id"].as_u64().unwrap();
    whole.until("two pictures", || {
        whole.ask(json!({ "get": "wait", "id": id, "seconds": 0 }))["job"]["pictures"] == 2
    });
    // The old program is gone when a new one starts; here its jobs only have to stop
    let file = whole.studio.files.job(id);
    let saved = fs::read_to_string(&file).unwrap();
    whole.ask(json!({ "do": "cancel", "id": id }));
    whole.end(&job);
    whole.hold(false);
    fs::write(&file, saved).unwrap();
    fs::write(
        whole.dir.join(format!("projects/.job-{id}-robot.blend")),
        "kept\n",
    )
    .unwrap();
    let studio = open(&whole.dir);
    studio.start();
    let again = Whole {
        dir: whole.dir.clone(),
        studio,
    };
    let job = again.end(&json!({ "job": { "id": id } }));
    assert_eq!(job["status"], "done", "{job}");
    assert_eq!(job["frame_list"], json!([1, 2, 3, 4]));
    let picture = |n: i64| {
        let folder = Path::new(job["folder"].as_str().unwrap());
        fs::read_to_string(folder.join(format!("000{n}.png"))).unwrap()
    };
    assert_eq!(
        (picture(2).as_str(), picture(3).as_str()),
        ("robot\n", "kept\n")
    );
}

#[test]
fn a_change_that_was_cut_off_says_so() {
    let whole = Whole::not_started();
    let job = whole.ask(json!({ "do": "check" }));
    assert_eq!(job, json!({}));
    let mut job = crate::record::tests::job(crate::record::Kind::Script);
    job.id = 9;
    fs::create_dir_all(whole.dir.join("home/state/jobs")).unwrap();
    fs::write(whole.studio.files.job(9), json!(job).to_string()).unwrap();
    fs::write(whole.dir.join("projects/.job-9-robot.blend"), "half").unwrap();
    let after = Whole {
        dir: whole.dir.clone(),
        studio: open(&whole.dir),
    };
    let job = after.ask(json!({ "get": "job", "id": 9 }))["job"].clone();
    assert_eq!(job["status"], "failed");
    assert!(job["error"].as_str().unwrap().contains("restarted"));
    assert_eq!(after.left_over(), [""; 0]);
}

#[test]
fn the_queue_can_be_changed() {
    let whole = Whole::new();
    whole.ask(json!({ "do": "pause", "on": true }));
    let ids: Vec<u64> = (1..=3)
        .map(|n| whole.ask(render(n, n))["job"]["id"].as_u64().unwrap())
        .collect();
    whole.ask(json!({ "do": "first", "id": ids[2].to_string() }));
    whole.ask(json!({ "do": "cancel", "id": ids[0] }));
    let order: Vec<_> = whole.all()["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| job["id"].as_u64().unwrap())
        .collect();
    assert_eq!(order, [ids[2], ids[0], ids[1]]);
    let cancelled = whole.ask(json!({ "get": "job", "id": ids[0] }));
    assert_eq!(cancelled["job"]["error"], "Cancelled by alex.");
    let remove = |id: u64| json!({ "do": "remove", "id": id });
    assert!(whole.refused(remove(ids[1])).contains("not done yet"));
    whole.ask(remove(ids[0]));
    assert!(whole.refused(remove(ids[0])).contains("no job"));
    assert_eq!(whole.left_over().len(), 2);
    whole.ask(json!({ "do": "pause", "on": false }));
    whole.until("both are done", || {
        whole.all()["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|job| job["status"] == "done")
    });
    let again = whole.do_it(json!({ "do": "again", "id": ids[1] }));
    assert_eq!(
        (&again["status"], &again["frames"]),
        (&json!("done"), &json!([2, 2]))
    );
}

#[test]
fn running_work_is_cancelled_and_the_queue_goes_on() {
    let whole = Whole::new();
    whole.hold(true);
    let job = whole.ask(script("x = 1"));
    whole.until("it runs", || {
        whole.all()["jobs"][0]["status"] == "running" && whole.left_over().len() == 1
    });
    whole.ask(json!({ "do": "cancel", "id": job["job"]["id"] }));
    let job = whole.end(&job);
    assert_eq!(job["status"], "cancelled");
    assert_eq!(whole.robot(), "robot\n");
    whole.hold(false);
    assert_eq!(whole.do_it(script("x = 2"))["status"], "done");
}

#[test]
fn the_number_of_waiting_jobs_has_a_limit() {
    let whole = Whole::new();
    whole.ask(json!({ "do": "settings", "set": { "limits": { "waiting": 2 } } }));
    whole.ask(json!({ "do": "pause", "on": true }));
    whole.ask(render(1, 1));
    whole.ask(render(1, 1));
    assert!(
        whole
            .refused(render(1, 1))
            .contains("2 jobs are already waiting")
    );
    assert_eq!(whole.left_over().len(), 2);
}

#[test]
fn agents_ask_before_a_script_and_decide_nothing() {
    let whole = Whole::new();
    let ops = agent("Ops");
    let asked = whole.by(&ops, script("x = 1")).unwrap();
    assert_eq!(asked["job"]["status"], "asking");
    let id = &asked["job"]["id"];
    for request in [
        json!({ "do": "allow", "id": id }),
        json!({ "do": "decline", "id": id }),
        json!({ "do": "pause", "on": true }),
        json!({ "do": "remove", "id": id }),
        json!({ "do": "first", "id": id }),
        json!({ "do": "settings", "set": { "scripts": { "agents": "allow" } } }),
        json!({ "do": "command", "text": format!("allow {id}") }),
    ] {
        let error = whole.by(&ops, request.clone()).unwrap_err().error;
        assert!(error.starts_with("Only a person"), "{request}: {error}");
    }
    assert!(
        whole
            .by(&agent("Other"), json!({ "do": "cancel", "id": id }))
            .is_err()
    );
    whole.ask(json!({ "do": "allow", "id": id }));
    assert_eq!(whole.end(&asked)["status"], "done");
    assert!(
        whole
            .refused(json!({ "do": "allow", "id": id }))
            .contains("no longer")
    );

    // It undoes its own change, and not that of a person
    whole
        .by(&ops, json!({ "do": "undo", "id": "robot" }))
        .unwrap();
    whole.do_it(script("x = 2"));
    let undo = whole.by(&ops, json!({ "do": "undo", "id": "robot" }));
    assert!(undo.unwrap_err().error.contains("alex made this one"));

    let declined = whole.by(&ops, script("x = 3")).unwrap();
    whole.ask(json!({ "do": "decline", "id": declined["job"]["id"] }));
    assert_eq!(whole.end(&declined)["error"], "alex did not allow it.");
    whole.ask(json!({ "do": "settings", "set": { "scripts": { "agents": "off" } } }));
    assert!(
        whole
            .by(&ops, script("x"))
            .unwrap_err()
            .error
            .contains("may not run")
    );
    whole.ask(json!({ "do": "settings", "set": { "scripts": { "agents": "allow" } } }));
    assert_eq!(
        whole.by(&ops, script("x")).unwrap()["job"]["status"],
        "queued"
    );
    whole.ask(json!({ "do": "settings", "set": { "scripts": { "on": false } } }));
    assert!(whole.refused(script("x")).contains("switched off"));
}

#[test]
fn a_held_job_is_the_same_job_until_nobody_waits() {
    let whole = Whole::not_started();
    whole.studio.start();
    whole.until("Blender is tried out", || {
        whole.all()["ability"]["known"] == true
    });
    whole.ask(json!({ "do": "pause", "on": true }));
    let mut request = render(1, 1);
    request["key"] = json!("run-1");
    request["held"] = json!(true);
    let first = whole.ask(request.clone());
    assert_eq!(whole.ask(request.clone())["job"]["id"], first["job"]["id"]);
    whole.studio.let_go(Duration::from_secs(60));
    assert_eq!(whole.all()["jobs"][0]["status"], "queued");
    whole.studio.let_go(Duration::ZERO);
    let job = whole.end(&first);
    assert_eq!(job["status"], "cancelled");
    assert!(job["error"].as_str().unwrap().contains("nobody waited"));
    // Asking again after that starts anew
    assert_ne!(whole.ask(request)["job"]["id"], first["job"]["id"]);
}

#[test]
fn projects_are_made_and_seen_when_they_come() {
    let whole = Whole::new();
    let new = |name: &str| json!({ "do": "new", "id": name });
    let job = whole.do_it(new("film/shot 1"));
    assert_eq!(job["status"], "done", "{job}");
    let made = whole.dir.join("projects/film/shot 1.blend");
    assert_eq!(fs::read_to_string(made).unwrap(), "changed\n");
    assert!(whole.refused(new("robot")).contains("already is"));
    assert!(whole.refused(new("../x")).contains("cannot be the name"));
    fs::write(whole.dir.join("projects/zebra.blend"), "").unwrap();
    whole.studio.look();
    let all = whole.all();
    let names: Vec<_> = all["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["name"])
        .collect();
    assert_eq!(names, ["film/shot 1", "robot", "zebra"]);
    assert!(
        whole
            .refused(json!({ "get": "scene", "id": "no" }))
            .contains("no project")
    );
}

#[test]
fn without_blender_the_page_still_says_what_is_missing() {
    let whole = Whole::new();
    fs::remove_dir_all(whole.dir.join("opt")).unwrap();
    whole.ask(json!({ "do": "check" }));
    let all = whole.all();
    assert_eq!(all["ability"]["problem"], "Blender is not on this server.");
    assert_eq!(all["projects"][0]["name"], "robot");
    assert!(whole.refused(render(1, 1)).contains("not on this server"));
    let tile = whole.ask(json!({ "tile": "queue", "settings": {} }));
    assert_eq!(tile["status"], "failed");
    assert!(
        whole
            .refused(json!({ "get": "scene", "id": "robot" }))
            .contains("not on this")
    );
}

#[test]
fn a_missing_library_is_named() {
    let whole = Whole::new();
    fs::write(whole.dir.join("projects/.home/no-library"), "").unwrap();
    whole.ask(json!({ "do": "check" }));
    whole.until("it is tried again", || {
        whole.all()["ability"]["known"] == true
    });
    let problem = whole.all()["ability"]["problem"].to_string();
    assert!(problem.contains("needs libX11.so.6"), "{problem}");
    assert!(whole.refused(script("x")).contains("libX11"));
}

#[test]
fn a_mistake_in_the_settings_keeps_them_and_is_named() {
    let whole = Whole::new();
    let file = whole.dir.join("home/blender.yaml");
    fs::write(&file, "undo: 5\nscripts: {agents: off}\n").unwrap();
    whole.studio.look();
    fs::write(&file, "undo: many\n").unwrap();
    whole.studio.look();
    let settings = whole.all()["settings"].clone();
    assert_eq!(settings["settings"]["undo"], 5);
    assert_eq!(settings["settings"]["scripts"]["agents"], "off");
    assert!(
        settings["problem"].as_str().unwrap().contains("ine 1"),
        "{settings}"
    );
    let text =
        |before: &str, text: &str| json!({ "do": "settings", "text": text, "before": before });
    assert!(
        whole
            .refused(text("other", "undo: 1"))
            .contains("in the meantime")
    );
    assert!(whole.by(&alex(), text("undo: many\n", "undo: 0")).is_err());
    let answer = whole.ask(text("undo: many\n", "undo: 7"));
    assert_eq!(
        (&answer["settings"]["undo"], &answer["problem"]),
        (&json!(7), &Value::Null)
    );
}

#[test]
fn commands_do_what_the_page_can() {
    let whole = Whole::new();
    let say = |text: &str| whole.by(&agent("Ops"), json!({ "do": "command", "text": text }));
    assert!(say("help").unwrap()["commands"].as_array().unwrap().len() > 20);
    assert_eq!(say("state").unwrap()["projects"], json!(["robot"]));
    assert_eq!(say("objects robot").unwrap()["objects"][0]["name"], "Cube");
    let cube = say("get robot Cube").unwrap();
    assert_eq!(cube["object"]["about_material"]["glow"], 0);
    let job = whole.end(&say("set robot Cube location=1,0,2 color=#ff0000").unwrap());
    assert_eq!(job["content"][0]["color"], json!([1., 0., 0.]));
    assert_eq!(job["content"][0]["object"], "Cube");
    assert_eq!(job["by"]["name"], "Ops");
    let job = whole.end(&say("add robot cube name=\"Big one\"").unwrap());
    assert_eq!(job["words"], "Add cube");
    let job = whole.end(&say("render robot frames=2 samples=8 size=64x64").unwrap());
    assert_eq!(
        (&job["frames"], &job["status"]),
        (&json!([2, 2]), &json!("done"))
    );
    assert_eq!(job["options"], json!({ "samples": 8, "size": [64, 64] }));
    let script = say("script robot\nimport bpy\nprint(1)").unwrap();
    assert_eq!(script["job"]["words"], "Script, 2 lines");
    for (text, words) in [
        ("dance", "no command"),
        ("render", "which project"),
        ("get robot Nope", "no object"),
        ("render robot extra", "too many"),
        ("undo robot frames=1", "no settings"),
        ("render robot samples=0", "samples"),
        ("render nope", "no project"),
    ] {
        let error = say(text).unwrap_err().error;
        assert!(error.contains(words), "{text}: {error}");
    }
}

#[test]
fn a_tile_shows_what_goes_on() {
    let whole = Whole::new();
    let tile = || whole.ask(json!({ "tile": "queue", "settings": {} }));
    assert_eq!(tile()["text"], "Nothing to render");
    whole.hold(true);
    let job = whole.ask(render(1, 4));
    whole.until("half is done", || tile()["progress"] == 50.);
    let now = tile();
    assert_eq!(
        (&now["title"], &now["status"]),
        (&json!("robot"), &json!("running"))
    );
    assert_eq!(now["tasks"][0]["title"], "robot: Render frames 1 to 4");
    whole.hold(false);
    whole.end(&job);
    assert_eq!(tile()["tasks"][0]["status"], "done");
    whole.ask(json!({ "do": "pause", "on": true }));
    assert_eq!(tile()["text"], "Renders are paused");
}

#[test]
fn news_goes_to_the_page() {
    let whole = Whole::new();
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let before = whole.studio.events.wait(0, Duration::ZERO);
    let since = before.last().map_or(0, |event| event.seq);
    whole.do_it(script("x = 1"));
    whole.until("all news came", || {
        let new = whole.studio.events.wait(since, Duration::from_millis(10));
        let mut seen = seen.lock().unwrap();
        *seen = new.into_iter().map(|event| event.kind).collect();
        ["job", "log", "scene", "projects"]
            .iter()
            .all(|kind| seen.iter().any(|s| s == kind))
    });
}

#[test]
fn a_tile_says_who_waits_and_what_is_wrong() {
    let whole = Whole::new();
    let tile = || whole.ask(json!({ "tile": "queue", "settings": {} }));
    whole.hold(true);
    let job = whole.ask(render(1, 4));
    whole.until("half is done", || tile()["progress"] == 50.);
    whole.by(&agent("Ops"), render(7, 7)).unwrap();
    let now = tile();
    assert_eq!(now["tasks"][0]["text"], "50%");
    assert_eq!(now["tasks"][1]["status"], "queued");
    assert_eq!(now["tasks"][1]["text"], "");
    assert_eq!(now["open"], job["job"]["id"].to_string());
    assert!(now["text"].is_null(), "the tasks say it: {now}");
    whole.hold(false);
}

#[test]
fn of_a_long_log_the_end_comes_first() {
    let whole = Whole::new();
    let job = whole.do_it(script("x = 1"));
    let id = &job["id"];
    let file = whole.studio.files.log(id.as_u64().unwrap());
    let read = |from: u64| whole.ask(json!({ "get": "log", "id": id, "from": from }));
    let most = 256 * 1024;

    fs::write(&file, "a".repeat(most)).unwrap();
    assert_eq!(read(0)["from"], 0, "all of it fits");
    fs::write(&file, format!("{}b", "a".repeat(most))).unwrap();
    let end = read(0);
    assert_eq!((&end["from"], &end["next"]), (&json!(1), &json!(most + 1)));
    assert!(end["text"].as_str().unwrap().ends_with("ab"));
    let rest = read(most as u64);
    assert_eq!(
        (&rest["text"], &rest["next"]),
        (&json!("b"), &json!(most + 1))
    );
    fs::remove_file(&file).unwrap();
    assert_eq!(read(0)["text"], "");
}

#[test]
fn every_short_command_does_its_work() {
    let whole = Whole::new();
    let say = |text: &str| {
        let done = whole.ask(json!({ "do": "command", "text": text }));
        match done["job"]["id"].is_u64() {
            true => whole.end(&done),
            false => done,
        }
    };
    assert_eq!(
        whole.ask(json!({ "get": "help" })),
        whole.ask(json!({ "do": "command", "text": "help" }))
    );
    for (text, change) in [
        ("delete robot Cube", "delete"),
        ("duplicate robot Cube", "duplicate"),
        ("use-camera robot Cube", "use-camera"),
        ("frames robot start=2 end=9", "frames"),
    ] {
        let job = say(text);
        assert_eq!(job["status"], "done", "{text}: {job}");
        assert!(
            job["content"].to_string().contains(change),
            "{text}: {job:#}"
        );
    }
    let made = say("new second");
    assert_eq!(
        (&made["status"], &made["project"]),
        (&json!("done"), &json!("second"))
    );
    let id = &made["id"];
    assert_eq!(say(&format!("job {id}"))["id"], *id);
    assert!(say(&format!("log {id}"))["text"].is_string());
    let before = whole.robot();
    say("undo robot");
    assert_ne!(whole.robot(), before);
    say("redo robot");
    assert_eq!(whole.robot(), before);
}

#[test]
fn an_agent_without_a_name_is_still_an_agent() {
    use plugin_kit::Program;
    let whole = Whole::new();
    let door = crate::api::ForAgents(whole.studio.clone());
    // The socket is for agents, so it does not help to say one is a person
    let ask = |name: &str| {
        let mut caller = alex();
        caller.by.name = name.into();
        door.answer(&caller, script("x = 1")).unwrap()["job"].clone()
    };
    let job = ask("Robot\n7");
    assert_eq!(job["status"], "asking");
    assert_eq!(job["by"]["name"], "Robot7");
    assert_eq!(ask(" ")["by"]["name"], "An agent");
}

#[test]
fn a_job_that_takes_too_much_is_stopped() {
    let dir = temp_dir();
    let program = dir.join("blender");
    fs::write(&program, "#!/bin/sh\nexec sleep 30\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let end = |name: &str, seconds: u64, memory: u64| {
        let spare = dir.join(name);
        fs::create_dir(&spare).unwrap();
        let (mut here, there) = UnixStream::pair().unwrap();
        let order = runner::Order {
            blender: program.clone(),
            seconds,
            memory,
            ..Default::default()
        };
        writeln!(here, "{}", serde_json::to_string(&order).unwrap()).unwrap();
        let started = Instant::now();
        runner::perform(there, &dir, &spare).unwrap();
        assert!(started.elapsed() < Duration::from_secs(15), "it went on");
        let mut said = BufReader::new(here).lines().map(Result::unwrap);
        said.find(|line| line.starts_with("{\"end\"")).unwrap()
    };
    let long = end("long", 1, u64::MAX);
    assert!(long.contains("time limit of 1 min"), "{long}");
    let large = end("large", 60, 1024);
    assert!(large.contains("more than 0 GB of memory"), "{large}");
}

#[test]
fn the_queue_is_remembered_and_numbers_are_not_used_twice() {
    let whole = Whole::new();
    let first = whole.do_it(script("x = 1"));
    let same = whole.do_it(json!({ "do": "again", "id": first["id"] }));
    assert_eq!(
        (&same["content"], &same["status"]),
        (&json!("x = 1"), &json!("done"))
    );
    let last = same["id"].as_u64().unwrap();
    whole.ask(json!({ "do": "pause", "on": true }));
    whole.ask(json!({ "do": "remove", "id": last }));
    let after = Whole {
        dir: whole.dir.clone(),
        studio: open(&whole.dir),
    };
    after.studio.start();
    assert_eq!(after.all()["paused"], true);
    after.until("Blender is tried out", || {
        after.all()["ability"]["known"] == true
    });
    let next = after.do_it(script("x = 2"))["id"].as_u64().unwrap();
    assert!(next > last, "{next} came after {last}");
}

#[test]
fn old_jobs_leave_the_list_and_pictures_only_when_asked() {
    use crate::{record, settings::KEPT_JOBS};
    let whole = Whole::not_started();
    for id in 1..=KEPT_JOBS as u64 + 1 {
        let mut job = record::tests::job(record::Kind::Script);
        (job.id, job.status) = (id, record::Status::Done);
        fs::create_dir_all(whole.dir.join("home/state/jobs")).unwrap();
        fs::write(whole.studio.files.job(id), json!(job).to_string()).unwrap();
        fs::write(whole.studio.files.log(id), "words").unwrap();
    }
    let whole = Whole {
        dir: whole.dir.clone(),
        studio: open(&whole.dir),
    };
    whole.studio.start();
    whole.until("Blender is tried out", || {
        whole.all()["ability"]["known"] == true
    });
    let done = whole.do_it(render(1, 1));
    whole.until("the oldest are gone", || {
        whole.all()["jobs"].as_array().unwrap().len() == KEPT_JOBS
    });
    let files = &whole.studio.files;
    assert!(!files.job(1).exists() && !files.log(1).exists());
    assert!(files.job(KEPT_JOBS as u64).exists());

    let folder = PathBuf::from(done["folder"].as_str().unwrap());
    assert!(folder.join("0001.png").exists());
    let other = whole.do_it(render(2, 2));
    whole.ask(json!({ "do": "remove", "id": done["id"], "pictures": true }));
    assert!(!folder.exists());
    whole.ask(json!({ "do": "remove", "id": other["id"] }));
    assert!(Path::new(other["folder"].as_str().unwrap()).exists());
}

#[test]
fn a_graphics_driver_that_crashes_blender_is_left_out() {
    let whole = Whole::not_started();
    fs::write(whole.dir.join("projects/.home/bad-driver"), "").unwrap();
    whole.studio.start();
    whole.until("Blender is tried out", || {
        whole.all()["ability"]["known"] == true
    });
    let ability = &whole.all()["ability"];
    assert_eq!(ability["problem"], Value::Null, "{ability}");
    assert_eq!(ability["devices"].as_array().unwrap().len(), 1);
    assert_eq!(whole.do_it(render(1, 1))["status"], "done");
}

#[test]
fn a_picture_with_a_path_for_a_name_is_not_believed() {
    let whole = Whole::new();
    fs::write(whole.dir.join("projects/.home/liar"), "").unwrap();
    fs::write(whole.dir.join("secret.png"), "secret").unwrap();
    let job = whole.do_it(render(1, 2));
    assert_eq!(job["status"], "done", "{job}");
    assert_eq!(job["frame_list"], json!([1, 2]), "each once, and no other");
    let picture =
        |frame: i64| json!({ "get": "picture", "id": job["id"], "frame": frame, "original": true });
    assert_eq!(whole.ask(picture(1))["name"], "0001.png");
    whole.refused(picture(9));
}
