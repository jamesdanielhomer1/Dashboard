//! Which files are open in shared folders, for people who manage the server. Everyone else only
//! sees how many there are.

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use super::*;
use crate::watch::{Answer, Look, Request};

async fn ask(watcher: &std::path::Path) -> Result<Answer, String> {
    let talk = async {
        let mut stream = tokio::net::UnixStream::connect(watcher).await?;
        let mut request = serde_json::to_vec(&Request::Look(Look::OpenFiles))?;
        request.push(b'\n');
        stream.write_all(&request).await?;
        let mut line = String::new();
        let mut limited = BufReader::new(stream.take(defaults::MOST_WATCHED));
        limited.read_line(&mut line).await?;
        Ok::<_, std::io::Error>(serde_json::from_str(&line)?)
    };
    match tokio::time::timeout(defaults::WATCH_TIME, talk).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(error)) => Err(format!("the watcher did not answer: {error}")),
        Err(_) => Err("the watcher took too long".into()),
    }
}

pub async fn files(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let (_, session) = app.session(&headers, false)?;
    let rights = actions::rights(&app, session.uid).await.ok();
    if !account::manages(&app, &session.user, rights.as_ref()).await {
        let words = "Only people who may use sudo see which files are open.";
        return Err(ApiError::new(StatusCode::FORBIDDEN, words));
    }
    let failed = |error: String| {
        let words = "The open files could not be read.";
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, words).hint(&error)
    };
    match ask(&app.ways.watcher).await.map_err(failed)? {
        Answer::Found { details } => Ok(Json(json!({ "ok": true, "files": details }))),
        Answer::Absent => Ok(Json(json!({ "ok": true, "files": {} }))),
        Answer::Error { error } => Err(failed(error)),
    }
}
