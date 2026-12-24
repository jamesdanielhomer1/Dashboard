//! Dashboards, themes and YAML. The work happens in the person's own session process; this
//! passes requests on and turns its answers into HTTP.

use axum::routing::put;

use super::*;
use crate::{
    dashboards::{
        files::{Kind, Problem},
        layout,
        pages::OVERVIEW,
        theme,
    },
    session::{self, Request},
};

pub fn router() -> Router<Arc<App>> {
    let of = |kind: Kind| {
        let all = get(move |State(app), headers| list(app, headers))
            .post(move |State(app), who, headers, Json(new)| create(app, who, headers, kind, new));
        let one = get(move |State(app), headers, Path(id)| read(app, headers, kind, id))
            .put(move |State(app), who, headers, Path(id), Json(new)| {
                save(app, who, headers, kind, id, new)
            })
            .delete(move |State(app), who, headers, Path(id)| remove(app, who, headers, kind, id));
        Router::new().route("/", all).route("/{id}", one)
    };
    Router::new()
        .nest("/api/dashboards", of(Kind::Dashboards))
        .nest("/api/themes", of(Kind::Themes))
        .route("/api/pages", post(pages))
        .route("/api/choices", put(choose))
        .route("/api/yaml", post(yaml))
        .route("/api/schema", get(schema))
        .layer(DefaultBodyLimit::max(defaults::MAX_FILE_REQUEST))
}

type Answer = Result<Json<Value>, ApiError>;
type Who = ConnectInfo<SocketAddr>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct New {
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Changed {
    /// The version of the file that the change starts from.
    version: String,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choices {
    #[serde(default)]
    tabs: Option<Vec<String>>,
    #[serde(default, deserialize_with = "session::given")]
    theme: Option<Option<String>>,
}

/// Work on YAML that saves nothing.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
enum Yaml {
    Check {
        kind: Kind,
        text: String,
    },
    Arrange {
        #[serde(default)]
        text: Option<String>,
        name: String,
        layout: Value,
    },
    Restyle {
        #[serde(default)]
        text: String,
        theme: Value,
    },
    Tile {
        #[serde(default)]
        tile: Option<Value>,
        #[serde(default)]
        text: Option<String>,
    },
}

impl From<Problem> for ApiError {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Mistake(mistake) => {
                let mut error = Self::new(StatusCode::UNPROCESSABLE_ENTITY, &mistake.to_string());
                error.body["line"] = mistake.line.into();
                error.hint("Correct it and try again. Nothing was saved.")
            }
            Problem::Changed => Self::new(
                StatusCode::CONFLICT,
                "This file was changed somewhere else.",
            )
            .hint("Read it again, then make your change to the new version."),
            Problem::Missing => {
                Self::new(StatusCode::NOT_FOUND, "There is nothing with this name.")
                    .field("id")
                    .hint("Load the list again.")
            }
            Problem::Refused { text } => Self::new(StatusCode::BAD_REQUEST, &text),
        }
    }
}

pub async fn ask(app: &App, uid: u32, request: Request) -> Answer {
    let answer = app.ways.files.ask(uid, &request).await;
    let mut answer = answer.map_err(|error| {
        let words = "Your dashboards could not be reached.";
        let mut answer = ApiError::new(StatusCode::SERVICE_UNAVAILABLE, words).hint(&error);
        answer.body["unreachable"] = true.into();
        answer
    })??;
    answer["ok"] = true.into();
    Ok(Json(answer))
}

/// Dashboards, themes and choices together, so the page needs one request.
async fn list(app: Arc<App>, headers: HeaderMap) -> Answer {
    let (_, session) = app.session(&headers, false)?;
    let answer = ask(&app, session.uid, Request::List {}).await;
    answer.map_err(|mut error| {
        // Without the files there is still something to show.
        error.body["overview"] = Kind::Dashboards.check(OVERVIEW).unwrap_or_default();
        error
    })
}

async fn read(app: Arc<App>, headers: HeaderMap, kind: Kind, id: String) -> Answer {
    let (_, session) = app.session(&headers, false)?;
    ask(&app, session.uid, Request::Read { kind, id }).await
}

/// Asks for a change, and writes it to the action log if it was made.
async fn change(
    app: &App,
    headers: &HeaderMap,
    who: Who,
    action: &str,
    id: Option<String>,
    request: Request,
) -> Answer {
    let (_, session) = app.session(headers, true)?;
    let answer = ask(app, session.uid, request).await?;
    let target = id.unwrap_or_else(|| answer["id"].as_str().unwrap_or_default().to_string());
    sign_in::log_done(app, &session.user, &address_of(who), action, &target).await;
    Ok(answer)
}

fn word(kind: Kind) -> &'static str {
    match kind {
        Kind::Dashboards => "dashboard",
        Kind::Themes => "theme",
    }
}

async fn create(app: Arc<App>, who: Who, headers: HeaderMap, kind: Kind, new: New) -> Answer {
    let action = format!("add a {}", word(kind));
    let request = Request::Create {
        kind,
        text: new.text,
    };
    change(&app, &headers, who, &action, None, request).await
}

async fn save(
    app: Arc<App>,
    who: Who,
    headers: HeaderMap,
    kind: Kind,
    id: String,
    new: Changed,
) -> Answer {
    let action = format!("change a {}", word(kind));
    let request = Request::Save {
        kind,
        id: id.clone(),
        version: new.version,
        text: new.text,
    };
    change(&app, &headers, who, &action, Some(id), request).await
}

async fn remove(app: Arc<App>, who: Who, headers: HeaderMap, kind: Kind, id: String) -> Answer {
    let action = format!("delete a {}", word(kind));
    let request = Request::Delete {
        kind,
        id: id.clone(),
    };
    change(&app, &headers, who, &action, Some(id), request).await
}

/// Puts back the dashboards that come with the program.
async fn pages(State(app): State<Arc<App>>, who: Who, headers: HeaderMap) -> Answer {
    let target = Some("all that came with the program".into());
    change(
        &app,
        &headers,
        who,
        "add a dashboard",
        target,
        Request::Pages {},
    )
    .await
}

/// The order of the tabs, and the theme.
async fn choose(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(Choices { tabs, theme }): Json<Choices>,
) -> Answer {
    let (_, session) = app.session(&headers, true)?;
    ask(&app, session.uid, Request::Choose { tabs, theme }).await
}

async fn yaml(State(app): State<Arc<App>>, headers: HeaderMap, Json(work): Json<Yaml>) -> Answer {
    let (_, session) = app.session(&headers, true)?;
    let request = match work {
        Yaml::Check { kind, text } => Request::Check { kind, text },
        Yaml::Arrange { text, name, layout } => Request::Arrange { text, name, layout },
        Yaml::Restyle { text, theme } => Request::Restyle { text, theme },
        Yaml::Tile { tile, text } => Request::Tile { tile, text },
    };
    ask(&app, session.uid, request).await
}

/// What dashboards and themes can contain, for the editor and for agents.
async fn schema(State(app): State<Arc<App>>, headers: HeaderMap) -> Answer {
    app.session(&headers, false)?;
    Ok(Json(json!({
        "ok": true,
        "tiles": layout::TILE_TYPES,
        "common": layout::COMMON,
        "metrics": METRICS,
        "history": layout::HISTORY,
        "styles": live::KINDS.each_ref().map(|kind| json!({ "name": kind.name, "label": kind.label })),
        "units": layout::UNITS.iter().copied().collect::<std::collections::BTreeMap<_, _>>(),
        "actions": crate::actions::for_dashboards().collect::<Vec<_>>(),
        "script": crate::script::USUAL,
        "dashboard": layout::schema(),
        "theme": theme::schema(),
    })))
}
