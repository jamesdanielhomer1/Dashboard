//! What a signed-in person may do on this server, and for administrators who may sign in and how.

use super::*;
use crate::{act::Rights, people};

const SUDO_GROUPS: [&str; 3] = ["sudo", "wheel", "admin"];

/// Whether someone is surely one of those who manage this server.
pub(super) async fn manages(app: &App, user: &str, rights: Option<&Rights>) -> bool {
    // Unless its rules say no password is needed, sudo tells nobody in advance what they may do.
    // Then one of the groups that usually give sudo decides what is shown here. What someone does
    // is up to sudo alone.
    let user = user.to_string();
    let groups_of = app.ways.groups_of;
    let groups = tokio::task::spawn_blocking(move || groups_of(&user)).await;
    let usual = groups
        .unwrap_or_default()
        .iter()
        .any(|group| SUDO_GROUPS.contains(&&**group));
    rights.is_some_and(|rights| {
        rights.root || rights.no_sudo.is_none() && (rights.sudo_is_sure || usual)
    })
}

pub async fn account(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, false)?;
    let rights = actions::rights(&app, session.uid).await.ok();
    let sudo = manages(&app, &session.user, rights.as_ref()).await;
    let mut answer = json!({
        "ok": true,
        "rights": rights.map(|r| json!({ "root": r.root, "sudo": sudo, "docker": r.root || r.docker, "vms": r.root || r.vms })),
        "settings": null,
    });
    // Who else is on this server is nobody's business who cannot change it.
    if sudo {
        let config = app.config.current();
        let allowed = config.allowed_users.clone();
        let groups_of = app.ways.groups_of;
        let people = tokio::task::spawn_blocking(move || {
            let list = people::everyone(&allowed).into_iter();
            list.map(|name| {
                json!({ "allowed": rules::may_sign_in(&allowed, &name),
                    "groups": groups_of(&name), "name": name })
            })
            .collect::<Value>()
        });
        answer["settings"] = json!({
            "people": people.await.unwrap_or_default(),
            "terminal": config.terminal,
            "timeout_minutes": config.session_timeout_minutes,
            "choices": defaults::SESSION_MINUTES_CHOICES,
            "names": config.names,
            "certificate": app.certificate.get(),
        });
    }
    Ok(Json(answer))
}
