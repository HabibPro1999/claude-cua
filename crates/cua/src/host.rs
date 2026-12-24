//! What the `cua` global asks for, and who does it.

use crate::{
    api,
    apps::{Action, AppError, Apps, Show},
    search::{self, Found, Wanted},
};
use cua_repl::{HostFuture, Reply, Session, SessionError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, io, sync::Arc};
use tokio::sync::Mutex;

/// Start a session with the `cua` global.
pub(crate) async fn start_session() -> Result<Session, SessionError> {
    Session::start(Arc::new(Host { globals: api::globals(), apps: Mutex::default() })).await
}

/// One request of `api/cua.js`.
#[derive(Debug, Deserialize)]
#[serde(tag = "method", rename_all = "camelCase")]
enum Request {
    ListApps,
    ReadClipboard,
    WriteClipboard { text: String },
    Search { state: String, wanted: Wanted, named: String, place: String, limit: Option<usize> },
    Observe { app: String, options: Show },
    Screenshot { app: String, path: Option<String> },
    Windows { app: String },
    FocusWindow { app: String, title: String },
    Act { app: String, action: Action },
}

#[derive(Debug, Serialize)]
struct Printed {
    #[serde(flatten)]
    found: Found,
    print: String,
}

#[derive(Debug, thiserror::Error)]
enum RequestError {
    #[error("{0}. cua.help() prints the API.")]
    Arguments(serde_json::Error),
    #[error("The answer could not be passed on: {0}")]
    Answer(serde_json::Error),
    #[error(transparent)]
    App(#[from] AppError),
    #[error("{path} cannot be written: {error}")]
    File { path: String, error: io::Error },
}

impl From<cua_desktop::DesktopError> for RequestError {
    fn from(error: cua_desktop::DesktopError) -> Self {
        Self::App(error.into())
    }
}

struct Host {
    globals: String,
    /// One action at a time, in the order in which the code asks for them.
    apps: Mutex<Apps>,
}

impl cua_repl::Host for Host {
    fn globals(&self) -> &str {
        &self.globals
    }

    fn call(self: Arc<Self>, request: Value) -> HostFuture {
        Box::pin(async move {
            let request = serde_json::from_value(request).map_err(RequestError::Arguments);
            let reply = match request {
                Ok(request) => self.answer(request).await,
                Err(error) => Err(error),
            };
            reply.map_err(|error| error.to_string())
        })
    }
}

fn json(value: impl Serialize) -> Result<Reply, RequestError> {
    serde_json::to_value(value).map(Reply::Json).map_err(RequestError::Answer)
}

impl Host {
    async fn answer(&self, request: Request) -> Result<Reply, RequestError> {
        let mut apps = self.apps.lock().await;
        match request {
            Request::Search { state, wanted, named, place, limit } => {
                let found = search::search(&state, &wanted, limit.unwrap_or(search::DEFAULT_LIMIT));
                json(Printed { print: found.render(&named, &place), found })
            }
            Request::ListApps => json(apps.desktop()?.apps().await?),
            Request::ReadClipboard => json(apps.desktop()?.read_clipboard().await?),
            Request::WriteClipboard { text } => json(apps.desktop()?.write_clipboard(&text).await?),
            Request::Observe { app, options } => json(apps.observe(&app, &options).await?),
            Request::Screenshot { app, path } => {
                let picture = apps.screenshot(&app).await?;
                if let Some(path) = path {
                    fs::write(&path, &picture).map_err(|error| RequestError::File { path, error })?;
                }
                Ok(Reply::Bytes(picture))
            }
            Request::Windows { app } => {
                let windows = apps.desktop()?.windows(&app).await?;
                json(windows.into_iter().map(|window| window.title).collect::<Vec<_>>())
            }
            Request::FocusWindow { app, title } => json(apps.focus_window(&app, &title).await?),
            Request::Act { app, action } => json(apps.act(&app, action).await?),
        }
    }
}
