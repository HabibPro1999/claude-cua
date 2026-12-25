//! A tab: what the agent sees of it, and what it does there. Everything goes through commands
//! of the `DevTools` protocol.

mod dialogs;
mod files;
mod frames;
mod keyboard;
mod locator;
mod navigate;
mod network;
mod observe;
mod pointer;
mod read;
mod screenshot;
mod settle;
mod state;

pub(crate) use state::State;
pub use {
    dialogs::Answered,
    files::{Earlier, Saved},
    keyboard::{Newline, PasteFormat, Selection, Typing},
    locator::{Info, Locator, Presence, Rectangle, Role, Step, Target},
    navigate::{LoadState, Loaded},
    network::{Kind, Moment, RequestInfo, Requests, Response, Wanted},
    observe::{Found, Observation, Search, View},
    pointer::{Button, Click, Direction, Distance},
    read::{Format, Part, Table, Text},
    screenshot::{ImageFormat, Shot},
    state::{Dialog, Log},
};

use crate::{
    chrome::{Chrome, Keep, TabId},
    error::{ChromeError, Result},
    host::PATIENCE,
    page::Function,
    tree::Element,
};
use serde::{
    Deserialize, Serialize,
    de::{DeserializeOwned, IgnoredAny},
};
use serde_json::{Value, json};
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::{Mutex, watch};

/// A tab that this session works with. Copies are the same tab.
#[derive(Clone, Debug)]
pub struct Tab {
    id: TabId,
    /// The profile that it is in, when there are several.
    profile: Option<Arc<str>>,
    chrome: Arc<Chrome>,
    state: Arc<watch::Sender<State>>,
    enabling: Arc<Mutex<()>>,
}

/// The value of an expression or a function in a page.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Evaluated {
    result: RemoteObject,
    exception_details: Option<Exception>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteObject {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    value: Value,
    object_id: Option<String>,
    unserializable_value: Option<String>,
}

/// An error of the page's JavaScript.
#[derive(Debug, Deserialize)]
pub(crate) struct Exception {
    text: String,
    exception: Option<Thrown>,
}

#[derive(Debug, Deserialize)]
struct Thrown {
    description: Option<String>,
}

impl Exception {
    fn text(self) -> String {
        self.exception.and_then(|exception| exception.description).unwrap_or(self.text)
    }
}

impl Evaluated {
    fn object(self) -> Result<RemoteObject> {
        match self.exception_details {
            Some(exception) => Err(ChromeError::Page(exception.text())),
            None => Ok(self.result),
        }
    }

    fn value<T: DeserializeOwned>(self) -> Result<T> {
        serde_json::from_value(self.object()?.value).map_err(ChromeError::PageAnswer)
    }

    /// The same for a function of ours, whose stack is of no interest.
    fn answer<T: DeserializeOwned>(self) -> Result<T> {
        self.value().map_err(|error| match error {
            ChromeError::Page(text) => ChromeError::Page(text.lines().next().unwrap_or_default().to_owned()),
            error => error,
        })
    }
}

/// Objects of a page that are released together.
struct Group {
    name: String,
    tab: Tab,
    frame: Option<Arc<str>>,
}

impl Group {
    fn new(tab: &Tab, frame: Option<Arc<str>>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self { name: format!("claude-cua-{}", NEXT.fetch_add(1, Ordering::Relaxed)), tab: tab.clone(), frame }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let (tab, frame, params) = (self.tab.clone(), self.frame.take(), json!({ "objectGroup": self.name }));
        tokio::spawn(async move {
            // A page that is gone has released them itself.
            let _ = tab.cdp_in::<IgnoredAny>(frame.as_deref(), "Runtime.releaseObjectGroup", params).await;
        });
    }
}

impl fmt::Display for Tab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Tab {}", self.id)
    }
}

impl Tab {
    pub(crate) fn new(id: TabId, profile: Option<String>, chrome: Arc<Chrome>, state: Arc<watch::Sender<State>>) -> Self {
        Self { id, profile: profile.map(Into::into), chrome, state, enabling: Arc::default() }
    }

    /// The number that Chrome gives it.
    #[must_use]
    pub fn id(&self) -> TabId {
        self.id
    }

    fn read<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        read(&self.state.borrow())
    }

    fn update<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut result = None;
        self.state.send_modify(|state| result = Some(change(state)));
        #[expect(clippy::expect_used, reason = "the closure has run")]
        result.expect("the state was changed")
    }

    /// Wait until the state of the tab is like this.
    async fn until(&self, is_so: impl FnMut(&State) -> bool) {
        // The sender lives as long as this tab, so this ends only when it is so.
        let _ = self.state.subscribe().wait_for(is_so).await.map(drop);
    }

    /// A command in the page's own session.
    async fn cdp<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        self.cdp_in(None, method, params).await
    }

    /// A command in the session of a frame of another site, or in the page's own.
    async fn cdp_in<T: DeserializeOwned>(&self, frame: Option<&str>, method: &str, params: Value) -> Result<T> {
        self.chrome.cdp(self.id, frame, method, &params, PATIENCE).await
    }

    /// A command whose answer says nothing.
    async fn tell(&self, method: &str, params: Value) -> Result<()> {
        self.cdp::<IgnoredAny>(method, params).await.map(drop)
    }

    /// A command about an element.
    async fn about<T: DeserializeOwned>(&self, element: &Element, method: &str, mut params: Value) -> Result<T> {
        params["backendNodeId"] = element.node.into();
        self.cdp_in(element.frame.as_deref(), method, params).await.map_err(ChromeError::of_element)
    }

    /// Prepare the tab for the first command, or for the first after its debugger was away.
    async fn ready(&self) -> Result<()> {
        {
            let _turn = self.enabling.lock().await;
            if !self.read(|state| state.is_enabled) {
                self.enable().await?;
            }
        }
        self.hold_dialogs().await;
        Ok(())
    }

    async fn enable(&self) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Frames {
            frame_tree: Root,
        }
        #[derive(Deserialize)]
        struct Root {
            frame: state::Frame,
        }
        self.update(|state| (state.answers.held, state.answers.script) = (None, None));
        // The first command attaches the debugger; the others do not depend on each other.
        self.tell("Page.enable", json!({})).await?;
        let frames = async {
            // Chrome reports a frame of another site only when it attaches to it. An earlier
            // binding may have done that, so attaching is turned off and on.
            let attach = |attach: bool| json!({ "autoAttach": attach, "waitForDebuggerOnStart": false, "flatten": true });
            let _ = self.tell("Target.setAutoAttach", attach(false)).await;
            self.update(|state| state.frames.clear());
            self.tell("Target.setAutoAttach", attach(true)).await
        };
        let (tree, console, ..) = tokio::join!(
            self.cdp::<Frames>("Page.getFrameTree", json!({})),
            self.tell("Runtime.enable", json!({})),
            // What fails from here on makes things worse, but not impossible.
            self.tell("DOM.enable", json!({})),
            self.tell("Network.enable", json!({})),
            // A tab in the background says that it has the focus, which some pages ask for,
            // and Chrome does not freeze it.
            self.tell("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })),
            self.tell("Page.setWebLifecycleState", json!({ "state": "active" })),
            frames,
            self.hold_dialogs(),
        );
        console?;
        let Frames { frame_tree: Root { frame } } = tree?;
        self.update(|state| {
            state.main_frame = Some(frame.id);
            state.url = frame.url;
            state.is_enabled = true;
        });
        Ok(())
    }

    /// The value of an expression in the page.
    async fn evaluate<T: DeserializeOwned>(&self, expression: &str) -> Result<T> {
        self.no_dialog()?;
        let params = json!({ "expression": expression, "returnByValue": true, "userGesture": true });
        self.cdp::<Evaluated>("Runtime.evaluate", params).await?.value()
    }

    /// The value of an expression in a frame of another site, or in the page.
    async fn evaluate_in<T: DeserializeOwned>(&self, frame: Option<&str>, expression: &str) -> Result<T> {
        self.no_dialog()?;
        self.cdp_in::<Evaluated>(frame, "Runtime.evaluate", json!({ "expression": expression, "returnByValue": true })).await?.value()
    }

    /// The object of an element, for functions of the page.
    async fn resolve(&self, element: &Element, group: &Group) -> Result<String> {
        #[derive(Deserialize)]
        struct Resolved {
            object: RemoteObject,
        }
        let Resolved { object } = self.about(element, "DOM.resolveNode", json!({ "objectGroup": group.name })).await?;
        object.object_id.ok_or(ChromeError::ElementGone)
    }

    /// Call a function of the page with `this` bound to an element.
    async fn call_function(&self, element: &Element, declaration: &str, arguments: &impl Serialize) -> Result<Evaluated> {
        self.no_dialog()?;
        let group = Group::new(self, element.frame.clone());
        let object = self.resolve(element, &group).await?;
        let arguments = serde_json::to_value(arguments).map_err(ChromeError::Request)?;
        let arguments: Vec<_> = arguments.as_array().into_iter().flatten().map(|value| json!({ "value": value })).collect();
        let params = json!({
            "functionDeclaration": declaration, "objectId": object, "arguments": arguments, "returnByValue": true,
            "awaitPromise": true, "userGesture": true, "objectGroup": group.name,
        });
        self.cdp_in(element.frame.as_deref(), "Runtime.callFunctionOn", params).await.map_err(ChromeError::of_element)
    }

    async fn call<T: DeserializeOwned>(&self, element: &Element, function: Function, arguments: &impl Serialize) -> Result<T> {
        self.call_function(element, function.declaration(), arguments).await?.answer()
    }

    /// The value of the agent's own expression, or nothing for `undefined`.
    ///
    /// # Errors
    /// When the code throws, or the tab cannot be reached.
    pub async fn run(&self, expression: &str) -> Result<Option<Value>> {
        self.ready().await?;
        self.no_dialog()?;
        let params = json!({ "expression": expression, "awaitPromise": true, "returnByValue": true, "userGesture": true });
        Ok(self.cdp::<Evaluated>("Runtime.evaluate", params).await?.object()?.agents_value())
    }

    /// The value of the agent's own function, which gets an element and an argument.
    ///
    /// # Errors
    /// When the code throws, or there is no such element.
    pub async fn run_on(&self, target: &Target, function: &str, argument: &Value) -> Result<Option<Value>> {
        let element = self.element_to_read(target, false).await?;
        let declaration = format!("function (argument) {{ return ({function})(this, argument); }}");
        Ok(self.call_function(&element, &declaration, &[argument]).await?.object()?.agents_value())
    }

    /// Any command of the `DevTools` protocol.
    ///
    /// # Errors
    /// When Chrome refuses it.
    pub async fn raw(&self, frame: Option<&str>, method: &str, params: Value) -> Result<Value> {
        self.ready().await?;
        self.cdp_in(frame, method, params).await
    }

    /// The lines of the console, those of one level if there is one.
    #[must_use]
    pub fn logs(&self, level: Option<&str>, clear: bool) -> Vec<Log> {
        let logs = self.read(|state| state.logs.iter().filter(|log| level.is_none_or(|level| log.level == level)).cloned().collect());
        if clear {
            self.update(|state| state.logs.clear());
        }
        logs
    }

    /// Keep the tab open when the session ends, or not.
    pub fn keep(&self, reason: Option<Keep>) {
        self.chrome.keep(self.id, reason);
    }

    /// Show the tab to the user, which takes the focus.
    ///
    /// # Errors
    /// When the tab cannot be reached.
    pub async fn activate(&self) -> Result<()> {
        self.ready().await?;
        self.tell("Page.bringToFront", json!({})).await
    }

    /// Close the tab.
    pub async fn close(&self) {
        // Chrome does not answer any more when the tab is gone.
        let _ = self.tell("Page.close", json!({})).await;
        self.chrome.forget(self.id);
    }
}

impl RemoteObject {
    fn agents_value(self) -> Option<Value> {
        (self.kind != "undefined" && self.unserializable_value.is_none()).then_some(self.value)
    }
}
