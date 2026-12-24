//! Plugins as a browser sees them, with a real program on the other side of the socket.

use std::os::unix::net::UnixListener as Listener;

use plugin_kit::{Answer, Caller, Events, Program, Refusal};

use super::*;
use crate::plugins::{
    live::tests::{SETTINGS as FOR_ALEX, put},
    manifest::tests::GOOD,
};

struct Notes(Events);

impl Program for Notes {
    fn answer(&self, caller: &Caller, request: Value) -> Answer {
        match request["do"].as_str() {
            Some("refuse") => Err(Refusal::new("No.").hint("Ask again.")),
            _ => Ok(json!({ "from": caller, "got": request })),
        }
    }

    fn events(&self) -> Option<&Events> {
        Some(&self.0)
    }
}

/// A site with the plugin "notes" for alex, and its program running.
fn with_notes() -> Site {
    let site = Site::new();
    let places = &site.app.plugins.places;
    put(places);
    site.app.plugins.refresh();
    // The stand-in for the helper gives everyone the user number 7
    let socket = places.socket_of("notes", 7);
    fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let listener = Listener::bind(socket).unwrap();
    let program = Arc::new(Notes(Events::default()));
    std::thread::spawn(move || plugin_kit::serve(&listener, program));
    site
}

async fn ask(site: &Site, cookie: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let request = request("POST", path, cookie, &body.to_string());
    let (parts, answer) = site.send(request).await;
    (parts.status, answer)
}

#[tokio::test]
async fn requests_reach_the_program_with_the_name_of_the_person() {
    let site = with_notes();
    let cookie = site.cookie("alex").await;
    let path = "/api/plugins/notes/ask";
    let body = json!({ "request": { "read": "all" } });
    let (status, answer) = ask(&site, &cookie, path, body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        answer["from"],
        json!({ "user": "alex", "by": { "kind": "person", "name": "alex" } })
    );
    assert_eq!(answer["got"]["read"], "all");
    // A page cannot say who is asking
    let forged = json!({ "request": {}, "user": "root" });
    assert!(ask(&site, &cookie, path, forged).await.0.is_client_error());

    let sams = site.cookie("sam").await;
    let body = json!({ "request": {} });
    let (status, _) = ask(&site, &sams, path, body.clone()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = ask(&site, "", path, body).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn what_changes_something_is_in_the_action_log() {
    let site = with_notes();
    let cookie = site.cookie("alex").await;
    let path = "/api/plugins/notes/ask";
    for request in [
        json!({ "read": "all" }),
        json!({ "do": "add <b>", "id": "n1" }),
        json!({ "do": "refuse" }),
    ] {
        ask(&site, &cookie, path, json!({ "request": request })).await;
    }
    let (_, log) = site.send(request("GET", "/api/log", &cookie, "")).await;
    let lines = log["lines"].as_array().unwrap();
    let words = |i: usize| {
        let line = &lines[i];
        ["action", "target", "result"].map(|name| line[name].as_str().unwrap().to_string())
    };
    assert_eq!(words(0), ["Notes: refuse", "", "No."]);
    assert_eq!(words(1), ["Notes: add b", "n1", "ok"]);
    assert_eq!(lines.len(), 3);
}

#[tokio::test]
async fn a_program_that_is_gone_leaves_the_rest_working() {
    let site = Site::new();
    put(&site.app.plugins.places);
    site.app.plugins.refresh();
    let cookie = site.cookie("alex").await;
    let body = json!({ "request": {} });
    let (status, answer) = ask(&site, &cookie, "/api/plugins/notes/ask", body).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(answer["error"], "Notes could not be reached.");
    assert_eq!(
        site.status("GET", "/api/capabilities", &cookie).await,
        StatusCode::OK
    );
    fs::write(site.app.plugins.places.settings_of("notes"), "oops").unwrap();
    site.app.plugins.refresh();
    let notices = json!(site.app.notices()).to_string();
    assert!(notices.contains("The plugin notes has a mistake"));
}

#[tokio::test]
async fn a_tile_is_filled_only_if_that_was_allowed() {
    let site = with_notes();
    let cookie = site.cookie("alex").await;
    let path = "/api/plugins/notes/tile";
    let body = |name: &str| json!({ "tile": name, "settings": { "note": "n1" } });
    let (_, answer) = ask(&site, &cookie, path, body("last")).await;
    assert_eq!(
        answer["got"],
        json!({ "tile": "last", "settings": { "note": "n1" } })
    );
    let (status, _) = ask(&site, &cookie, path, body("other")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let places = &site.app.plugins.places;
    let less = FOR_ALEX.replace("[tiles]", "[]");
    fs::write(places.settings_of("notes"), less).unwrap();
    site.app.plugins.refresh();
    let (status, _) = ask(&site, &cookie, path, body("last")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn pages_of_plugins_are_locked_in() {
    let site = with_notes();
    let get = |path: &'static str| site.send(request("GET", path, "", ""));
    let (page, _) = get("/plugins/notes/index.html").await;
    assert_eq!(page.status, StatusCode::OK);
    let policy = page.headers[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(policy.starts_with("sandbox allow-scripts allow-forms;"));
    assert!(!policy.contains("allow-same-origin") && !policy.contains("connect-src"));
    assert!(policy.contains("frame-ancestors 'self'"));
    assert!(!page.headers.contains_key(header::X_FRAME_OPTIONS));
    assert_eq!(page.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    // Our own page still cannot be put inside another one
    let (ours, _) = get("/").await;
    assert_eq!(ours.headers[header::X_FRAME_OPTIONS], "DENY");

    let places = &site.app.plugins.places;
    fs::write(places.files.join("notes/web/.hidden.js"), "").unwrap();
    fs::write(places.files.join("notes/web/notes.sh"), "").unwrap();
    for (path, kind) in [
        ("/plugins/notes/a.html", "text/html; charset=utf-8"),
        ("/plugins/notes/a.js", "text/javascript; charset=utf-8"),
        ("/plugins/notes/a.css", "text/css; charset=utf-8"),
        ("/plugins/notes/a.json", "application/json"),
        ("/plugins/notes/a.svg", "image/svg+xml"),
        ("/plugins/notes/a.png", "image/png"),
        ("/plugins/notes/a.jpg", "image/jpeg"),
        ("/plugins/notes/a.webp", "image/webp"),
        ("/plugins/notes/a.woff2", "font/woff2"),
    ] {
        let name = path.rsplit('/').next().unwrap();
        fs::write(places.files.join("notes/web").join(name), "").unwrap();
        let (file, _) = get(path).await;
        assert_eq!(file.headers[header::CONTENT_TYPE], kind);
    }
    for path in [
        "/plugins/notes/../plugin.yaml",
        "/plugins/notes/%2e%2e/plugin.yaml",
        "/plugins/notes/..%2fplugin.yaml",
        "/plugins/notes/.hidden.js",
        "/plugins/notes/notes.sh",
        "/plugins/notes/missing.html",
        "/plugins/other/index.html",
    ] {
        assert_eq!(get(path).await.0.status, StatusCode::NOT_FOUND, "{path}");
    }
    let off = FOR_ALEX.replace("on: true", "on: false");
    fs::write(places.settings_of("notes"), off).unwrap();
    site.app.plugins.refresh();
    let (page, _) = get("/plugins/notes/index.html").await;
    assert_eq!(page.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_plugin_without_a_program_only_has_pages() {
    let site = Site::new();
    let places = &site.app.plugins.places;
    put(places);
    let alone = "id: notes\nname: Notes\nabout: Keeps notes\nversion: 1.0.0\napi: 1\ntab: true\n";
    assert_ne!(alone, GOOD);
    fs::write(places.manifest_of("notes"), alone).unwrap();
    site.app.plugins.refresh();
    let cookie = site.cookie("alex").await;
    let body = json!({ "request": {} });
    let (status, answer) = ask(&site, &cookie, "/api/plugins/notes/ask", body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer["error"], "This plugin has no program.");
    let (_, list) = site.send(request("GET", "/api/plugins", &cookie, "")).await;
    assert_eq!(list["plugins"][0]["tab"], true);
}
