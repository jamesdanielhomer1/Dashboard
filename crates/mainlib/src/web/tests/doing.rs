//! Doing things to the server: buttons, requests of agents, their keys and commands. The
//! person's own process, the root helper and Docker are stand-ins.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use super::*;
use crate::{
    actions::OPS,
    agents::Agent,
    sources::{Reading, Source},
};

/// Containers `films` and `locked`, which needs a password, and the service `web`.
struct Things(&'static str);

impl Source for Things {
    fn name(&self) -> &'static str {
        self.0
    }
    fn metrics(&self) -> &'static [&'static str] {
        &[]
    }
    fn read(&mut self) -> Result<Reading, String> {
        let one = |name: &str| json!({ "name": name, "state": "running", "boot": "enabled" });
        let details = match self.0 {
            "containers" => json!([one("films"), one("locked"), one("slow")]),
            "processes" => json!([
                { "name": "backup:4821", "pid": 4821, "started": "77", "uid": 7 },
                { "name": "mainlib:12", "pid": 12, "started": "3", "uid": 9 },
            ]),
            "pools" => json!([
                { "name": "my tank", "state": "healthy", "can": ["scrub"] },
                { "name": "busy", "state": "healthy", "can": ["pause", "cancel"] },
            ]),
            "vms" => json!([
                { "name": "Windows 11", "state": "running" },
                { "name": "old", "state": "shut off" },
            ]),
            "drives" => json!([{ "name": "sda", "state": "healthy", "can": ["short", "sleep"] }]),
            _ => {
                json!({ "services": [one("web")], "timers": [{ "name": "tidy", "starts": "clean" }] })
            }
        };
        Ok(Reading::Ready {
            values: vec![],
            details,
        })
    }
}

struct Doing {
    site: Site,
    /// How often something really ran.
    ran: Arc<AtomicUsize>,
    asked: Arc<Mutex<Vec<Value>>>,
}

const KEY: &str = "mainlib_scout";

impl Doing {
    /// `agent` is the agent that has the key.
    async fn new(agent: Value) -> Self {
        let mut site = Site::without_helper();
        let app = Arc::get_mut(&mut site.app).unwrap();
        app.hub = Hub::start(vec![
            Box::new(Things("containers")),
            Box::new(Things("services")),
            Box::new(Things("processes")),
            Box::new(Things("pools")),
            Box::new(Things("drives")),
            Box::new(Things("vms")),
        ]);
        while app.hub.states(now())["services"].details.is_null()
            || app.hub.states(now())["processes"].details.is_null()
            || app.hub.states(now())["pools"].details.is_null()
            || app.hub.states(now())["drives"].details.is_null()
            || app.hub.states(now())["vms"].details.is_null()
            || app.hub.states(now())["containers"].details.is_null()
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let helper = UnixListener::bind(site.dir.join("helper.sock")).unwrap();
        answer_all(helper, move |request| {
            if request["request"] == "agent_in" && request["key"] == KEY {
                json!({ "answer": "agent_in", "agent": agent, "uid": 7 })
            } else if request["password"] == "right" {
                let uid = if request["user"] == "sam" { 8 } else { 7 };
                json!({ "answer": "signed_in", "user": request["user"], "uid": uid })
            } else {
                json!({ "answer": "refused", "reason": "no" })
            }
        });
        let ran = Arc::new(AtomicUsize::new(0));
        let asked = Arc::<Mutex<Vec<Value>>>::default();
        for uid in [7, 8] {
            let act = UnixListener::bind(site.dir.join(format!("{uid}-act.sock"))).unwrap();
            let (ran, asked) = (ran.clone(), asked.clone());
            answer_all(act, move |request| {
                if request["request"] == "rights" {
                    let no_sudo = (uid == 8).then_some("you may not use sudo on this server");
                    return json!({ "answer": "rights", "root": false, "docker": uid == 7, "no_sudo": no_sudo, "sudo_is_sure": uid == 7 });
                }
                asked.lock().unwrap().push(request.clone());
                if request["request"] == "plugin" {
                    let mark = if ran.load(SeqCst) == 0 { "aa1" } else { "bb2" };
                    let manifest = json!({ "id": "notes", "name": "Notes", "about": "Keeps notes",
                        "version": "1", "api": 1, "permissions": ["tiles", "notify"] });
                    return if request["folder"] == "/notes" {
                        json!({ "answer": "plugin", "folder": "/notes", "manifest": manifest, "mark": mark })
                    } else {
                        json!({ "answer": "failed", "error": "no such file" })
                    };
                }
                if request["request"] == "script" {
                    ran.fetch_add(1, SeqCst);
                    let text = match request["script"].as_str() {
                        Some("too much") => "x".repeat(defaults::MAX_LIVE_UPDATE + 1),
                        _ => "Up=3\n".into(),
                    };
                    return json!({ "answer": "ran", "code": 0, "text": text, "errors": "" });
                }
                if request["target"] == "locked" && request["password"] != "right" {
                    let answer = if request["password"].is_null() {
                        "needs_password"
                    } else {
                        "wrong_password"
                    };
                    return json!({ "answer": answer });
                }
                if uid == 8 {
                    return json!({ "answer": "failed", "error": "permission denied" });
                }
                ran.fetch_add(1, SeqCst);
                // This one is `sudo` that remembers the password, and did not look at a new one.
                let right = request["target"] == "locked";
                json!({ "answer": "done", "password_was_right": right })
            });
        }
        Self { site, ran, asked }
    }

    fn ran(&self) -> usize {
        self.ran.load(SeqCst)
    }

    async fn post(&self, cookie: &str, path: &str, body: Value) -> (u16, Value) {
        let request = request("POST", path, cookie, &body.to_string());
        let (parts, answer) = self.site.send(request).await;
        (parts.status.as_u16(), answer)
    }

    /// A command of the agent.
    async fn says(&self, text: &str) -> (u16, Value) {
        let body = json!({ "text": text }).to_string();
        let mut request = request("POST", "/api/commands", "", &body);
        request.headers_mut().remove(header::ORIGIN);
        let bearer = format!("Bearer {KEY}");
        let request = with_header(request, header::AUTHORIZATION, &bearer);
        let (parts, answer) = self.site.send(request).await;
        (parts.status.as_u16(), answer)
    }

    async fn log(&self) -> String {
        let lines = self.site.app.store.log_for("root", 100).await.unwrap();
        json!(lines).to_string()
    }
}

fn answer_all(listener: UnixListener, answer: impl Fn(&Value) -> Value + Send + Sync + 'static) {
    let answer = Arc::new(answer);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let answer = answer.clone();
            tokio::spawn(async move {
                let mut line = String::new();
                let mut reader = BufReader::new(&mut stream);
                reader.read_line(&mut line).await.unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                if request["target"] == "slow" {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                let text = answer(&request).to_string();
                let _ = stream.write_all(text.as_bytes()).await;
            });
        }
    });
}

fn agent(rights: &str, may: &[&str]) -> Value {
    json!({ "name": "scout", "user": "alex", "rights": rights, "may": may })
}

fn restart(id: &str, target: &str) -> Value {
    json!({ "id": id, "op": "container.restart", "target": target, "confirm": true })
}

#[tokio::test]
async fn two_clicks_run_one_restart() {
    let doing = Doing::new(agent("ask", &[])).await;
    let cookie = doing.site.cookie("alex").await;
    // Two buttons at the same moment, each with an id of its own.
    let (one, two) = tokio::join!(
        doing.post(&cookie, "/api/actions", restart("first-click", "slow")),
        doing.post(&cookie, "/api/actions", restart("second-click", "slow")),
    );
    let mut status = [one.0, two.0];
    status.sort();
    assert_eq!(status, [200, 409], "{one:?} {two:?}");
    let refused = if one.0 == 409 { one.1 } else { two.1 };
    assert_eq!(refused["error"], "slow is just being restarted.");
    // The same request sent again, as after a lost connection, gives the same answer.
    let (_, again) = doing
        .post(&cookie, "/api/actions", restart("click-again", "films"))
        .await;
    assert_eq!(again["text"], "films is running.");
    assert_eq!(again["state"], "running");
    let repeat = doing
        .post(&cookie, "/api/actions", restart("click-again", "films"))
        .await;
    assert_eq!(repeat, (200, again));
    assert_eq!(doing.ran(), 2);
    // An id is for one thing only, and is not guessed by accident.
    let (status, _) = doing
        .post(&cookie, "/api/actions", restart("click-again", "slow"))
        .await;
    assert_eq!(status, 409);
    let short = doing
        .post(&cookie, "/api/actions", restart("short", "slow"))
        .await;
    assert_eq!(short.0, 400);
    assert_eq!(doing.ran(), 2);
    let log = doing.log().await;
    assert_eq!(log.matches("container.restart").count(), 2, "{log}");
    assert!(log.contains("ok, now running"), "{log}");
}

#[tokio::test]
async fn what_makes_no_sense_or_was_not_confirmed_does_not_run() {
    let doing = Doing::new(agent("ask", &[])).await;
    let cookie = doing.site.cookie("alex").await;
    for (op, target, status, words) in [
        ("container.restart", "films", 409, "stops for a moment"),
        ("container.start", "films", 409, "It is running."),
        ("container.stop", "gone", 404, "There is no container"),
        ("container.stop", "", 400, "Say which container"),
        ("server.reboot", "now", 400, "takes no name"),
        ("server.explode", "", 404, "There is no such action"),
    ] {
        let wanted = json!({ "id": "not-confirmed", "op": op, "target": target });
        let (got, answer) = doing.post(&cookie, "/api/actions", wanted).await;
        assert_eq!(got, status, "{op} {answer}");
        assert!(
            answer["error"].as_str().unwrap().contains(words),
            "{answer}"
        );
        if op == "container.restart" {
            assert_eq!(answer["needs"], "confirm");
        }
    }
    assert_eq!(doing.ran(), 0);
    // A timer runs what it starts.
    let timer = json!({ "id": "run-the-timer", "op": "timer.run", "target": "tidy" });
    let (_, answer) = doing.post(&cookie, "/api/actions", timer).await;
    assert_eq!(answer["text"], "tidy was started.");
    assert_eq!(doing.asked.lock().unwrap()[0]["target"], "clean");
}

#[tokio::test]
async fn a_process_is_ended_by_its_number_and_start() {
    let doing = Doing::new(agent("ask", &[])).await;
    let cookie = doing.site.cookie("alex").await;
    let ready = async |name: &str| {
        let path = format!("/api/actions?of=process:{name}");
        let (_, answer) = doing.site.send(request("GET", &path, &cookie, "")).await;
        (
            answer["actions"][0]["ready"].clone(),
            answer["actions"][0]["why"].clone(),
        )
    };
    // Their own, someone else's, and one that is no longer there
    assert_eq!(ready("backup:4821").await.0, "yes");
    assert_eq!(ready("mainlib:12").await.0, "later");
    assert_eq!(ready("backup:4822").await.0, "later");
    let kill = |id: &str, target: &str, confirm: bool| json!({ "id": id, "op": "process.kill", "target": target, "confirm": confirm });
    let (status, answer) = doing
        .post(
            &cookie,
            "/api/actions",
            kill("not-sure-yet", "backup:4821", false),
        )
        .await;
    assert_eq!((status, &answer["needs"]), (409, &json!("confirm")));
    let (_, answer) = doing
        .post(
            &cookie,
            "/api/actions",
            kill("quite-sure", "backup:4821", true),
        )
        .await;
    assert_eq!(answer["text"], "backup:4821 was ended.");
    assert_eq!(doing.asked.lock().unwrap()[0]["target"], "4821:77");
    // Another process can have the number by now
    let (status, _) = doing
        .post(
            &cookie,
            "/api/actions",
            kill("other-name", "films:4821", true),
        )
        .await;
    assert_eq!(status, 404);
    assert_eq!(doing.ran(), 1);
}

#[tokio::test]
async fn without_the_log_nothing_runs() {
    let doing = Doing::new(agent("ask", &[])).await;
    let cookie = doing.site.cookie("alex").await;
    // A folder in its place, and nothing that was open before.
    let broken = temp_dir().join("missing");
    let mut site = doing.site;
    Arc::get_mut(&mut site.app).unwrap().store = Store::new(&broken);
    let doing = Doing { site, ..doing };
    let (status, answer) = doing
        .post(&cookie, "/api/actions", restart("no-log-at-all", "films"))
        .await;
    assert_eq!(status, 503, "{answer}");
    assert_eq!(doing.ran(), 0);
}

#[tokio::test]
async fn a_password_goes_on_with_the_same_click() {
    let doing = Doing::new(agent("ask", &[])).await;
    let cookie = doing.site.cookie("alex").await;
    let mut wanted = restart("with-password", "locked");
    let (status, answer) = doing.post(&cookie, "/api/actions", wanted.clone()).await;
    assert_eq!((status, &answer["needs"]), (403, &json!("password")));
    wanted["password"] = "wrong".into();
    let (status, answer) = doing.post(&cookie, "/api/actions", wanted.clone()).await;
    assert_eq!((status, &answer["error"]), (403, &json!("Wrong password.")));
    wanted["password"] = "right".into();
    let (status, answer) = doing.post(&cookie, "/api/actions", wanted.clone()).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(doing.ran(), 1);
    let log = doing.log().await;
    assert_eq!(log.matches("container.restart").count(), 1, "one line only");
    assert!(!log.contains("right"), "{log}");
}

#[tokio::test]
async fn passwords_for_sudo_cannot_be_guessed() {
    let doing = Doing::new(agent("ask", &[])).await;
    let cookie = doing.site.cookie("alex").await;
    let mut last = 0;
    for i in 0..8 {
        let mut wanted = restart(&format!("guess-number-{i}"), "locked");
        wanted["password"] = format!("guess {i}").into();
        last = doing.post(&cookie, "/api/actions", wanted).await.0;
    }
    assert_eq!(last, 429);
    let mut wanted = restart("the-right-one", "locked");
    wanted["password"] = "right".into();
    assert_eq!(doing.post(&cookie, "/api/actions", wanted).await.0, 429);
    assert_eq!(doing.ran(), 0);
}

#[tokio::test]
async fn a_password_that_nobody_checked_says_nothing() {
    let doing = Doing::new(agent("ask", &[])).await;
    let cookie = doing.site.cookie("alex").await;
    let post = async |target: &str, password: &str, i: usize| {
        let mut wanted = restart(&format!("{target}-{password}-{i}"), target);
        wanted["password"] = password.into();
        doing.post(&cookie, "/api/actions", wanted).await.0
    };
    // It neither counts as a wrong one nor wipes out the wrong ones from before.
    let mut wrong = 0;
    for i in 0..20 {
        if post("films", "whatever", i).await == 429 || post("locked", "wrong", i).await == 429 {
            break;
        }
        wrong += 1;
    }
    assert!((1..10).contains(&wrong), "{wrong} guesses");

    let doing = Doing::new(agent("ask", &[])).await;
    let cookie = doing.site.cookie("alex").await;
    for i in 0..20 {
        let mut wanted = restart(&format!("unchecked-{i}"), "films");
        wanted["password"] = "whatever".into();
        assert_eq!(doing.post(&cookie, "/api/actions", wanted).await.0, 200);
    }
}

#[tokio::test]
async fn an_action_goes_on_when_the_page_is_left() {
    let doing = Doing::new(agent("ask", &[])).await;
    let cookie = doing.site.cookie("alex").await;
    // The page goes away at every moment there is.
    for i in 0..30 {
        let wanted = restart(&format!("left-early-{i}"), "films");
        let sent = doing.post(&cookie, "/api/actions", wanted);
        let _ = tokio::time::timeout(Duration::from_micros(100 * i), sent).await;
    }
    let done = async {
        loop {
            let wanted = restart(&format!("last-one-{}", now()), "films");
            if doing.post(&cookie, "/api/actions", wanted).await.0 == 200 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let done = tokio::time::timeout(Duration::from_secs(10), done).await;
    assert!(done.is_ok(), "it stayed busy for ever");
}

#[tokio::test]
async fn a_person_without_rights_is_refused_by_the_server() {
    let doing = Doing::new(agent("ask", &[])).await;
    let cookie = doing.site.cookie("sam").await;
    let path = "/api/actions?of=container:films";
    let (_, offers) = doing.site.send(request("GET", path, &cookie, "")).await;
    let ready = |offers: &Value| -> Vec<(String, String)> {
        let text = |one: &Value| one.as_str().unwrap_or_default().to_string();
        let offers = offers["actions"].as_array().unwrap().iter();
        offers
            .map(|one| (text(&one["op"]), text(&one["ready"])))
            .collect()
    };
    assert!(ready(&offers).contains(&("container.stop".into(), "no".into())));
    assert!(ready(&offers).contains(&("container.start".into(), "later".into())));
    // A hand-made request gets no further than the person's own rights.
    let (status, answer) = doing
        .post(&cookie, "/api/actions", restart("by-hand-made", "films"))
        .await;
    assert_eq!(status, 422);
    assert_eq!(answer["hint"], "permission denied");
    assert_eq!(doing.ran(), 0);

    let alex = doing.site.cookie("alex").await;
    let (_, offers) = doing.site.send(request("GET", path, &alex, "")).await;
    assert!(ready(&offers).contains(&("container.stop".into(), "yes".into())));
    let path = "/api/actions?of=service:web";
    let (_, offers) = doing.site.send(request("GET", path, &alex, "")).await;
    assert!(ready(&offers).contains(&("service.stop".into(), "sudo".into())));
    for path in ["/api/actions?of=what", "/api/actions?of=filesystem:tank"] {
        assert!(
            doing
                .site
                .status("GET", path, &alex)
                .await
                .is_client_error()
        );
    }
}

#[tokio::test]
async fn an_agents_request_does_nothing_until_a_person_allows_it() {
    let doing = Doing::new(agent("ask", &["container.restart"])).await;
    let (status, answer) = doing.says("do container.restart films").await;
    assert_eq!((status, &answer["field"]), (400, &json!("why")));
    let text = "do container.restart films why=\"it leaks\" confirm=yes";
    let (status, answer) = doing.says(text).await;
    assert_eq!(status, 200, "{answer}");
    let id = answer["request"]["id"].as_str().unwrap().to_string();
    assert_eq!(answer["request"]["state"], "waiting");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(doing.ran(), 0);

    // A key cannot allow it, and neither can someone else.
    let path = format!("/api/requests/{id}");
    let allow = json!({ "allow": true });
    let bearer = format!("Bearer {KEY}");
    let with_key = with_header(
        request("POST", &path, "", &allow.to_string()),
        header::AUTHORIZATION,
        &bearer,
    );
    assert_eq!(
        doing.site.send(with_key).await.0.status,
        StatusCode::UNAUTHORIZED
    );
    let sam = doing.site.cookie("sam").await;
    assert_eq!(doing.post(&sam, &path, allow.clone()).await.0, 404);
    assert_eq!(doing.ran(), 0);

    let alex = doing.site.cookie("alex").await;
    let (status, answer) = doing.post(&alex, &path, allow.clone()).await;
    assert_eq!(
        (status, &answer["text"]),
        (200, &json!("films is running."))
    );
    assert_eq!(doing.ran(), 1);
    let (_, answer) = doing.says(&format!("request {id}")).await;
    assert_eq!(answer["request"]["state"], "done");
    assert_eq!(answer["request"]["result"], "films is running.");
    assert_eq!(doing.post(&alex, &path, allow).await.0, 409, "only once");
    assert_eq!(doing.ran(), 1);
    let log = doing.log().await;
    assert!(log.contains("agent scout, allowed"), "{log}");
}

#[tokio::test]
async fn a_person_can_decline_and_an_agent_can_take_it_back() {
    let doing = Doing::new(agent("ask", &[])).await;
    let alex = doing.site.cookie("alex").await;
    let (_, answer) = doing.says("do container.stop films why=x").await;
    let id = answer["request"]["id"].as_str().unwrap().to_string();
    let decline = json!({ "allow": false });
    let path = format!("/api/requests/{id}");
    assert_eq!(doing.post(&alex, &path, decline).await.0, 200);
    let (_, answer) = doing.says("requests").await;
    assert_eq!(answer["requests"][0]["state"], "declined");

    let (_, answer) = doing.says("do server.shutdown why=x").await;
    let id = answer["request"]["id"].as_str().unwrap().to_string();
    let (status, _) = doing.says(&format!("cancel {id}")).await;
    assert_eq!(status, 200);
    let path = format!("/api/requests/{id}");
    let allow = json!({ "allow": true });
    assert_eq!(doing.post(&alex, &path, allow).await.0, 409);
    assert_eq!(doing.ran(), 0);
}

#[tokio::test]
async fn a_request_that_needs_a_password_waits_for_it() {
    let doing = Doing::new(agent("change", &["container.restart"])).await;
    let alex = doing.site.cookie("alex").await;
    // It may do this alone, but the password can only come from a person.
    let (_, answer) = doing.says("do container.restart locked why=x").await;
    let id = answer["request"]["id"].as_str().unwrap().to_string();
    assert_eq!(doing.asked.lock().unwrap()[0]["alone"], true);
    let path = format!("/api/requests/{id}");
    let (status, answer) = doing.post(&alex, &path, json!({ "allow": true })).await;
    assert_eq!((status, &answer["needs"]), (403, &json!("password")));
    let allow = json!({ "allow": true, "password": "right" });
    let (status, answer) = doing.post(&alex, &path, allow).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(doing.ran(), 1);
    assert_eq!(
        doing.asked.lock().unwrap().last().unwrap()["alone"],
        false,
        "a person allowed it"
    );
}

#[tokio::test]
async fn a_request_waits_on_while_something_is_in_the_way() {
    let doing = Doing::new(agent("ask", &[])).await;
    let alex = doing.site.cookie("alex").await;
    let (_, answer) = doing.says("do container.stop slow why=x").await;
    let id = answer["request"]["id"].as_str().unwrap().to_string();
    let path = format!("/api/requests/{id}");
    let allow = json!({ "allow": true });
    // A person restarts the same container just now, so this cannot run yet.
    let busy = doing.post(&alex, "/api/actions", restart("in-the-way", "slow"));
    let early = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        doing.post(&alex, &path, allow.clone()).await
    };
    let (busy, early) = tokio::join!(busy, early);
    assert_eq!((busy.0, early.0), (200, 409), "{early:?}");
    let (_, answer) = doing.says(&format!("request {id}")).await;
    assert_eq!(answer["request"]["state"], "waiting");
    let (status, answer) = doing.post(&alex, &path, allow).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(doing.ran(), 2);
}

#[tokio::test]
async fn rights_decide_what_an_agent_does_alone() {
    let doing = Doing::new(agent("change", &["container.restart"])).await;
    let (_, answer) = doing.says("do container.restart films").await;
    assert_eq!(answer["text"], "films is running.");
    assert_eq!(doing.ran(), 1);
    // What is not on its list is asked, and turning the server off always is.
    for text in ["do container.stop films why=x", "do server.reboot why=x"] {
        let (_, answer) = doing.says(text).await;
        assert_eq!(answer["request"]["state"], "waiting", "{answer}");
    }
    assert_eq!(doing.ran(), 1);

    let looker = Doing::new(agent("look", &["container.restart"])).await;
    for text in [
        "do container.restart films why=x",
        "add-tile overview\ntype: audit",
        "notify hello",
    ] {
        let (status, answer) = looker.says(text).await;
        assert_eq!(status, 403, "{text}: {answer}");
    }
    assert_eq!(looker.says("list containers").await.0, 200);
}

#[tokio::test]
async fn a_key_opens_commands_and_nothing_else() {
    let doing = Doing::new(agent("ask", &[])).await;
    let bearer = format!("Bearer {KEY}");
    for (method, path) in [
        ("GET", "/api/dashboards"),
        ("GET", "/api/log"),
        ("GET", "/api/sessions"),
        ("GET", "/api/terminal?columns=80&rows=24"),
        ("POST", "/api/changes/c1/undo"),
        ("POST", "/api/logout-all"),
    ] {
        let request = with_header(
            request(method, path, "", ""),
            header::AUTHORIZATION,
            &bearer,
        );
        let (parts, _) = doing.site.send(request).await;
        assert_eq!(parts.status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
    let wrong = with_header(
        request("POST", "/api/commands", "", r#"{"text":"help"}"#),
        header::AUTHORIZATION,
        "Bearer mainlib_other",
    );
    assert_eq!(
        doing.site.send(wrong).await.0.status,
        StatusCode::UNAUTHORIZED
    );
    // Another website cannot use the person's cookie here.
    let cookie = doing.site.cookie("alex").await;
    let other = with_header(
        request("POST", "/api/commands", &cookie, r#"{"text":"help"}"#),
        header::ORIGIN,
        "https://evil.example",
    );
    assert_eq!(doing.site.send(other).await.0.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_key_ends_with_the_right_to_sign_in() {
    let doing = Doing::new(agent("ask", &[])).await;
    assert_eq!(doing.says("help").await.0, 200);
    let known = keys::agent(&doing.site.app, KEY, "x").await.ok().unwrap();
    assert_eq!(known.uid, 7);
    assert!(doing.site.app.keys.any_of(7, 15));
    assert!(!doing.site.app.keys.any_of(8, 15));
    assert!(
        doing.site.app.started.lock().unwrap().contains(&7),
        "its process is ended later"
    );
}

#[tokio::test]
async fn a_key_that_was_taken_away_stops_within_a_minute() {
    let doing = Doing::new(agent("ask", &[])).await;
    let app = &doing.site.app;
    let known = keys::agent(app, KEY, "x").await.ok().unwrap();
    // The helper does not know this key any more, but it was fine this long ago.
    let gone = "mainlib_gone";
    for (ago, works) in [
        (defaults::KEY_KEPT_MS / 2, true),
        (defaults::KEY_KEPT_MS, false),
    ] {
        let mut known = known.clone();
        known.checked = now() - ago;
        let hash = crate::agents::hash(gone);
        app.keys.0.lock().unwrap().insert(hash, known);
        assert_eq!(keys::agent(app, gone, "x").await.is_ok(), works, "{ago}");
    }
    assert!(keys::agent(app, gone, "x").await.is_err());
}

#[tokio::test]
async fn nothing_new_is_open_without_signing_in() {
    let doing = Doing::new(agent("ask", &[])).await;
    for (method, path, body) in [
        ("GET", "/api/actions?of=server", ""),
        (
            "POST",
            "/api/actions",
            r#"{"id":"12345678","op":"server.reboot","target":"","confirm":true}"#,
        ),
        ("POST", "/api/requests/r1", r#"{"allow":true}"#),
        ("POST", "/api/changes/c1/undo", ""),
        ("PUT", "/api/editing", r#"{"dashboard":"x"}"#),
        ("POST", "/api/alerts/acknowledge", r#"{"key":"cpu"}"#),
        ("PUT", "/api/alerts/rules", r#"{"id":"cpu","on":false}"#),
        ("GET", "/api/happened?from=0", ""),
        ("POST", "/api/commands", r#"{"text":"help"}"#),
        ("GET", "/api/terminal?columns=80&rows=24", ""),
    ] {
        let request = request(method, path, "__Host-mainlib=guess", body);
        let (parts, _) = doing.site.send(request).await;
        assert_eq!(parts.status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
    assert_eq!(doing.ran(), 0);
}

#[tokio::test]
async fn agents_change_dashboards_and_a_person_takes_it_back() {
    let doing = Doing::new(agent("ask", &[])).await;
    start_files(&doing.site);
    let alex = doing.site.cookie("alex").await;
    let (_, before) = doing.says("yaml overview").await;
    let (status, added) = doing
        .says("add-tile overview\ntype: terminal\ncontainer: films\n")
        .await;
    assert_eq!(status, 200, "{added}");
    let (_, tiles) = doing.says("tiles Overview").await;
    let tile = json!({ "type": "terminal", "container": "films" });
    assert_eq!(
        tiles["tiles"].as_array().unwrap().last().unwrap()["tile"],
        tile
    );

    // While a person edits, an agent waits.
    let edits = |dashboard: Value| {
        let body = json!({ "dashboard": dashboard }).to_string();
        doing
            .site
            .send(request("PUT", "/api/editing", &alex, &body))
    };
    edits("overview".into()).await;
    assert_eq!(doing.says("remove-tile overview 1").await.0, 409);
    edits(Value::Null).await;
    let (status, removed) = doing.says("remove-tile overview 1").await;
    assert_eq!(status, 200, "{removed}");

    let undo = |answer: &Value| format!("/api/changes/{}/undo", answer["change"].as_str().unwrap());
    let early = doing.post(&alex, &undo(&added), Value::Null).await;
    assert_eq!(early.0, 409, "a later change is still there: {early:?}");
    let sam = doing.site.cookie("sam").await;
    assert_eq!(doing.post(&sam, &undo(&removed), Value::Null).await.0, 404);
    for change in [&removed, &added] {
        let (status, answer) = doing.post(&alex, &undo(change), Value::Null).await;
        assert_eq!(status, 200, "{answer}");
    }
    let (_, after) = doing.says("yaml overview").await;
    assert_eq!(after["yaml"], before["yaml"]);
    assert_eq!(doing.post(&alex, &undo(&added), Value::Null).await.0, 400);
}

#[tokio::test]
async fn tabs_and_the_theme_can_be_put_back() {
    let doing = Doing::new(agent("ask", &[])).await;
    let home = start_files(&doing.site);
    let alex = doing.site.cookie("alex").await;
    doing.says("new-dashboard Films\ntype: audit").await;
    let tabs = async || {
        let (_, answer) = doing.says("tabs").await;
        let list = answer["dashboards"].as_array().unwrap();
        json!(list.iter().map(|one| &one["id"]).collect::<Vec<_>>())
    };
    let pages = [
        "live",
        "containers",
        "storage",
        "services",
        "monitoring",
        "admin",
    ];
    let with = |first: &[&str]| json!([first, &pages[..]].concat());
    // A new one comes last until its tab is moved.
    let mut last = vec!["overview"];
    last.extend(pages);
    last.push("films");
    assert_eq!(tabs().await, json!(last));
    doing.says("move-tab films 1").await;
    assert_eq!(tabs().await, with(&["films", "overview"]));
    let (_, first) = doing.says("move-tab films 2").await;
    let (_, second) = doing.says("move-tab films 1").await;
    let undo = |answer: &Value| format!("/api/changes/{}/undo", answer["change"].as_str().unwrap());
    let early = doing.post(&alex, &undo(&first), Value::Null).await;
    assert_eq!(early.0, 409, "{early:?}");
    for (change, order) in [
        (&second, ["overview", "films"]),
        (&first, ["films", "overview"]),
    ] {
        let (status, answer) = doing.post(&alex, &undo(change), Value::Null).await;
        assert_eq!(status, 200, "{answer}");
        assert_eq!(tabs().await, with(&order));
    }
    let view = doing.site.app.desk.view(7);
    let said = |i: usize| view["changes"][i]["what"].as_str().unwrap().to_string();
    assert_eq!(
        [said(0), said(1)],
        ["made Films".into(), "moved the tab Films".to_string()]
    );

    let folder = home.join(".config/mainlib/themes");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("night.yaml"), "name: Night\n").unwrap();
    let (status, chosen) = doing.says("theme night").await;
    assert_eq!(status, 200, "{chosen}");
    let theme = async || {
        let request = request("GET", "/api/dashboards", &alex, "");
        let (_, answer) = doing.site.send(request).await;
        answer["theme"]["id"].clone()
    };
    assert_eq!(theme().await, "night");
    assert_eq!(doing.post(&alex, &undo(&chosen), Value::Null).await.0, 200);
    assert_eq!(theme().await, Value::Null);
}

#[tokio::test]
async fn an_agent_reads_a_log_to_its_end() {
    let doing = Doing::new(agent("ask", &[])).await;
    let watcher = UnixListener::bind(doing.site.dir.join("watch.sock")).unwrap();
    let watch = async {
        let (mut stream, _) = watcher.accept().await.unwrap();
        let mut asked = String::new();
        let mut reader = BufReader::new(&mut stream);
        reader.read_line(&mut asked).await.unwrap();
        for i in 0..150 {
            // A slow log is not cut off.
            if i == 75 {
                tokio::time::sleep(Duration::from_millis(700)).await;
            }
            let line = json!({ "at": i, "text": format!("line {i}") });
            stream
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
        }
        asked
    };
    let ((status, answer), asked) =
        tokio::join!(doing.says("logs container films lines=100"), watch);
    assert_eq!(status, 200, "{answer}");
    assert!(asked.contains(r#""ends":true"#), "{asked}");
    let lines = answer["lines"].as_array().unwrap();
    assert_eq!((lines.len(), &lines[99]["text"]), (100, &json!("line 149")));
}

#[tokio::test]
async fn every_command_does_something() {
    let doing = Doing::new(agent("ask", &[])).await;
    start_files(&doing.site);
    let (_, help) = doing.says("help").await;
    let mut names: Vec<_> = help["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["use"].as_str().unwrap().split(' ').next().unwrap())
        .collect();
    for (text, part) in [
        ("help do", "command"),
        ("state", "readings"),
        ("list services", "list"),
        ("list processes", "list"),
        ("get process backup:4821", "actions"),
        ("get container films", "actions"),
        ("history cpu hours=2", "points"),
        ("actions", "actions"),
        ("actions service web", "actions"),
        ("audit lines=5", "lines"),
        ("alerts", "rules"),
        ("alert-rule cpu off above=95", "rule"),
        ("acknowledge container:films", "ok"),
        ("tile-types", "types"),
        ("new-dashboard \"My films\"\ntype: audit", "change"),
        ("tabs", "dashboards"),
        ("yaml my-films", "yaml"),
        ("move-tab my-films 1", "tabs"),
        (
            "apply my-films\nname: My films\nlayout: {type: logs}",
            "change",
        ),
        (
            "add-tile my-films\ntype: actions\nbuttons: [server.reboot]",
            "change",
        ),
        ("remove-tile my-films 1", "change"),
        ("tiles my-films", "tiles"),
        ("open my-films", "ok"),
        ("notify \"All done\"", "ok"),
        ("theme", "ok"),
        ("changes", "changes"),
        ("remove-dashboard my-films", "change"),
        ("undo c7", "ok"),
        ("do container.stop films why=x", "request"),
        ("requests", "requests"),
        ("push ci style=text\n{\"text\": \"Hello\"}", "tile"),
        ("live", "tiles"),
        ("live ci", "data"),
        ("forget ci", "ok"),
    ] {
        let (status, answer) = doing.says(text).await;
        let undo = ["undo", "acknowledge"]
            .iter()
            .any(|one| text.starts_with(one));
        assert!(status == 200 || undo && status == 404, "{text}: {answer}");
        assert!(undo || !answer[part].is_null(), "{text}: {answer}");
        let name = text.split([' ', '\n']).next().unwrap();
        names.retain(|one| *one != name);
    }
    // These two have tests of their own above, and logs needs a journal.
    assert_eq!(names, ["logs", "request", "cancel"]);
    let (_, list) = doing.says("actions").await;
    assert_eq!(list["actions"].as_array().unwrap().len(), OPS.len());
    let view = doing.site.app.desk.view(7);
    assert!(view["notes"].to_string().contains("All done"));
    assert_eq!(doing.says("what").await.0, 404);
}

#[tokio::test]
async fn the_command_line_tool_needs_a_key_too() {
    let doing = Doing::new(agent("ask", &[])).await;
    let path = doing.site.dir.join("commands.sock");
    let listener = UnixListener::bind(&path).unwrap();
    tokio::spawn(commands::serve_local(doing.site.app.clone(), listener));
    let ask = async |sent: Value| -> Value {
        let mut stream = tokio::net::UnixStream::connect(&path).await.unwrap();
        stream
            .write_all(format!("{sent}\n").as_bytes())
            .await
            .unwrap();
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).await.unwrap();
        serde_json::from_str(&answer).unwrap()
    };
    let good = ask(json!({ "key": KEY, "text": "list containers" })).await;
    assert_eq!((&good["ok"], &good["count"]), (&json!(true), &json!(3)));
    let bad = ask(json!({ "key": "mainlib_no", "text": "help" })).await;
    assert_eq!(bad["ok"], false);
    // A tool that only looks cannot be used to change something.
    let text = "do container.stop films why=x";
    let look = ask(json!({ "key": KEY, "text": text, "look": true })).await;
    assert_eq!(look["ok"], false, "{look}");
    assert!(doing.site.app.desk.requests(7, None).is_empty());
    assert_eq!(ask(json!({ "hello": 1 })).await["ok"], false);
    // Commands that never come take only so many places.
    let mut idle = Vec::new();
    for _ in 0..defaults::COMMANDS_AT_ONCE {
        idle.push(tokio::net::UnixStream::connect(&path).await.unwrap());
    }
    let full = ask(json!({ "key": KEY, "text": "help" })).await;
    assert!(full["error"].to_string().contains("Too many"), "{full}");
    drop(idle);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let again = ask(json!({ "key": KEY, "text": "help" })).await;
    assert_eq!(again["ok"], true, "{again}");
}

#[tokio::test]
async fn requests_reach_the_page_at_once() {
    let doing = Doing::new(agent("ask", &[])).await;
    let cookie = doing.site.cookie("alex").await;
    let mut socket = stream(&doing.site, &cookie, 0).await;
    read_until(&mut socket, "\"topic\":\"desk\"").await;
    doing
        .says("do container.stop films why=\"to clean up\"")
        .await;
    let text = read_until(&mut socket, "to clean up").await;
    assert!(text.contains("container.stop"));
}

#[tokio::test]
async fn a_terminal_is_the_persons_own_and_can_be_switched_off() {
    let doing = Doing::new(agent("ask", &[])).await;
    let cookie = doing.site.cookie("alex").await;
    fs::remove_file(doing.site.dir.join("7-act.sock")).unwrap();
    let path = doing.site.dir.join("7-act.sock");
    let listener = UnixListener::bind(path).unwrap();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut line = String::new();
        let mut reader = BufReader::new(&mut stream);
        reader.read_line(&mut line).await.unwrap();
        assert!(line.contains("\"terminal\"") && line.contains("films"));
        stream.write_all(b"hello from the shell").await.unwrap();
    });
    let address = "/api/terminal?columns=80&rows=24&container=films";
    let mut socket = live(&doing.site, &cookie, &address["/api/".len()..]).await;
    read_until(&mut socket, "hello from the shell").await;
    let bad = "/api/terminal?columns=80&rows=24&container=--all";
    assert_eq!(
        doing.site.status("GET", bad, &cookie).await,
        StatusCode::BAD_REQUEST
    );
    let mut log = String::new();
    for _ in 0..50 {
        log = doing.log().await;
        if log.contains("closed") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        log.contains("open a terminal") && log.contains("closed"),
        "{log}"
    );

    let other = with_header(
        request("GET", address, &cookie, ""),
        header::ORIGIN,
        "https://evil.example",
    );
    let other = with_header(other, header::UPGRADE, "websocket");
    assert_eq!(doing.site.send(other).await.0.status, StatusCode::FORBIDDEN);

    let off = format!("{SETTINGS}terminal: false\n");
    let mut site = Site::new();
    fs::write(site.dir.join("config.yaml"), off).unwrap();
    let config = LiveConfig::load(&site.dir.join("config.yaml"), &site.dir).unwrap();
    Arc::get_mut(&mut site.app).unwrap().config = config.into();
    let cookie = site.cookie("alex").await;
    assert_eq!(
        site.status("GET", address, &cookie).await,
        StatusCode::FORBIDDEN
    );
    let (_, can) = site
        .send(request("GET", "/api/capabilities", &cookie, ""))
        .await;
    assert_eq!(can["terminal"], false);
}

#[test]
fn the_stand_in_agent_is_a_real_one() {
    let agent: Agent = serde_json::from_value(agent("change", &["container.stop"])).unwrap();
    assert_eq!(agent.name, "scout");
}

#[tokio::test]
async fn the_settings_are_shown_and_changed_with_sudo_only() {
    let doing = Doing::new(agent("ask", &[])).await;
    let (alex, sam) = (
        doing.site.cookie("alex").await,
        doing.site.cookie("sam").await,
    );
    let account = async |cookie: &str| {
        let request = request("GET", "/api/account", cookie, "");
        doing.site.send(request).await.1
    };
    let mine = account(&alex).await;
    assert_eq!(
        mine["rights"],
        json!({ "root": false, "sudo": true, "docker": true, "vms": false })
    );
    assert_eq!(mine["settings"]["terminal"], true);
    let people = mine["settings"]["people"].as_array().unwrap();
    let known = people.iter().find(|one| one["name"] == "alex").unwrap();
    assert_eq!(
        known,
        &json!({ "name": "alex", "allowed": true, "groups": ["docker"] })
    );
    let other = account(&sam).await;
    assert_eq!(other["rights"]["sudo"], false);
    assert_eq!(other["settings"], Value::Null);

    let wish = |id: &str, op: &str, target: &str, confirm: bool| json!({ "id": id, "op": op, "target": target, "confirm": confirm });
    let path = "/api/actions";
    let refuse = |confirm| wish("refuse-kim", "person.refuse", "kim", confirm);
    let (status, answer) = doing.post(&alex, path, refuse(false)).await;
    assert_eq!((status, &answer["needs"]), (409, &"confirm".into()));
    let (status, answer) = doing.post(&alex, path, refuse(true)).await;
    assert_eq!((status, &answer["text"]), (200, &"kim was refused.".into()));
    let minutes = wish("minutes-30", "setting.timeout", "30", false);
    let (_, answer) = doing.post(&alex, path, minutes).await;
    assert_eq!(answer["text"], "The setting was saved.");
    let (status, _) = doing
        .post(&alex, path, wish("no-plugin", "plugin.on", "nope", false))
        .await;
    assert_eq!(status, 404);
    assert_eq!(doing.ran(), 2);
    // An agent has to ask, whatever it may do.
    let (_, answer) = doing.says("do person.allow kim why=\"new\"").await;
    assert!(answer["request"]["id"].is_string(), "{answer}");
    assert_eq!(doing.ran(), 2);
}

#[tokio::test]
async fn pools_and_drives_do_what_fits_them_now() {
    let doing = Doing::new(json!({ "name": "scout", "user": "alex", "rights": "change" })).await;
    let alex = doing.site.cookie("alex").await;
    let path = "/api/actions?of=pool:busy";
    let (_, offers) = doing.site.send(request("GET", path, &alex, "")).await;
    let ready: Vec<_> = offers["actions"].as_array().unwrap().iter().collect();
    let ready: Vec<_> = ready
        .iter()
        .map(|one| one["ready"].as_str().unwrap())
        .collect();
    assert_eq!(ready, ["later", "sudo", "later", "sudo"]);
    let wanted = |id: &str, op: &str, target: &str| json!({ "id": id, "op": op, "target": target, "confirm": true });
    let scrub = wanted("scrub-my-tank", "pool.scrub", "my tank");
    let (status, answer) = doing.post(&alex, "/api/actions", scrub).await;
    assert_eq!(
        (status, &answer["text"]),
        (200, &"The scrub of my tank has started.".into())
    );
    for (id, op, target, expected) in [
        ("scrub-busy-one", "pool.scrub", "busy", 409),
        ("scrub-no-pool", "pool.scrub", "gone", 404),
        ("scrub-an-option", "pool.scrub", "-a", 400),
        ("wake-awake-one", "drive.wake", "sda", 409),
        ("test-drive-sda", "drive.short", "sda", 200),
    ] {
        let (status, _) = doing
            .post(&alex, "/api/actions", wanted(id, op, target))
            .await;
        assert_eq!(status, expected, "{op} {target}");
    }
    assert_eq!(doing.ran(), 2);
}

#[tokio::test]
async fn virtual_machines_do_what_fits_them_now() {
    let doing = Doing::new(json!({ "name": "scout", "user": "alex", "rights": "change" })).await;
    let alex = doing.site.cookie("alex").await;
    let wanted = |id: &str, op: &str, target: &str| json!({ "id": id, "op": op, "target": target, "confirm": true });
    let down = wanted("shut-down-one", "vm.shutdown", "Windows 11");
    let (status, answer) = doing.post(&alex, "/api/actions", down).await;
    let words = "Windows 11 was asked to shut down.";
    assert_eq!((status, &answer["text"]), (200, &words.into()));
    let start = wanted("start-the-old", "vm.start", "old");
    let (_, answer) = doing.post(&alex, "/api/actions", start).await;
    // The stand-in never changes, and what counts is how it is now.
    assert_eq!(answer["text"], "old is shut off.");
    for (id, op, target, expected) in [
        ("start-running", "vm.start", "Windows 11", 409),
        ("kill-what-is-off", "vm.kill", "old", 409),
        ("start-no-machine", "vm.start", "gone", 404),
        ("start-an-option", "vm.start", "--all", 400),
    ] {
        let (status, _) = doing
            .post(&alex, "/api/actions", wanted(id, op, target))
            .await;
        assert_eq!(status, expected, "{op} {target}");
    }
    assert_eq!(doing.ran(), 2);
    // People hear what stops with the server.
    let path = "/api/actions?of=server";
    let (_, offers) = doing.site.send(request("GET", path, &alex, "")).await;
    let warning = offers["actions"][0]["warning"].as_str().unwrap();
    assert!(
        warning.ends_with(" Running now: 3 containers and 1 virtual machine."),
        "{warning}"
    );
}

#[tokio::test]
async fn a_plugin_is_added_after_its_person_read_it() {
    let doing = Doing::new(json!({ "name": "scout", "user": "alex", "rights": "change" })).await;
    let (alex, sam) = (
        doing.site.cookie("alex").await,
        doing.site.cookie("sam").await,
    );
    let add = |id: &str| json!({ "id": id, "op": "plugin.add", "target": "/notes" });
    let (status, answer) = doing.post(&alex, "/api/actions", add("unread-one")).await;
    assert_eq!(status, 422);
    assert!(answer["hint"].as_str().unwrap().contains("nobody read"));

    let folder = json!({ "folder": "/notes" });
    let (_, seen) = doing.post(&alex, "/api/plugins/review", folder).await;
    assert_eq!(
        (&seen["plugin"]["name"], &seen["mark"], &seen["here"]),
        (&"Notes".into(), &"aa1".into(), &false.into())
    );
    assert_eq!(seen["suggested"], json!(["tiles", "notify"]));
    let other = json!({ "folder": "/other" });
    let (status, answer) = doing.post(&alex, "/api/plugins/review", other).await;
    assert_eq!((status, &answer["hint"]), (400, &"no such file".into()));

    let agree = |mark: &str| json!({ "folder": "/notes", "mark": mark, "allowed": ["notify"] });
    let path = "/api/plugins/agree";
    for cookie in ["", "__Host-mainlib=guess"] {
        assert_eq!(doing.post(cookie, path, agree("aa1")).await.0, 401);
    }
    assert_eq!(doing.post(&alex, path, agree("old")).await.0, 409);
    assert_eq!(doing.post(&alex, path, agree("aa1")).await.0, 200);
    // What one person agreed to is not for another.
    let (status, _) = doing.post(&sam, "/api/actions", add("by-another")).await;
    assert_eq!((status, doing.ran()), (422, 0));
    let (status, answer) = doing.post(&alex, "/api/actions", add("the-real-one")).await;
    assert_eq!(
        (status, &answer["text"]),
        (200, &"The plugin was added.".into())
    );
    let asked = doing.asked.lock().unwrap().last().unwrap().clone();
    assert_eq!(asked["target"], "alex notify aa1 /notes");
    // Only for a folder is there something to add.
    let ops = async |of: &str| {
        let path = format!("/api/actions?of={of}");
        let (_, offers) = doing.site.send(request("GET", &path, &alex, "")).await;
        let all = offers["actions"].as_array().unwrap().clone();
        all.iter().filter(|one| one["op"] == "plugin.add").count()
    };
    assert_eq!(
        (ops("plugin:notes").await, ops("plugin:/notes").await),
        (0, 1)
    );
}

#[tokio::test]
async fn a_script_waits_until_its_person_read_it() {
    let doing = Doing::new(json!({ "name": "scout", "user": "alex", "rights": "change" })).await;
    let alex = doing.site.cookie("alex").await;
    let script = json!({ "script": "echo Up=3", "every": 60 });
    let (_, answer) = doing.post(&alex, "/api/scripts", script.clone()).await;
    assert_eq!((&answer["held"], doing.ran()), (&true.into(), 0));
    // An agent cannot approve it, and nobody can for someone else.
    let approve =
        |cookie: &str| request("POST", "/api/scripts/approve", cookie, &script.to_string());
    let bearer = with_header(approve(""), header::AUTHORIZATION, &format!("Bearer {KEY}"));
    assert_eq!(doing.site.send(bearer).await.0.status, 401);
    let sam = doing.site.cookie("sam").await;
    assert_eq!(doing.site.send(approve(&sam)).await.0.status, 200);
    let (_, answer) = doing.post(&alex, "/api/scripts", script.clone()).await;
    assert_eq!(answer["held"], true);

    assert_eq!(doing.site.send(approve(&alex)).await.0.status, 200);
    assert!(doing.log().await.contains("approve a script"));
    let ask = || doing.post(&alex, "/api/scripts", script.clone());
    let ((_, one), (_, two)) = tokio::join!(ask(), ask());
    assert_eq!(
        one["ran"],
        json!({ "code": 0, "text": "Up=3\n", "errors": "" })
    );
    assert_eq!((one, doing.ran()), (two, 1), "two pages share one run");
    tokio::time::sleep(Duration::from_millis(5)).await;
    let mut again = script.clone();
    again["every"] = 0.into();
    doing.post(&alex, "/api/scripts", again).await;
    assert_eq!(doing.ran(), 2, "now means now");
    // The usual script came with the program.
    let (_, usual) = doing
        .post(&alex, "/api/scripts", json!({ "every": 9 }))
        .await;
    assert_eq!(usual["ran"]["code"], 0);
    let long = json!({ "script": "#".repeat(defaults::LONGEST_SCRIPT + 1) });
    assert_eq!(doing.post(&alex, "/api/scripts/approve", long).await.0, 400);
}

#[tokio::test]
async fn a_live_tile_asks_for_itself_once_its_person_approved_it() {
    let doing = Doing::new(json!({ "name": "scout", "user": "alex", "rights": "change" })).await;
    let alex = doing.site.cookie("alex").await;
    let run = |body: Value| doing.post(&alex, "/api/live/up/run", body);
    let read = || doing.site.app.lives.read("alex", "up");
    let script = json!({ "style": "text", "script": "echo Up=3", "every": 60 });
    assert_eq!(run(script.clone()).await.1["held"], true);
    assert!(read().is_err());
    doing
        .post(&alex, "/api/scripts/approve", script.clone())
        .await;
    assert_eq!(run(script.clone()).await.0, 200);
    assert_eq!(read().unwrap()["data"], json!({ "text": "Up=3" }));
    assert_eq!(doing.ran(), 1);
    // The same answer is not put in twice, and what is no update is a problem.
    live::push(
        &doing.site.app,
        "alex",
        "up",
        None,
        br#"{"text":"x"}"#,
        false,
    )
    .await
    .unwrap();
    run(script.clone()).await;
    assert_eq!(read().unwrap()["data"]["text"], "x");
    let mut table = script.clone();
    table["style"] = "table".into();
    let other = doing.post(&alex, "/api/live/rows/run", table).await;
    assert_eq!(other.0, 200);
    let rows = doing.site.app.lives.read("alex", "rows").unwrap();
    assert!(rows["problem"].as_str().unwrap().contains("not a JSON"));
    // With the right style the same answer fits.
    let mut text = script.clone();
    text["style"] = "text".into();
    doing.post(&alex, "/api/live/rows/run", text).await;
    let rows = doing.site.app.lives.read("alex", "rows").unwrap();
    assert_eq!(
        (&rows["kind"], &rows["data"]["text"], &rows["problem"]),
        (&json!("text"), &json!("Up=3"), &Value::Null)
    );

    for bad in [
        "ftp://x",
        "http://",
        "http://a b",
        "http://a'b",
        "https://a\\",
        "x",
    ] {
        let (status, answer) = run(json!({ "style": "text", "url": bad })).await;
        assert_eq!((status, &answer["field"]), (400, &json!("url")), "{bad}");
    }
    let url = json!({ "style": "text", "url": "https://localhost:9000/status.json?a=1" });
    assert_eq!(run(url.clone()).await.1["held"], true);
    doing.post(&alex, "/api/scripts/approve", url.clone()).await;
    assert!(
        doing
            .log()
            .await
            .contains("https://localhost:9000/status.json")
    );
    assert_eq!(run(url).await.1["held"], Value::Null);
    assert_eq!(doing.ran(), 2);

    let long = json!({ "style": "text", "script": "too much" });
    doing
        .post(&alex, "/api/scripts/approve", long.clone())
        .await;
    doing.post(&alex, "/api/live/long/run", long).await;
    let tile = doing.site.app.lives.read("alex", "long").unwrap();
    assert_eq!(tile["problem"], "It said more than 64 KB.");
}

/// The container `films`, which fails for as long as this says so.
struct Failing(Arc<Mutex<bool>>);

impl Source for Failing {
    fn name(&self) -> &'static str {
        "containers"
    }
    fn metrics(&self) -> &'static [&'static str] {
        &[]
    }
    fn every(&self) -> Duration {
        Duration::from_millis(5)
    }
    fn read(&mut self) -> Result<Reading, String> {
        let failed = *self.0.lock().unwrap();
        let state = if failed { "failed" } else { "running" };
        Ok(Reading::Ready {
            values: vec![],
            details: json!([{ "name": "films", "state": state, "why": null }]),
        })
    }
}

#[tokio::test]
async fn alerts_begin_are_seen_and_end_for_each_person() {
    let mut doing = Doing::new(agent("change", &[])).await;
    let failing = Arc::new(Mutex::new(true));
    let app = Arc::get_mut(&mut doing.site.app).unwrap();
    app.hub = Hub::start(vec![Box::new(Failing(failing.clone()))]);
    let app = doing.site.app.clone();
    let alex = doing.site.cookie("alex").await;
    let get = |path: &str| doing.site.send(request("GET", path, &alex, ""));
    while app.hub.states(now())["containers"].details.is_null() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let mut news = app.alerts.news();
    *failing.lock().unwrap() = false;
    while app.hub.states(now())["containers"].details[0]["state"] != "running" {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Someone new is known after a restart, also when all is well.
    alerts::check(&app).await;
    assert_eq!(app.store.alerts().await.unwrap()[0].0, "alex");
    *failing.lock().unwrap() = true;
    while app.hub.states(now())["containers"].details[0]["state"] != "failed" {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    news.mark_unchanged();
    alerts::check(&app).await;
    assert!(news.has_changed().unwrap());
    news.mark_unchanged();
    alerts::check(&app).await;
    assert!(!news.has_changed().unwrap(), "nothing new, so no news");
    let (_, now_open) = doing.says("alerts").await;
    let one = &now_open["alerts"][0];
    assert_eq!(
        (&one["key"], &one["text"], &one["acknowledged"]),
        (
            &json!("container:films"),
            &json!("films failed"),
            &json!(false)
        )
    );
    // Someone who never signed in has none.
    assert_eq!(app.alerts.view("sam")["alerts"], json!([]));

    let (status, _) = doing.says("acknowledge container:other").await;
    assert_eq!(status, 404);
    let (status, seen) = doing.says("acknowledge container:films").await;
    assert_eq!((status, &seen["text"]), (200, &json!("films failed")));
    assert!(news.has_changed().unwrap());
    let notes = app.desk.view(7)["notes"].to_string();
    assert!(notes.contains("marked as seen: films failed"), "{notes}");
    let kept = app.store.alerts().await.unwrap();
    assert_eq!(kept[0].0, "alex");
    assert!(kept[0].1.contains(r#""acknowledged":true"#));

    *failing.lock().unwrap() = false;
    while app.hub.states(now())["containers"].details[0]["state"] == "failed" {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    alerts::check(&app).await;
    assert_eq!(app.alerts.view("alex")["alerts"], json!([]));

    let line = app
        .store
        .log_start("sam", "person", "x", "container.restart", "films");
    let line = line.await.unwrap();
    app.store.log_finish(line, "ok").await.unwrap();
    // What went wrong is not marked. What says how the thing is now, is.
    for (op, result) in [
        ("container.stop", "ok, now stopped"),
        ("container.start", "okay"),
        ("container.start", "failed"),
    ] {
        let line = app.store.log_start("sam", "person", "x", op, "films").await;
        let line = line.unwrap();
        app.store.log_finish(line, result).await.unwrap();
    }
    let (_, body) = get("/api/happened?from=0").await;
    let texts: Vec<_> = body["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| (event["text"].as_str().unwrap(), &event["level"]))
        .collect();
    let expected = [
        ("films failed", &json!("critical")),
        ("Resolved: films failed", &json!("ok")),
        ("films restarted", &json!("info")),
        ("films stopped", &json!("info")),
    ];
    assert_eq!(texts, expected);
    let (_, body) = get(&format!("/api/happened?from={}", now() + 1000)).await;
    assert_eq!(body["events"], json!([]));

    // The rules, and what cannot be one.
    let put = |body: Value| {
        let request = request("PUT", "/api/alerts/rules", &alex, &body.to_string());
        doing.site.send(request)
    };
    for (body, expected) in [
        (json!({ "id": "cpu", "above": 95 }), 200),
        (json!({ "id": "cpu", "on": false }), 200),
        (json!({ "id": "cpu", "above": 0.5 }), 400),
        (json!({ "id": "ups", "above": 50 }), 400),
        (json!({ "id": "ups", "on": false }), 200),
        (json!({ "id": "other", "on": true }), 404),
    ] {
        assert_eq!(put(body.clone()).await.0.status, expected, "{body}");
    }
    let (_, rule) = doing.says("alert-rule temp on above=70").await;
    assert_eq!(rule["rule"], "CPU temperature above 70°C: on");
    let rules = &app.alerts.view("alex")["rules"];
    assert_eq!(
        (&rules[0]["above"], &rules[0]["on"], &rules[6]["on"]),
        (&json!(95.0), &json!(false), &json!(false))
    );
    let (_, state) = doing.says("state").await;
    assert_eq!(state["alerts"], json!([]));
}
