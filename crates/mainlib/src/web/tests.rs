//! The web service as a browser sees it, with a stand-in for the root helper.

use std::{fs, path::Path};

use axum::{
    body::{Body, to_bytes},
    http::{Request, response::Parts},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixListener,
};
use tower::ServiceExt;

mod doing;

use super::*;
use crate::{plugins::live::tests::places, testing::temp_dir};

mod live_tiles;
mod plugins;
mod updates;

const HOST: &str = "192.0.2.10:8443";
const SETTINGS: &str = "version: 1\nlisten: ['127.0.0.1:8443']\nallowed_users: [alex, sam]\n";

/// Answers like the real helper: the right password is "right".
fn start_helper(socket: &Path) {
    let listener = UnixListener::bind(socket).unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut line = String::new();
            BufReader::new(&mut stream)
                .read_line(&mut line)
                .await
                .unwrap();
            let request: Value = serde_json::from_str(&line).unwrap();
            let answer = if request["password"] == "right" {
                json!({ "answer": "signed_in", "user": request["user"], "uid": 7 })
            } else {
                json!({ "answer": "refused", "reason": "wrong name or password" })
            };
            stream
                .write_all(answer.to_string().as_bytes())
                .await
                .unwrap();
        }
    });
}

struct Site {
    app: Arc<App>,
    dir: PathBuf,
}

impl Site {
    fn without_helper() -> Self {
        let dir = temp_dir();
        fs::write(dir.join("config.yaml"), SETTINGS).unwrap();
        let app = App::new(
            LiveConfig::load(&dir.join("config.yaml"), &dir).unwrap(),
            Store::new(&dir),
            Hub::start(vec![]),
            Ways {
                helper: HelperClient {
                    socket: dir.join("helper.sock"),
                },
                files: SessionClient {
                    folder: dir.clone(),
                },
                watcher: dir.join("watch.sock"),
                groups_of: |user| match user {
                    "alex" => vec!["docker".into()],
                    _ => vec![],
                },
            },
            System {
                hostname: "box".into(),
                ..System::default()
            },
            Plugins::load(places(&dir)),
        );
        Self { app, dir }
    }

    fn new() -> Self {
        let site = Self::without_helper();
        start_helper(&site.dir.join("helper.sock"));
        site
    }

    async fn send(&self, request: Request<Body>) -> (Parts, Value) {
        let response = router(self.app.clone()).oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, 1 << 20).await.unwrap();
        (parts, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn login(&self, user: &str, password: &str) -> (Parts, Value) {
        let body = json!({ "user": user, "password": password }).to_string();
        self.send(request("POST", "/api/login", "", &body)).await
    }

    /// Signs in and returns the cookie to send from then on.
    async fn cookie(&self, user: &str) -> String {
        let (parts, _) = self.login(user, "right").await;
        assert_eq!(parts.status, StatusCode::OK);
        let cookie = parts.headers[header::SET_COOKIE].to_str().unwrap();
        cookie.split(';').next().unwrap().to_string()
    }

    async fn status(&self, method: &str, path: &str, cookie: &str) -> StatusCode {
        self.send(request(method, path, cookie, "")).await.0.status
    }
}

/// A request the way our own page sends it.
fn request(method: &str, path: &str, cookie: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, HOST)
        .header(header::ORIGIN, format!("https://{HOST}"))
        .header(header::COOKIE, format!("other=1; {cookie}"))
        .header(header::CONTENT_TYPE, "application/json")
        .extension(ConnectInfo(SocketAddr::from(([192, 0, 2, 50], 40000))))
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn with_header(mut request: Request<Body>, name: header::HeaderName, value: &str) -> Request<Body> {
    request.headers_mut().insert(name, value.parse().unwrap());
    request
}

#[tokio::test]
async fn signing_in_gives_a_safe_cookie_that_works_until_signing_out() {
    let site = Site::new();
    assert_eq!(
        site.status("GET", "/api/capabilities", "").await,
        StatusCode::UNAUTHORIZED
    );
    let (parts, body) = site.login("alex", "right").await;
    assert_eq!(body["user"], "alex");
    let cookie = parts.headers[header::SET_COOKIE].to_str().unwrap();
    for part in [
        "__Host-mainlib=",
        "Secure",
        "HttpOnly",
        "SameSite=Strict",
        "Path=/",
    ] {
        assert!(cookie.contains(part), "{cookie}");
    }
    let cookie = site.cookie("alex").await;
    let (parts, body) = site
        .send(request("GET", "/api/capabilities", &cookie, ""))
        .await;
    assert_eq!(parts.status, StatusCode::OK);
    assert_eq!(body["user"], "alex");
    assert_eq!(body["system"]["hostname"], "box");
    // Only root and the group docker may read what containers write
    assert_eq!(body["container_logs"], true);
    let other = site.cookie("sam").await;
    let (_, body) = site
        .send(request("GET", "/api/capabilities", &other, ""))
        .await;
    assert_eq!(body["container_logs"], false);
    assert_eq!(parts.headers[header::CACHE_CONTROL], "no-store");

    assert_eq!(
        site.status("POST", "/api/logout", &cookie).await,
        StatusCode::OK
    );
    assert_eq!(
        site.status("GET", "/api/capabilities", &cookie).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn nothing_but_the_page_itself_is_open_without_signing_in() {
    let site = Site::new();
    for (method, path) in [
        ("GET", "/api/capabilities"),
        ("GET", "/api/sessions"),
        ("GET", "/api/log"),
        ("GET", "/api/metrics?name=cpu&from=0&to=1"),
        ("GET", "/api/days?name=cpu"),
        ("GET", "/api/shares/files"),
        ("GET", "/api/states?of=containers&from=0"),
        ("POST", "/api/active"),
        ("POST", "/api/logout-all"),
        ("DELETE", "/api/sessions/x"),
        ("GET", "/api/dashboards"),
        ("GET", "/api/dashboards/x"),
        ("DELETE", "/api/dashboards/x"),
        ("GET", "/api/themes/x"),
        ("DELETE", "/api/themes/x"),
        ("GET", "/api/schema"),
        ("GET", "/api/plugins"),
        ("GET", "/api/updates/notes?name=nano"),
    ] {
        let status = site.status(method, path, "__Host-mainlib=guess").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
    let (parts, _) = site.send(request("GET", "/", "", "")).await;
    assert_eq!(parts.status, StatusCode::OK);
    let policy = parts.headers[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(policy.contains("default-src 'none'"));
    assert!(!policy.contains("unsafe"));
    assert_eq!(
        site.status("GET", "/config.yaml", "").await,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn other_websites_are_refused() {
    let site = Site::new();
    let cookie = site.cookie("alex").await;
    let change = || request("POST", "/api/active", &cookie, "");
    let status = async |r| site.send(r).await.0.status;
    assert_eq!(status(change()).await, StatusCode::OK);
    let evil = with_header(change(), header::ORIGIN, "https://evil.example");
    assert_eq!(status(evil).await, StatusCode::FORBIDDEN);
    let mut missing = change();
    missing.headers_mut().remove(header::ORIGIN);
    assert_eq!(status(missing).await, StatusCode::FORBIDDEN);
    let live = with_header(
        request("GET", "/api/events", &cookie, ""),
        header::UPGRADE,
        "websocket",
    );
    let live = with_header(live, header::ORIGIN, "https://evil.example");
    assert_eq!(status(live).await, StatusCode::FORBIDDEN);
    // A website that points its own name at this server.
    let renamed = with_header(change(), header::HOST, "evil.example");
    let renamed = with_header(renamed, header::ORIGIN, "https://evil.example");
    assert_eq!(status(renamed).await, StatusCode::MISDIRECTED_REQUEST);
}

#[tokio::test]
async fn five_wrong_passwords_lock_that_name_and_address() {
    let site = Site::new();
    for _ in 0..5 {
        let (parts, body) = site.login("alex", "wrong").await;
        assert_eq!(parts.status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "Wrong name or password.");
        assert_eq!(
            body.as_object().unwrap().len(),
            2,
            "nothing more than that: {body}"
        );
    }
    let (parts, body) = site.login("alex", "right").await;
    assert_eq!(parts.status, StatusCode::TOO_MANY_REQUESTS);
    let wait = body["wait"].as_u64().unwrap();
    assert!((29..=30).contains(&wait), "{wait}");
    site.cookie("sam").await;
}

#[tokio::test]
async fn many_names_from_one_address_lock_the_address() {
    let site = Site::new();
    for i in 0..20 {
        let (parts, _) = site.login(&format!("name{i}"), "wrong").await;
        assert_eq!(parts.status, StatusCode::UNAUTHORIZED);
    }
    let (parts, _) = site.login("sam", "right").await;
    assert_eq!(parts.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn a_broken_helper_is_not_a_wrong_password() {
    let site = Site::without_helper();
    for _ in 0..8 {
        let (parts, body) = site.login("alex", "right").await;
        assert_eq!(parts.status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["hint"].as_str().unwrap().contains("journalctl"));
    }
    start_helper(&site.dir.join("helper.sock"));
    site.cookie("alex").await;
}

#[tokio::test]
async fn the_action_log_shows_your_own_lines_and_never_a_mistyped_name() {
    let site = Site::new();
    site.login("my-secret-password", "wrong").await;
    site.login("alex", "wrong").await;
    let sam = site.cookie("sam").await;
    let alex = site.cookie("alex").await;
    let (_, body) = site.send(request("GET", "/api/log", &alex, "")).await;
    let lines = body["lines"].as_array().unwrap();
    let results: Vec<_> = lines
        .iter()
        .map(|l| l["result"].as_str().unwrap())
        .collect();
    assert_eq!(results, ["ok", "refused: wrong name or password"]);
    assert_eq!(lines[0]["address"], "192.0.2.50");
    let everything = site.app.store.log_for("root", 100).await.unwrap();
    assert_eq!(everything.len(), 4);
    assert!(everything.iter().all(|l| l.user != "my-secret-password"));
    let (_, body) = site.send(request("GET", "/api/log", &sam, "")).await;
    assert_eq!(body["lines"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn sessions_can_be_ended_one_by_one_or_all_at_once() {
    let site = Site::new();
    let first = site.cookie("alex").await;
    let second = site.cookie("alex").await;
    let sam = site.cookie("sam").await;
    let (_, body) = site
        .send(request("GET", "/api/sessions", &second, ""))
        .await;
    let list = body["sessions"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    let token = second.split('=').nth(1).unwrap();
    assert!(
        !body.to_string().contains(token),
        "the list gives away the cookie"
    );
    let other = list.iter().find(|s| s["id"] != body["this"]).unwrap();
    let path = format!("/api/sessions/{}", other["id"].as_str().unwrap());
    assert_eq!(
        site.status("DELETE", &path, &sam).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(site.status("DELETE", &path, &second).await, StatusCode::OK);
    assert_eq!(
        site.status("GET", "/api/log", &first).await,
        StatusCode::UNAUTHORIZED
    );

    let ended = site.app.store.log_for("alex", 1).await.unwrap();
    assert_eq!((&*ended[0].user, &*ended[0].result), ("alex", "ok"));
    assert_ne!(ended[0].action, "sign in");

    let third = site.cookie("alex").await;
    assert_eq!(
        site.status("POST", "/api/logout-all", &second).await,
        StatusCode::OK
    );
    assert_eq!(
        site.status("GET", "/api/log", &third).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(site.status("GET", "/api/log", &sam).await, StatusCode::OK);
}

#[tokio::test]
async fn history_joins_saved_minutes_and_recent_readings() {
    let site = Site::new();
    let cookie = site.cookie("alex").await;
    let mut old = crate::hub::Values::default();
    old[0] = Some(5.0);
    site.app.store.add_minute(60_000, old).await.unwrap();
    site.app.store.add_minute(180_000, old).await.unwrap();
    site.app.hub.collect(150_000);
    site.app.hub.collect(152_000);
    let path = "/api/metrics?name=cpu&from=0&to=152000";
    let (_, body) = site.send(request("GET", path, &cookie, "")).await;
    assert_eq!(body["points"], json!([[60_000, 5.0], [150_000, null]]));
    let path = "/api/metrics?name=nope&from=0&to=1";
    let (parts, body) = site.send(request("GET", path, &cookie, "")).await;
    assert_eq!(parts.status, StatusCode::NOT_FOUND);
    assert_eq!(body["field"], "name");
}

#[tokio::test]
async fn long_history_comes_by_quarters_and_by_days() {
    const HOUR: u64 = 3_600_000;
    let site = Site::new();
    let cookie = site.cookie("alex").await;
    let get = async |path: &str| {
        let (parts, body) = site.send(request("GET", path, &cookie, "")).await;
        (parts.status, body)
    };
    let start = now() / (24 * HOUR) * 24 * HOUR - 48 * HOUR;
    let mut one = crate::hub::Values::default();
    for (at, value) in [(0, 10.0), (60_000, 20.0), (47 * HOUR, 40.0)] {
        one[0] = Some(value);
        site.app.store.add_minute(start + at, one).await.unwrap();
    }
    let end = start + 48 * HOUR;
    let path = |from| format!("/api/metrics?name=cpu&from={from}&to={end}");
    let last = json!([start + 47 * HOUR, 40.0]);
    let (_, body) = get(&path(start)).await;
    assert_eq!(body["points"], json!([[start, 15.0], last]));
    // For a day there are minutes
    site.app.hub.collect(end - 1000);
    let (_, body) = get(&path(start + 24 * HOUR)).await;
    assert_eq!(body["points"], json!([last, [end - 1000, null]]));
    let day = start / (24 * HOUR);
    let (_, body) = get("/api/days?name=cpu").await;
    assert_eq!(body["points"], json!([[day, 15.0], [day + 1, 40.0]]));
    let (_, body) = get(&format!("/api/days?name=cpu&ahead={}", 2 * HOUR)).await;
    assert_eq!(body["points"], json!([[day, 15.0], [day + 2, 40.0]]));
    assert_eq!(get("/api/days?name=x").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn what_ran_when_is_written_down() {
    let site = Site::new();
    let cookie = site.cookie("alex").await;
    let films = |state: &str| vec![("films".to_string(), state.to_string())];
    for (at, state) in [(1000, "running"), (2000, "failed"), (3000, "running")] {
        let store = &site.app.store;
        store
            .add_states("containers", at, films(state))
            .await
            .unwrap();
    }
    let path = "/api/states?of=containers&from=2500";
    let (_, body) = site.send(request("GET", path, &cookie, "")).await;
    let changes = json!([[2000, "failed"], [3000, "running"]]);
    assert_eq!(
        body["things"],
        json!([{ "name": "films", "changes": changes }])
    );
    let path = "/api/states?of=people&from=0";
    assert_eq!(site.status("GET", path, &cookie).await, 404);
}

/// Names of open files can say a lot about someone, so not everybody sees them.
#[tokio::test]
async fn open_files_are_for_people_who_manage_the_server() {
    let site = Site::new();
    let cookie = site.cookie("alex").await;
    let answer_rights = |listener: UnixListener, sure: bool| async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let answer = json!({ "answer": "rights", "root": false, "docker": false, "no_sudo": null,
            "sudo_is_sure": sure });
        let mut line = String::new();
        BufReader::new(&mut stream)
            .read_line(&mut line)
            .await
            .unwrap();
        stream
            .write_all(answer.to_string().as_bytes())
            .await
            .unwrap();
    };
    let act = site.dir.join("7-act.sock");
    let ask = || site.send(request("GET", "/api/shares/files", &cookie, ""));
    let (_, (parts, _)) = tokio::join!(
        answer_rights(UnixListener::bind(&act).unwrap(), false),
        ask()
    );
    assert_eq!(parts.status, StatusCode::FORBIDDEN);
    fs::remove_file(&act).unwrap();
    let watcher = UnixListener::bind(site.dir.join("watch.sock")).unwrap();
    let watch = async {
        let (mut stream, _) = watcher.accept().await.unwrap();
        let mut line = String::new();
        BufReader::new(&mut stream)
            .read_line(&mut line)
            .await
            .unwrap();
        assert_eq!(line.trim(), r#"{"look":"open_files"}"#);
        let answer = json!({ "answer": "found", "details": { "films": ["a.mkv"] } });
        stream
            .write_all(format!("{answer}\n").as_bytes())
            .await
            .unwrap();
    };
    let rights = answer_rights(UnixListener::bind(&act).unwrap(), true);
    let (_, (), (parts, body)) = tokio::join!(rights, watch, ask());
    assert_eq!(parts.status, StatusCode::OK);
    assert_eq!(body["files"], json!({ "films": ["a.mkv"] }));
}

#[tokio::test]
async fn sign_in_and_live_readings_work_without_the_database() {
    let site = Site::new();
    fs::create_dir(site.dir.join("mainlib.db")).unwrap();
    let cookie = site.cookie("alex").await;
    assert_eq!(
        site.status("GET", "/api/capabilities", &cookie).await,
        StatusCode::OK
    );
    assert_eq!(
        site.status("GET", "/api/log", &cookie).await,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let notices = site.app.notices();
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0]["text"]
            .as_str()
            .unwrap()
            .contains("not being saved")
    );
}

#[tokio::test]
async fn notices_name_the_line_of_a_mistake_in_the_settings() {
    let site = Site::new();
    let cookie = site.cookie("alex").await;
    assert!(site.app.notices().is_empty());
    fs::write(site.dir.join("config.yaml"), format!("{SETTINGS}oops: 1\n")).unwrap();
    site.app.config.refresh();
    assert!(
        site.app.notices()[0]["detail"]
            .as_str()
            .unwrap()
            .contains("ine 4")
    );
    assert_eq!(
        site.status("GET", "/api/log", &cookie).await,
        StatusCode::OK
    );

    // Taking someone off the list signs them out at once.
    fs::write(site.dir.join("config.yaml"), SETTINGS.replace("alex, ", "")).unwrap();
    site.app.config.refresh();
    assert_eq!(
        site.status("GET", "/api/log", &cookie).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn forms_with_the_wrong_shape_are_refused() {
    let site = Site::new();
    for body in [
        "",
        "{}",
        r#"{"user":"alex"}"#,
        r#"{"user":"a","password":"b","root":true}"#,
    ] {
        let (parts, _) = site.send(request("POST", "/api/login", "", body)).await;
        assert_eq!(parts.status, StatusCode::BAD_REQUEST, "{body}");
    }
    let (parts, _) = site.login("alex", &"x".repeat(20_000)).await;
    assert_eq!(parts.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn every_minute_is_averaged_once_even_after_the_clock_is_set_back() {
    let site = Site::new();
    let source = |site: &Site, at, saved_to| {
        let app = site.app.clone();
        async move { save_minute(&app, saved_to, at).await }
    };
    assert_eq!(minute(179_999), 120_000);
    site.app.hub.collect(121_000);
    assert_eq!(source(&site, 179_000, 120_000).await, 120_000);
    let mut five = crate::hub::Values::default();
    five[0] = Some(5.0);
    site.app.store.add_minute(120_000, five).await.unwrap();
    // Nothing was measured, so the saved value stays.
    assert_eq!(source(&site, 180_500, 120_000).await, 180_000);
    let saved = site.app.store.history("cpu", 0, 999_999).await.unwrap();
    assert_eq!(saved, [(120_000, 5.0)]);
    assert_eq!(source(&site, 61_000, 180_000).await, 60_000);
}

/// Opens the event stream over a real connection, without HTTPS.
async fn stream(site: &Site, cookie: &str, since: u64) -> tokio::net::TcpStream {
    live(site, cookie, &format!("events?since={since}")).await
}

async fn live(site: &Site, cookie: &str, path: &str) -> tokio::net::TcpStream {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let service = router(site.app.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, service).await });
    let mut socket = tokio::net::TcpStream::connect(address).await.unwrap();
    let request = format!(
        "GET /api/{path} HTTP/1.1\r\nHost: {HOST}\r\nOrigin: https://{HOST}\r\n\
         Cookie: {cookie}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    );
    socket.write_all(request.as_bytes()).await.unwrap();
    socket
}

#[tokio::test]
async fn a_log_reaches_the_page_line_by_line() {
    let site = Site::new();
    let refused = read_until(&mut live(&site, "", "logs?of=all").await, "\r\n\r\n").await;
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    let cookie = site.cookie("alex").await;
    for (path, status) in [
        ("/api/logs?of=all", StatusCode::UPGRADE_REQUIRED),
        ("/api/logs?of=../x", StatusCode::BAD_REQUEST),
        ("/api/logs?of=service:-x", StatusCode::BAD_REQUEST),
    ] {
        assert_eq!(site.status("GET", path, &cookie).await, status, "{path}");
    }

    // The logs of containers come from the watcher.
    let watcher = UnixListener::bind(site.dir.join("watch.sock")).unwrap();
    let mut page = live(&site, &cookie, "logs?of=container:films").await;
    let (mut stream, _) = watcher.accept().await.unwrap();
    let mut asked = String::new();
    let mut reader = BufReader::new(&mut stream);
    reader.read_line(&mut asked).await.unwrap();
    assert_eq!(asked.trim(), r#"{"log":{"container":"films","lines":300}}"#);
    let lines = b"{\"at\":1,\"text\":\"one\"}\n{\"at\":2,\"text\":\"two\"}\n{\"at\":3,";
    stream.write_all(lines).await.unwrap();
    let both = r#"[{"at":1,"text":"one"},{"at":2,"text":"two"}]"#;
    read_until(&mut page, both).await;
    stream.write_all(b"\"text\":\"half\"}\n").await.unwrap();
    read_until(&mut page, r#"[{"at":3,"text":"half"}]"#).await;
    // When the page closes, so does the connection to the watcher.
    drop(page);
    let mut rest = [0; 1];
    let read = tokio::io::AsyncReadExt::read(&mut stream, &mut rest);
    let end = tokio::time::timeout(Duration::from_secs(5), read).await;
    assert_eq!(end.unwrap().unwrap(), 0);

    // Someone who could not read them on the server cannot read them here.
    let sam = site.cookie("sam").await;
    let mut page = live(&site, &sam, "logs?of=container:films").await;
    read_until(&mut page, "group docker").await;
    let asked = tokio::time::timeout(Duration::from_millis(200), watcher.accept()).await;
    assert!(asked.is_err(), "the watcher was asked all the same");

    // The journal comes from the session process, which is not there now.
    let mut page = live(&site, &cookie, "logs?of=service:ssh").await;
    read_until(&mut page, "cannot be reached").await;
}

#[tokio::test]
async fn only_so_many_logs_are_followed_at_once() {
    let site = Site::new();
    let cookie = site.cookie("alex").await;
    let all = u32::try_from(defaults::LOGS_AT_ONCE).unwrap();
    let room = site.app.logs.clone().acquire_many_owned(all).await;
    let mut page = live(&site, &cookie, "logs?of=container:films").await;
    let answer = read_until(&mut page, "\r\n\r\n").await;
    assert!(answer.starts_with("HTTP/1.1 429"), "{answer}");
    drop(room);
    let mut page = live(&site, &cookie, "logs?of=container:films").await;
    let answer = read_until(&mut page, "\r\n\r\n").await;
    assert!(answer.starts_with("HTTP/1.1 101"), "{answer}");
}

/// Reads until `text` arrives, and returns everything read. Fails after five seconds.
async fn read_until(socket: &mut tokio::net::TcpStream, text: &str) -> String {
    use tokio::io::AsyncReadExt;
    let mut all = Vec::new();
    let reading = async {
        while !String::from_utf8_lossy(&all).contains(text) {
            assert_ne!(socket.read_buf(&mut all).await.unwrap(), 0, "closed early");
        }
    };
    let done = tokio::time::timeout(Duration::from_secs(5), reading).await;
    let all = String::from_utf8_lossy(&all).into_owned();
    assert!(done.is_ok(), "no {text} in {all}");
    all
}

#[tokio::test]
async fn the_event_stream_sends_readings_until_the_session_ends() {
    let site = Site::new();
    let refused = read_until(&mut stream(&site, "", 0).await, "\r\n\r\n").await;
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");

    let cookie = site.cookie("alex").await;
    site.app.hub.collect(1_000);
    site.app.hub.collect(3_000);
    let mut socket = stream(&site, &cookie, 1_000).await;
    let first = read_until(&mut socket, r#""type":"state""#).await;
    assert!(first.contains(r#""at":[3000]"#), "{first}");
    assert_eq!(first.matches(r#""type":"state""#).count(), 1);

    site.app.hub.collect(5_000);
    let live = read_until(&mut socket, r#""seq":5000"#).await;
    assert!(live.contains(r#""type":"reading""#), "{live}");
    assert!(
        !live.contains(r#""type":"state""#),
        "nothing changed: {live}"
    );

    // The server's clock is set back.
    site.app.hub.collect(2_000);
    let again = read_until(&mut socket, r#""seq":2000"#).await;
    assert!(again.contains(r#""again":true"#), "{again}");
    site.app.hub.collect(4_000);
    read_until(&mut socket, r#""seq":4000"#).await;

    site.status("POST", "/api/logout", &cookie).await;
    site.app.hub.collect(6_000);
    read_until(&mut socket, r#""type":"ended""#).await;
}

#[tokio::test]
async fn the_helper_hears_about_settings_that_work() {
    let site = Site::without_helper();
    let listener = UnixListener::bind(site.dir.join("helper.sock")).unwrap();
    tokio::spawn(share_settings(site.app.clone()));
    let asked = tokio::time::timeout(Duration::from_secs(5), async {
        for time in 0..2 {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut line = String::new();
            let mut reader = BufReader::new(&mut stream);
            reader.read_line(&mut line).await.unwrap();
            assert_eq!(line.trim(), r#"{"request":"keep_settings"}"#);
            stream.write_all(br#"{"answer":"kept"}"#).await.unwrap();
            if time == 0 {
                let changed = SETTINGS.replace("sam", "samantha");
                fs::write(site.dir.join("config.yaml"), changed).unwrap();
                site.app.config.refresh();
            }
        }
    });
    asked.await.unwrap();
}

/// A session process for user 7, the way systemd would start it, but as whoever runs the test.
fn start_files(site: &Site) -> PathBuf {
    let home = temp_dir();
    let files = crate::dashboards::files::Files::new(&home);
    let listener = std::os::unix::net::UnixListener::bind(site.dir.join("7.sock")).unwrap();
    std::thread::spawn(move || crate::session::serve(&listener, &files));
    home
}

#[tokio::test]
async fn dashboards_are_added_changed_and_deleted() {
    let site = Site::new();
    let home = start_files(&site);
    let cookie = site.cookie("alex").await;
    let send = async |method, path: &str, body: Value| {
        let (parts, answer) = site
            .send(request(method, path, &cookie, &body.to_string()))
            .await;
        (parts.status.as_u16(), answer)
    };
    let (status, list) = send("GET", "/api/dashboards", Value::Null).await;
    assert_eq!((status, &list["ok"]), (200, &json!(true)));
    assert_eq!(list["dashboards"][0]["name"], "Overview");

    let layout = json!({ "do": "arrange", "name": "Mine", "layout": { "type": "audit" } });
    let (_, made) = send("POST", "/api/yaml", layout).await;
    let new = json!({ "text": made["text"] });
    let (status, mine) = send("POST", "/api/dashboards", new).await;
    assert_eq!((status, &mine["id"]), (200, &json!("mine")));
    let change = json!({ "version": mine["version"], "text": "name: Ours\nlayout:\n" });
    let (status, _) = send("PUT", "/api/dashboards/mine", change.clone()).await;
    assert_eq!(status, 200);
    let (status, answer) = send("PUT", "/api/dashboards/mine", change).await;
    assert_eq!(status, 409, "{answer}");
    let (_, ours) = send("GET", "/api/dashboards/mine", Value::Null).await;
    assert_eq!(ours["name"], "Ours");
    let bad = json!({ "version": ours["version"], "text": "name: Ours\nlayout: {type: x}\n" });
    let (status, answer) = send("PUT", "/api/dashboards/mine", bad).await;
    assert_eq!((status, &answer["line"]), (422, &json!(2)), "{answer}");

    let (status, _) = send("POST", "/api/themes", json!({ "text": "name: Sea\n" })).await;
    assert_eq!(status, 200);
    let choices = json!({ "tabs": ["mine"], "theme": "sea" });
    let (_, list) = send("PUT", "/api/choices", choices).await;
    assert_eq!(list["dashboards"][0]["id"], "mine");
    assert_eq!(list["theme"]["name"], "Sea");
    let (_, list) = send("PUT", "/api/choices", json!({ "tabs": [] })).await;
    assert_eq!(
        list["theme"]["name"], "Sea",
        "nothing was said about the theme"
    );
    let (_, list) = send("PUT", "/api/choices", json!({ "theme": null })).await;
    assert_eq!(list["theme"], Value::Null);

    assert_eq!(
        send("DELETE", "/api/dashboards/mine", Value::Null).await.0,
        200
    );
    assert_eq!(
        send("GET", "/api/dashboards/mine", Value::Null).await.0,
        404
    );
    let (_, list) = send("GET", "/api/dashboards", Value::Null).await;
    let others = &list["dashboards"].as_array().unwrap()[1..];
    assert_eq!(others.len(), 6);
    for one in others {
        let address = format!("/api/dashboards/{}", one["id"].as_str().unwrap());
        assert_eq!(send("DELETE", &address, Value::Null).await.0, 200);
    }
    assert_eq!(
        send("DELETE", "/api/dashboards/overview", Value::Null)
            .await
            .0,
        400
    );
    assert!(
        home.join(".config/mainlib/dashboards/overview.yaml")
            .exists()
    );

    let (_, log) = send("GET", "/api/log", Value::Null).await;
    let log = log["lines"].to_string();
    for (action, times) in [
        ("add a dashboard", 1),
        ("change a dashboard", 1),
        ("delete a dashboard", 7),
        ("add a theme", 1),
    ] {
        assert_eq!(log.matches(action).count(), times, "{action} in {log}");
    }

    let (status, list) = send("POST", "/api/pages", Value::Null).await;
    assert_eq!((status, &list["added"]), (200, &json!(6)));
    let (_, log) = send("GET", "/api/log", Value::Null).await;
    assert!(log.to_string().contains("all that came with the program"));
}

#[tokio::test]
async fn without_a_session_process_the_overview_is_still_there() {
    let site = Site::new();
    let cookie = site.cookie("alex").await;
    let (parts, answer) = site
        .send(request("GET", "/api/dashboards", &cookie, ""))
        .await;
    assert_eq!(parts.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(answer["unreachable"], true);
    assert_eq!(answer["overview"]["name"], "Overview");
    assert!(answer["overview"]["layout"]["rows"].is_array());
    let (_, schema) = site.send(request("GET", "/api/schema", &cookie, "")).await;
    assert_eq!(schema["tiles"][0]["name"], "stat");
    assert_eq!(schema["metrics"], json!(METRICS));
}

#[tokio::test]
async fn session_processes_end_when_the_last_session_does() {
    let site = Site::without_helper();
    let listener = UnixListener::bind(site.dir.join("helper.sock")).unwrap();
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut line = String::new();
            let mut reader = BufReader::new(&mut stream);
            reader.read_line(&mut line).await.unwrap();
            let request: Value = serde_json::from_str(&line).unwrap();
            let answer = if request["request"] == "sign_in" {
                json!({ "answer": "signed_in", "user": request["user"], "uid": 7 })
            } else {
                tell.send(request).unwrap();
                json!({ "answer": "ended" })
            };
            let answer = answer.to_string();
            stream.write_all(answer.as_bytes()).await.unwrap();
        }
    });
    tokio::spawn(end_sessions(site.app.clone()));
    let first = told.recv().await.unwrap();
    assert_eq!(first, json!({ "request": "end_session", "uid": null }));
    let one = site.cookie("alex").await;
    let two = site.cookie("alex").await;
    site.status("POST", "/api/logout", &one).await;
    let early = tokio::time::timeout(Duration::from_millis(1500), told.recv()).await;
    assert!(
        early.is_err(),
        "ended while someone is signed in: {early:?}"
    );
    site.status("POST", "/api/logout", &two).await;
    let last = told.recv().await.unwrap();
    assert_eq!(last, json!({ "request": "end_session", "uid": 7 }));
}

#[tokio::test]
async fn a_session_process_is_ended_even_if_nobody_waited_for_the_sign_in() {
    let site = Site::without_helper();
    let listener = UnixListener::bind(site.dir.join("helper.sock")).unwrap();
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut tries = 0;
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut line = String::new();
            let mut reader = BufReader::new(&mut stream);
            reader.read_line(&mut line).await.unwrap();
            let request: Value = serde_json::from_str(&line).unwrap();
            let answer = if request["request"] == "sign_in" {
                tokio::time::sleep(Duration::from_millis(300)).await;
                json!({ "answer": "signed_in", "user": request["user"], "uid": 7 })
            } else {
                tries += 1;
                tell.send(request).unwrap();
                match tries {
                    1 => json!({ "answer": "refused", "reason": "systemctl failed" }),
                    _ => json!({ "answer": "ended" }),
                }
            };
            let _ = stream.write_all(answer.to_string().as_bytes()).await;
        }
    });
    // The browser gives up before the answer
    let given_up = tokio::time::timeout(Duration::from_millis(100), site.login("alex", "x")).await;
    assert!(given_up.is_err());
    let started = async |is: &dyn Fn(&std::collections::BTreeSet<u32>) -> bool| {
        for _ in 0..500 {
            if is(&site.app.started.lock().unwrap()) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        false
    };
    assert!(started(&|uids| uids.contains(&7)).await);
    site.app.sessions.end_all_of("alex");
    tokio::spawn(end_sessions(site.app.clone()));
    // The first try fails, and it tries again
    for _ in 0..2 {
        let request = told.recv().await.unwrap();
        assert_eq!(request, json!({ "request": "end_session", "uid": 7 }));
    }
    assert!(started(&|uids| uids.is_empty()).await);
}
