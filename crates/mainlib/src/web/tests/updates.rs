//! The updates that wait, on the page and for agents. The package manager is a stand-in.

use super::*;
use crate::sources::{Reading, Source};

struct Waiting;

impl Source for Waiting {
    fn name(&self) -> &'static str {
        "updates"
    }
    fn metrics(&self) -> &'static [&'static str] {
        &[]
    }
    fn read(&mut self) -> Result<Reading, String> {
        let one = |name: &str, security| json!({ "name": name, "new": "2", "security": security });
        Ok(Reading::Ready {
            values: vec![],
            details: json!({ "manager": "made", "install": "sudo made up",
                "packages": [one("nano", true), one("zlib", false)],
                "restart": { "needed": false } }),
        })
    }
}

async fn site() -> Site {
    let mut site = Site::new();
    let app = Arc::get_mut(&mut site.app).unwrap();
    app.hub = Hub::start(vec![Box::new(Waiting)]);
    while app.hub.states(now())["updates"].details.is_null() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    site
}

fn know(site: &Site, version: &str, notes: Option<&str>) {
    let key = ("nano".to_string(), version.to_string());
    let mut known = site.app.notes.known.lock().unwrap();
    known.insert(key, notes.map(str::to_string));
}

#[tokio::test]
async fn notes_are_only_for_packages_that_wait() {
    let site = site().await;
    let cookie = site.cookie("alex").await;
    let ask = async |name: &str| {
        let path = format!("/api/updates/notes?name={name}");
        let (parts, answer) = site.send(request("GET", &path, &cookie, "")).await;
        (parts.status.as_u16(), answer)
    };
    // The notes of another version are not taken for these.
    know(&site, "1", Some("old"));
    let (status, answer) = ask("nano").await;
    assert_eq!(status, 503, "{answer}");
    let answer = answer.to_string();
    assert!(
        answer.contains("this package manager is not known"),
        "{answer}"
    );
    know(&site, "2", Some("Fixes a crash."));
    let (status, answer) = ask("nano").await;
    assert_eq!((status, &answer["notes"]), (200, &json!("Fixes a crash.")));
    know(&site, "2", None);
    let (status, answer) = ask("nano").await;
    assert_eq!((status, &answer["notes"]), (200, &Value::Null));
    for name in ["bash", "--help", ""] {
        assert_eq!(ask(name).await.0, 404, "{name}");
    }
}

#[tokio::test]
async fn an_agent_gets_the_package_even_without_its_notes() {
    let site = site().await;
    let cookie = site.cookie("alex").await;
    let ask = async || {
        let sent = request(
            "POST",
            "/api/commands",
            &cookie,
            r#"{"text":"get update nano"}"#,
        );
        site.send(sent).await.1
    };
    let answer = ask().await;
    assert_eq!(
        (&answer["thing"]["new"], &answer["changes"]),
        (&json!("2"), &Value::Null)
    );
    assert_eq!(answer["changes_error"], "this package manager is not known");
    know(&site, "2", Some("Fixes a crash."));
    let answer = ask().await;
    assert_eq!(answer["changes"], "Fixes a crash.");
    assert!(answer["changes_error"].is_null());
}

#[tokio::test]
async fn the_state_counts_what_waits() {
    let site = site().await;
    let cookie = site.cookie("alex").await;
    let sent = request("POST", "/api/commands", &cookie, r#"{"text":"state"}"#);
    let answer = site.send(sent).await.1;
    let updates = &answer["updates"];
    assert_eq!(
        (&updates["waiting"], &updates["security"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(updates["install"], "sudo made up");

    // Without a package manager there is nothing to say.
    let site = Site::new();
    let cookie = site.cookie("alex").await;
    let sent = request("POST", "/api/commands", &cookie, r#"{"text":"state"}"#);
    assert_eq!(site.send(sent).await.1["updates"], Value::Null);
}
