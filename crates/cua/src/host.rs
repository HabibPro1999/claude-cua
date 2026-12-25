//! What the `cua` global asks for, and who does it.

use crate::{
    action::{ActionError, Answer, TabAction},
    api,
    apps::{Apps, Show},
    desktop::{Action, DesktopError},
    doctor::{self, Report},
    notes::{Added, NoteError, Notes, Topic},
    search::{self, Found},
    tabs::{self, Listing, Reference, TabError, Tabs},
};
use cua_chrome::{Keep, Shot, TabId, Wanted};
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
    Doctor,
    AddNote {
        about: Subject,
        text: String,
    },
    Notes {
        about: Option<Subject>,
    },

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
    Menu {
        app: String,
        path: Vec<String>,
    },
    MenuItems {
        app: String,
        path: Vec<String>,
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
#[serde(tag = "what", rename_all = "camelCase")]
enum Question {
    Dialog {
        tab: TabId,
    },
    Console {
        tab: TabId,
        level: Option<String>,
        #[serde(default)]
        clear: bool,
    },
    Requests {
        tab: TabId,
        wanted: Box<Wanted>,
    },
    /// What earlier sessions have learned.
    Notes {
        about: Subject,
    },
}

/// What a note is about.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Subject {
    /// The site that a tab shows.
    Tab(TabId),
    /// A host or an address.
    Site(String),
    App(String),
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
    Desktop(#[from] DesktopError),
    #[error("cua.addNote: {0}")]
    Note(#[from] NoteError),
    #[error(transparent)]
    Tab(#[from] TabError),
    #[error(transparent)]
    TooSlow(#[from] TooSlow),
    #[error("{path} cannot be written: {error}")]
    File { path: String, error: io::Error },
}

/// Everything outside of the JavaScript session. It stays when the session starts anew.
pub(crate) struct Host {
    globals: String,
    /// One action at a time, in the order in which the code asks for them.
    apps: Mutex<Apps>,
    tabs: Tabs,
    notes: Notes,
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
            let question = serde_json::from_value(request).map_err(RequestError::Arguments)?;
            let answer = match question {
                Question::Dialog { tab } => serde_json::to_value(self.tabs.dialog(tab)?),
                Question::Console { tab, level, clear } => serde_json::to_value(self.tabs.console(tab, level.as_deref(), clear)?),
                Question::Requests { tab, wanted } => serde_json::to_value(self.tabs.requests(tab, &wanted)?),
                Question::Notes { about } => {
                    let topic = match about {
                        Subject::Tab(tab) => Topic::site(&self.tabs.address(tab)?),
                        Subject::Site(site) => Topic::site(&site),
                        Subject::App(app) => Topic::app(&app),
                    };
                    serde_json::to_value(topic.and_then(|topic| self.notes.about(&topic)))
                }
            };
            answer.map_err(RequestError::Answer)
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
        Arc::new(Self { globals: api::globals(), apps: Mutex::default(), tabs: Tabs::new(session), notes: Notes::from_environment() })
    }

    /// Close the tabs that were opened, and give back those of the user.
    pub(crate) async fn close(&self) {
        self.tabs.finalize([]).await;
        self.apps.lock().await.close().await;
    }

    pub(crate) async fn examine(&self) -> Report {
        doctor::examine(&mut *self.apps.lock().await, &self.tabs).await
    }

    /// The site or the app that a note is about.
    async fn topic(&self, about: Subject) -> Result<Topic, RequestError> {
        let (topic, text) = match about {
            Subject::Tab(tab) => {
                let url = self.tabs.url(tab).await?;
                (Topic::site(&url), url)
            }
            Subject::Site(site) => (Topic::site(&site), site),
            Subject::App(app) => (Topic::app(&app), app),
        };
        topic.ok_or_else(|| NoteError::Nothing(text).into())
    }

    async fn add_note(&self, about: Subject, text: &str) -> Result<Answer, RequestError> {
        let topic = self.topic(about).await?;
        let (file, is_added) = match self.notes.add(&topic, text)? {
            Added::Now(file) => (file, true),
            Added::Before(file) => (file, false),
        };
        let shown = file.display();
        let print = if is_added { format!("Note saved for {topic} in {shown}") } else { format!("That note is already in {shown}") };
        Ok(Answer::printed(json!({ "file": file, "added": is_added }), print)?)
    }

    /// The notes about something, or a list of all.
    async fn show_notes(&self, about: Option<Subject>) -> Result<Answer, RequestError> {
        if let Some(about) = about {
            let topic = self.topic(about).await?;
            let text = self.notes.about(&topic).map(|hints| hints.text);
            let print = text.clone().unwrap_or_else(|| format!("(no notes for {topic})"));
            return Ok(Answer::printed(text, print)?);
        }
        let list = self.notes.list();
        let lines: Vec<_> = list.iter().map(|note| format!("- {note}")).collect();
        let print = if lines.is_empty() { "(no notes)".to_owned() } else { lines.join("\n") };
        Ok(Answer::printed(list, print)?)
    }

    async fn answer(&self, request: Request) -> Result<Reply, RequestError> {
        match request {
            Request::Overview => json(self.overview().await?),
            Request::Doctor => {
                let report = self.examine().await.to_string();
                json(Answer::printed(&report, report.clone())?)
            }
            Request::AddNote { about, text } => json(self.add_note(about, &text).await?),
            Request::Notes { about } => json(self.show_notes(about).await?),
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
            Request::ListApps => {
                let (apps, print) = apps.desktop()?.apps().await?;
                json(Answer::printed(apps, print)?)
            }
            Request::ReadClipboard => json(apps.desktop()?.read_clipboard().await?),
            Request::WriteClipboard { text } => json(apps.desktop()?.write_clipboard(&text).await?),
            Request::BindApp { app } => {
                apps.forget(&app);
                done()
            }
            Request::Observe { app, options } => json(apps.observe(&app, &options).await?),
            Request::Screenshot { app, path } => picture(apps.screenshot(&app).await?, path),
            Request::Windows { app } => json(apps.desktop()?.windows(&app).await?),
            Request::FocusWindow { app, title } => json(apps.focus_window(&app, &title).await?),
            Request::Menu { app, path } => json(apps.menu(&app, &path).await?),
            Request::MenuItems { app, path } => json(apps.desktop()?.menu_items(&app, &path).await?),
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
        let (apps, about_apps) = apps.unwrap_or_else(|error| {
            errors.push(format!("apps: {error}"));
            (json!([]), String::new())
        });
        let (browsers, about_tabs) = tabs.unwrap_or_else(|error| {
            errors.push(format!("chrome: {error}"));
            (json!([]), String::new())
        });
        let mut parts = vec![about_apps, about_tabs];
        let mut value = json!({ "apps": apps, "browsers": browsers });
        if !errors.is_empty() {
            let errors: Vec<_> = errors.into_iter().map(|error| format!("- {error}")).collect();
            parts.push(format!("Errors:\n{}", errors.join("\n")));
            value["errors"] = json!(errors);
        }
        parts.retain(|part| !part.is_empty());
        Ok(Answer::printed(value, parts.join("\n\n"))?)
    }
}
