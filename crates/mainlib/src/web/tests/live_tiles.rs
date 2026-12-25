use super::*;

struct Tile<'a> {
    site: &'a Site,
    cookie: String,
    token: String,
}

impl<'a> Tile<'a> {
    async fn open(site: &'a Site, user: &str, style: &str) -> Self {
        let cookie = site.cookie(user).await;
        let mut tile = Self {
            site,
            cookie,
            token: String::new(),
        };
        let (status, about) = tile.person("POST", "", json!({ "style": style })).await;
        assert_eq!((status, &about["style"]), (200, &json!(style)));
        tile.token = about["token"].as_str().unwrap().into();
        tile
    }

    async fn person(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let path = format!("/api/live/ci{path}");
        let sent = request(method, &path, &self.cookie, &body.to_string());
        let (parts, answer) = self.site.send(sent).await;
        (parts.status.as_u16(), answer)
    }

    /// What a script elsewhere sends: no cookie, and not from a page.
    async fn webhook(&self, method: &str, path: &str, body: &str) -> (u16, Value) {
        let mut sent = request(method, path, "", body);
        sent.headers_mut().remove(header::ORIGIN);
        sent.headers_mut().remove(header::COOKIE);
        let bearer = format!("Bearer {}", self.token);
        let sent = with_header(sent, header::AUTHORIZATION, &bearer);
        let (parts, answer) = self.site.send(sent).await;
        (parts.status.as_u16(), answer)
    }

    async fn patch(&self, body: Value) -> (u16, Value) {
        self.webhook("PATCH", "/api/tiles/ci", &body.to_string())
            .await
    }

    async fn read(&self) -> Value {
        self.webhook("GET", "/api/tiles/ci", "").await.1
    }
}

#[tokio::test]
async fn a_token_fills_its_own_tile_and_nothing_else() {
    let site = Site::new();
    let tile = Tile::open(&site, "alex", "number").await;
    let sent = json!({ "value": 4, "unit": "jobs" });
    assert_eq!(tile.patch(sent).await, (200, json!({ "ok": true })));
    tile.patch(json!({ "value": 5 })).await;
    let read = tile.read().await;
    assert_eq!(
        (&read["data"], &read["kind"]),
        (&json!({ "value": 5, "unit": "jobs" }), &json!("number"))
    );
    let put = tile.webhook("PUT", "/api/tiles/ci", r#"{"value":6}"#).await;
    assert_eq!(put.0, 200);
    assert_eq!(tile.read().await["data"], json!({ "value": 6 }));

    let (status, wrong) = tile.patch(json!({ "values": 5 })).await;
    assert_eq!((status, &wrong["field"]), (422, &json!("values")));
    for bad in ["[1]", "{", ""] {
        assert_eq!(tile.webhook("PATCH", "/api/tiles/ci", bad).await.0, 400);
    }
    let large = json!({ "title": "x".repeat(defaults::MAX_LIVE_UPDATE) });
    let (status, answer) = tile.patch(large).await;
    assert_eq!((status, &answer["ok"]), (413, &json!(false)));

    // The same address of someone else is another tile.
    let sam = Tile::open(&site, "sam", "text").await;
    assert_ne!(sam.token, tile.token);
    assert_eq!(sam.read().await["data"], json!({}));
    assert_eq!(
        tile.webhook("GET", "/api/tiles/other", "{}").await.0,
        403,
        "another address"
    );
    for path in ["/api/account", "/api/live/ci/page"] {
        assert_eq!(tile.webhook("GET", path, "").await.0, 401, "{path}");
    }
    let commands = tile.webhook("POST", "/api/commands", r#"{"text":"state"}"#);
    assert_eq!(commands.await.0, 401);

    let (_, new) = tile.person("POST", "/token", Value::Null).await;
    assert_eq!(tile.patch(json!({ "value": 1 })).await.0, 401);
    let token = new["token"].as_str().unwrap().into();
    let tile = Tile { token, ..tile };
    assert_eq!(tile.patch(json!({ "value": 1 })).await.0, 200);
    let log = json!(site.app.store.log_for("alex", 10).await.unwrap()).to_string();
    assert!(log.contains("replace the token of a tile"), "{log}");
    // Whoever may no longer sign in cannot be reached by a token either.
    let without = SETTINGS.replace("alex, ", "");
    fs::write(site.dir.join("config.yaml"), without).unwrap();
    site.app.config.refresh();
    assert_eq!(tile.patch(json!({ "value": 1 })).await.0, 401);
}

#[tokio::test]
async fn a_tile_takes_only_so_much() {
    let site = Site::new();
    let tile = Tile::open(&site, "alex", "text").await;
    let half = "x".repeat(defaults::MAX_LIVE_UPDATE - 200);
    for i in 0..3 {
        let link = json!({ "links": [{ "id": i.to_string(), "label": half }] });
        assert_eq!(tile.patch(link).await.0, 200);
    }
    let (status, full) = tile.patch(json!({ "text": half, "title": "full" })).await;
    assert_eq!(status, 200, "{full}");
    let link = json!({ "links": [{ "id": "4", "label": half }] });
    let (status, full) = tile.patch(link).await;
    assert_eq!(status, 413);
    assert!(full["error"].as_str().unwrap().contains("full"));
    assert_eq!(tile.read().await["data"]["title"], "full");
    for _ in 5..defaults::LIVE_UPDATES {
        tile.patch(json!({ "status": "sleeping" })).await;
    }
    let (status, many) = tile.patch(json!({ "title": "x" })).await;
    assert_eq!((status, &many["wait"]), (429, &json!(10)));

    for i in 1..defaults::MOST_LIVE_TILES {
        let address = format!("t{i}");
        let made = live::push(&site.app, "alex", &address, Some("text"), b"{}", false);
        made.await.unwrap();
    }
    let push = |address, style| live::push(&site.app, "alex", address, style, b"{}", false);
    assert!(push("one-more", Some("text")).await.is_err());
    live::forget(&site.app, "alex", "t1").await.unwrap();
    assert!(push("Not Good", Some("text")).await.is_err());
    assert!(push("one-more", None).await.is_err(), "it needs a style");
    push("one-more", Some("text")).await.unwrap();
    assert!(push("one-more", Some("table")).await.is_err());
    assert!(live::forget(&site.app, "sam", "t2").await.is_err());
}

#[tokio::test]
async fn a_question_is_answered_once() {
    let site = Site::new();
    let tile = Tile::open(&site, "alex", "agent").await;
    let asked = json!({
        "title": "Move", "status": "blocked",
        "questions": [{ "id": "drop", "text": "Drop it?", "options": ["Keep it", "Drop it"] }],
    });
    tile.patch(asked).await;
    let answer = |option: usize| {
        tile.person(
            "POST",
            "/answer",
            json!({ "question": "drop", "option": option }),
        )
    };
    assert_eq!(answer(2).await.0, 400);
    assert_eq!(answer(1).await.1["answer"], "Drop it");
    assert_eq!(answer(0).await.0, 409);
    let question = tile.read().await["data"]["questions"][0].clone();
    assert_eq!(
        (&question["answer"], &question["by"]),
        (&json!("Drop it"), &json!("alex"))
    );
    let log = json!(site.app.store.log_for("alex", 10).await.unwrap()).to_string();
    assert!(log.contains("ci: Drop it"), "{log}");
}

#[tokio::test]
async fn another_style_starts_again_only_when_asked() {
    let site = Site::new();
    let tile = Tile::open(&site, "alex", "text").await;
    // Nothing was sent yet, so nothing is lost.
    let table = json!({ "style": "table" });
    let (_, about) = tile.person("POST", "", table).await;
    assert_eq!(
        (&about["style"], &about["token"]),
        (&json!("table"), &json!(tile.token))
    );
    tile.patch(json!({ "columns": ["A"], "status": "done" }))
        .await;
    assert!(tile.read().await["ended"].is_u64());
    let (_, about) = tile.person("POST", "", json!({ "style": "text" })).await;
    assert_eq!(about["style"], "table");
    let again = json!({ "style": "text", "again": true });
    let (_, about) = tile.person("POST", "", again).await;
    assert_eq!(
        (&about["style"], &about["token"]),
        (&json!("text"), &json!(tile.token))
    );
    let read = tile.read().await;
    assert_eq!((&read["data"], &read["ended"]), (&json!({}), &Value::Null));
    let bad = tile.person("POST", "", json!({ "style": "song" })).await;
    assert_eq!((bad.0, &bad.1["field"]), (400, &json!("style")));
}

#[tokio::test]
async fn pages_hear_of_what_changed_and_a_restart_keeps_it() {
    let site = Site::new();
    let tile = Tile::open(&site, "alex", "text").await;
    let mut known = live::Known::new();
    let lives = &site.app.lives;
    let first = lives.changes("alex", &mut known).unwrap();
    assert_eq!(first["ci"]["updated"], Value::Null);
    assert!(!first.to_string().contains("dt_"), "never the token");
    assert_eq!(lives.changes("alex", &mut known), None);
    assert_eq!(lives.changes("sam", &mut live::Known::new()), None);
    let mut socket = stream(&site, &tile.cookie, 0).await;
    let heard = read_until(&mut socket, r#""topic":"live""#).await;
    assert!(heard.contains(r#""ci""#));
    tile.person("POST", "/send", json!({ "text": "Hello" }))
        .await;
    read_until(&mut socket, r#""text":"Hello""#).await;
    let news = lives.changes("alex", &mut known).unwrap();
    assert_eq!(news["ci"]["data"]["text"], "Hello");
    tile.person("PUT", "/send", json!({ "title": "New" })).await;
    assert_eq!(tile.read().await["data"], json!({ "title": "New" }));

    // An older version that arrives late does not count.
    let store = &site.app.store;
    store
        .save_live("alex", "ci", "old".into(), 1)
        .await
        .unwrap();
    let again = Site {
        app: App::new(
            LiveConfig::load(&site.dir.join("config.yaml"), &site.dir).unwrap(),
            Store::new(&site.dir),
            Hub::start(vec![]),
            Ways {
                helper: HelperClient {
                    socket: site.dir.join("helper.sock"),
                },
                files: SessionClient {
                    folder: site.dir.clone(),
                },
                watcher: site.dir.join("watch.sock"),
                groups_of: |_| vec![],
            },
            System {
                hostname: "box".into(),
                ..System::default()
            },
            Plugins::load(places(&site.dir)),
        ),
        dir: site.dir.clone(),
    };
    live::load(again.app.clone()).await;
    let tile = Tile {
        site: &again,
        ..tile
    };
    assert_eq!(tile.read().await["data"], json!({ "title": "New" }));

    live::forget(&site.app, "alex", "ci").await.unwrap();
    let gone = lives.changes("alex", &mut known);
    assert_eq!(gone, Some(json!({ "ci": null })));
    assert!(store.lives().await.unwrap().is_empty());
}

#[tokio::test]
async fn its_own_html_is_shut_in() {
    let site = Site::new();
    let tile = Tile::open(&site, "alex", "html").await;
    tile.patch(json!({ "html": "<b>Mine</b>" })).await;
    let sent = request("GET", "/api/live/ci/page", &tile.cookie, "");
    let response = router(site.app.clone()).oneshot(sent).await.unwrap();
    let policy = response.headers()[header::CONTENT_SECURITY_POLICY].to_str();
    assert!(
        policy
            .unwrap()
            .starts_with("sandbox allow-scripts; default-src 'none';")
    );
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert!(text.starts_with("<!doctype html>") && text.ends_with("<b>Mine</b>"));
}

#[tokio::test]
async fn nothing_of_a_tile_is_open_without_signing_in() {
    let site = Site::new();
    for (method, path, body) in [
        ("POST", "", r#"{"style":"text"}"#),
        ("POST", "/token", ""),
        ("POST", "/send", "{}"),
        ("PUT", "/send", "{}"),
        ("POST", "/answer", r#"{"question":"a","option":0}"#),
        ("POST", "/run", r#"{"style":"text"}"#),
        ("GET", "/page", ""),
    ] {
        let path = format!("/api/live/ci{path}");
        let sent = request(method, &path, "__Host-mainlib=guess", body);
        assert_eq!(site.send(sent).await.0.status, 401, "{method} {path}");
    }
    for method in ["GET", "PATCH", "PUT"] {
        assert_eq!(site.status(method, "/api/tiles/ci", "").await, 401);
    }
    assert!(site.app.lives.read("alex", "ci").is_err());
}
