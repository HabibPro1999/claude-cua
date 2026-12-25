//! What the `cua` global asks for, and who does it.

use crate::{
    action::{ActionError, Answer, TabAction},
    api,
    apps::{Action, AppError, Apps, Show},
    search::{self, Found},
    tabs::{self, Known, Listing, Reference, TabError, Tabs},
};
use cua_chrome::{Keep, Shot, TabId};
use cua_observe::{Pattern, TooSlow};
use cua_repl::{HostFuture, Reply};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{fs, io, sync::Arc};
use tokio::sync::Mutex;

/// One request of the JavaScript in `api/`.
#[derive(Debug, Deserialize)]
#[serde(tag = "method", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Request {
    Overview,

    ListApps,
    ReadClipboard,
    WriteClipboard {
        text: String,
    },
    BindApp {
        app: String,
    },
    Search {
        state: String,
        wanted: Pattern,
        place: String,
        limit: Option<usize>,
    },
    Observe {
        app: String,
        options: Show,
    },
    Screenshot {
        app: String,
        path: Option<String>,
    },
    Windows {
        app: String,
    },
    FocusWindow {
        app: String,
        title: String,
    },
    Act {
        app: String,
        action: Action,
    },

    ListTabs {
        listing: Listing,
    },
    ListProfiles,
    OpenTab {
        url: Option<String>,
        profile: Option<String>,
        session_name: Option<String>,
    },
    TakeTab {
        reference: Reference,
        profile: Option<String>,
        #[serde(default)]
        takeover: bool,
        session_name: Option<String>,
    },
    BindTab {
        tab: TabId,
        profile: Option<String>,
    },
    CloseTab {
        tab: TabId,
    },
    FinalizeTabs {
        keep: Vec<Kept>,
    },
    ObserveTab {
        tab: TabId,
        options: tabs::Show,
    },
    PictureTab {
        tab: TabId,
        options: Shot,
        path: Option<String>,
    },
    UseTab {
        tab: TabId,
        action: TabAction,
    },
}

/// A question that is answered at once.
#[derive(Debug, Deserialize)]
struct Question {
    tab: TabId,
    #[serde(flatten)]
    known: Known,
}

/// A tab that stays open.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Kept {
    tab_id: TabId,
    #[serde(default = "Kept::deliverable")]
    status: Keep,
}

impl Kept {
    fn deliverable() -> Keep {
        Keep::Deliverable
    }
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
    Action(#[from] ActionError),
    #[error(transparent)]
    App(#[from] AppError),
    #[error(transparent)]
    Tab(#[from] TabError),
    #[error(transparent)]
    TooSlow(#[from] TooSlow),
    #[error("{path} cannot be written: {error}")]
    File { path: String, error: io::Error },
}

impl From<cua_desktop::DesktopError> for RequestError {
    fn from(error: cua_desktop::DesktopError) -> Self {
        Self::App(error.into())
    }
}

/// Everything outside of the JavaScript session. It stays when the session starts anew.
pub(crate) struct Host {
    globals: String,
    /// One action at a time, in the order in which the code asks for them.
    apps: Mutex<Apps>,
    tabs: Tabs,
}

/// An id for this run of the program. It ends with the process id, which is how another
/// session finds out that this one is over.
pub(crate) fn session_id() -> String {
    format!("claude-cua-{}-{}", Timestamp::now().strftime("%Y%m%d%H%M%S"), std::process::id())
}

impl cua_repl::Host for Host {
    fn globals(&self) -> &str {
        &self.globals
    }

    fn peek(&self, request: Value) -> Result<Value, String> {
        let answer = || {
            let Question { tab, known } = serde_json::from_value(request).map_err(RequestError::Arguments)?;
            serde_json::to_value(self.tabs.know(tab, &known)?).map_err(RequestError::Answer)
        };
        answer().map_err(|error| error.to_string())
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

fn done() -> Result<Reply, RequestError> {
    json(())
}

fn picture(image: Vec<u8>, path: Option<String>) -> Result<Reply, RequestError> {
    if let Some(path) = path {
        fs::write(&path, &image).map_err(|error| RequestError::File { path, error })?;
    }
    Ok(Reply::Bytes(image))
}

impl Host {
    pub(crate) fn new(session: &str) -> Arc<Self> {
        Arc::new(Self { globals: api::globals(), apps: Mutex::default(), tabs: Tabs::new(session) })
    }

    /// Close the tabs that were opened, and give back those of the user.
    pub(crate) async fn close(&self) {
        self.tabs.finalize([]).await;
    }

    async fn answer(&self, request: Request) -> Result<Reply, RequestError> {
        match request {
            Request::Overview => json(self.overview().await?),
            Request::Search { state, wanted, place, limit } => {
                let found = search::search(&state, &wanted, limit.unwrap_or(search::DEFAULT_LIMIT))?;
                json(Printed { print: found.render(&wanted, &place), found })
            }

            Request::ListTabs { listing } => json(self.tabs.list(&listing).await?),
            Request::ListProfiles => json(self.tabs.profiles().await),
            Request::OpenTab { url, profile, session_name } => json(self.tabs.open(url.as_deref(), profile, session_name).await?),
            Request::TakeTab { reference, profile, takeover, session_name } => {
                json(self.tabs.take(reference, profile.as_deref(), takeover, session_name).await?)
            }
            Request::BindTab { tab, profile } => {
                self.tabs.bind(tab, profile);
                done()
            }
            Request::CloseTab { tab } => json(self.tabs.close(tab).await?),
            Request::FinalizeTabs { keep } => {
                self.tabs.finalize(keep.into_iter().map(|kept| (kept.tab_id, kept.status))).await;
                done()
            }
            Request::ObserveTab { tab, options } => json(self.tabs.observe(tab, &options).await?),
            Request::PictureTab { tab, options, path } => picture(self.tabs.screenshot(tab, &options).await?, path),
            Request::UseTab { tab, action } => json(self.tabs.act(tab, action).await?),

            request => self.answer_about_apps(request).await,
        }
    }

    async fn answer_about_apps(&self, request: Request) -> Result<Reply, RequestError> {
        let mut apps = self.apps.lock().await;
        match request {
            Request::ListApps => json(apps.desktop()?.apps().await?),
            Request::ReadClipboard => json(apps.desktop()?.read_clipboard().await?),
            Request::WriteClipboard { text } => json(apps.desktop()?.write_clipboard(&text).await?),
            Request::BindApp { app } => {
                apps.forget(&app);
                done()
            }
            Request::Observe { app, options } => json(apps.observe(&app, &options).await?),
            Request::Screenshot { app, path } => picture(apps.screenshot(&app).await?, path),
            Request::Windows { app } => {
                let windows = apps.desktop()?.windows(&app).await?;
                json(windows.into_iter().map(|window| window.title).collect::<Vec<_>>())
            }
            Request::FocusWindow { app, title } => json(apps.focus_window(&app, &title).await?),
            Request::Act { app, action } => json(apps.act(&app, action).await?),
            // The others are about tabs.
            _ => done(),
        }
    }

    /// The apps and the tabs. One of the two can be missing.
    async fn overview(&self) -> Result<Answer, RequestError> {
        let apps = async { Ok::<_, RequestError>(self.apps.lock().await.desktop()?.apps().await?) };
        let (apps, tabs) = tokio::join!(apps, self.tabs.overview());
        let mut errors = Vec::new();
        let apps = apps.unwrap_or_else(|error| {
            errors.push(format!("apps: {error}"));
            Vec::new()
        });
        let (browsers, about_tabs) = tabs.unwrap_or_else(|error| {
            errors.push(format!("chrome: {error}"));
            (json!([]), String::new())
        });
        let mut parts = vec![list_apps(&apps), about_tabs];
        let mut value = json!({ "apps": apps.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>(), "browsers": browsers });
        if !errors.is_empty() {
            let errors: Vec<_> = errors.into_iter().map(|error| format!("- {error}")).collect();
            parts.push(format!("Errors:\n{}", errors.join("\n")));
            value["errors"] = json!(errors);
        }
        parts.retain(|part| !part.is_empty());
        Ok(Answer::printed(value, parts.join("\n\n"))?)
    }
}

fn list_apps(apps: &[String]) -> String {
    if apps.is_empty() {
        return "No app has a window.".to_owned();
    }
    let apps: Vec<_> = apps.iter().map(|id| format!("- {id}")).collect();
    format!("Running apps:\n{}", apps.join("\n"))
}
