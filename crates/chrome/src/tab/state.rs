//! What is known about a tab, kept up to date by the events that Chrome sends.

use super::network::{Kind, Network, Request};
use crate::{
    element::Elements,
    tree::{Element, Tree},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::Instant;

const MAX_LOGS: usize = 300;

/// The time as pages count it.
pub(super) fn now_ms() -> u64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// A dialog of the browser that blocks the page.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dialog {
    /// "alert", "confirm", "prompt" or "beforeunload".
    #[serde(rename = "type")]
    pub kind: String,
    /// What it says.
    pub message: String,
    /// What a prompt holds before the user types.
    #[serde(default)]
    pub default_prompt: String,
}

/// A line of the console.
#[derive(Clone, Debug, Serialize)]
pub struct Log {
    /// "log", "warning", "error" and so on.
    pub level: String,
    /// The text.
    pub text: String,
    /// When it was written, in milliseconds since 1970.
    pub time: u64,
}

/// What comes after an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Purpose {
    /// Another action, which looks for its element until it is there.
    Act,
    /// The page is shown or a value is returned, and nobody looks a second time.
    Read,
}

/// Actions, and how far the page has got with them.
#[derive(Clone, Debug)]
pub(super) struct Activity {
    /// Goes up with every action.
    pub count: u64,
    pub last: Option<Instant>,
    /// When the last action was the filling of a text field, which is over when it returns.
    pub filled: Option<Instant>,
    /// For what the page is quiet enough since the last action.
    pub settled_for: Option<Purpose>,
    /// Requests since this time are taken to be the result of actions.
    pub busy_since: Option<Instant>,
    /// Whether the requests since then have been waited for.
    pub has_waited: bool,
}

impl Default for Activity {
    fn default() -> Self {
        Self { count: 0, last: None, filled: None, settled_for: Some(Purpose::Read), busy_since: None, has_waited: false }
    }
}

impl Activity {
    pub(super) fn acted(&mut self, filled: Option<Instant>) {
        let now = Instant::now();
        if self.has_waited {
            self.busy_since = None;
        }
        self.has_waited = false;
        self.settled_for = None;
        self.filled = filled;
        self.last = Some(now);
        self.count += 1;
        // A request from just before the end of the action can already be its result.
        self.busy_since.get_or_insert(now.checked_sub(Duration::from_secs(1)).unwrap_or(now));
    }

    /// A navigation starts, which is an action that takes its time.
    pub(super) fn navigates(&mut self) {
        self.busy_since = Some(Instant::now());
        self.has_waited = false;
    }
}

/// The accessibility tree, as long as the page reports no change.
#[derive(Debug)]
pub(super) struct Read {
    pub tree: Arc<Tree>,
    pub stamp: String,
    /// The number of actions before it was read.
    pub actions: u64,
    pub expires: Instant,
}

/// What the pixels of the latest screenshot mean.
#[derive(Clone, Copy, Debug)]
pub(super) struct Picture {
    /// Pixels of the picture for one CSS pixel.
    pub ratio: f64,
    /// Where it starts in the viewport, in CSS pixels.
    pub origin: [f64; 2],
}

/// How the dialogs of the page are answered.
#[derive(Debug)]
pub(super) struct Answers {
    /// When the time that they are answered for was last moved on.
    pub held: Option<Instant>,
    /// The script that holds them in the next document.
    pub script: Option<String>,
    /// The time of the last one that was reported, in milliseconds since 1970.
    pub reported: u64,
}

/// All that is known about a tab.
#[derive(Debug)]
pub(crate) struct State {
    /// Whether Chrome sends the events of this tab.
    pub(super) is_enabled: bool,
    pub(super) url: String,
    pub(super) main_frame: Option<String>,
    pub(super) is_navigating: bool,
    /// The number of documents that this tab has shown.
    pub(super) documents: u64,
    pub(super) dialog: Option<Dialog>,
    pub(super) answers: Answers,
    pub(super) logs: VecDeque<Log>,
    pub(super) network: Network,
    pub(super) activity: Activity,
    /// Frames of other sites run in processes of their own: the sessions of their targets.
    pub(super) frames: BTreeMap<String, Arc<str>>,
    pub(super) elements: Elements,
    pub(super) read: Option<Read>,
    pub(super) picture: Picture,
}

impl Default for State {
    fn default() -> Self {
        Self {
            is_enabled: false,
            url: String::new(),
            main_frame: None,
            is_navigating: false,
            documents: 0,
            dialog: None,
            // Dialogs from before belong to an earlier session.
            answers: Answers { held: None, script: None, reported: now_ms() },
            logs: VecDeque::new(),
            network: Network::default(),
            activity: Activity::default(),
            frames: BTreeMap::new(),
            elements: Elements::default(),
            read: None,
            picture: Picture { ratio: 1.0, origin: [0.0; 2] },
        }
    }
}

/// The events that matter.
#[derive(Debug, Deserialize)]
#[serde(tag = "method", content = "params")]
pub(crate) enum Event {
    #[serde(rename = "Target.attachedToTarget", rename_all = "camelCase")]
    TargetAttached { session_id: String, target_info: Target },
    #[serde(rename = "Target.detachedFromTarget", rename_all = "camelCase")]
    TargetDetached { session_id: String },
    #[serde(rename = "Page.frameStartedNavigating", rename_all = "camelCase")]
    StartedNavigating { frame_id: String, navigation_type: String },
    #[serde(rename = "Page.frameStartedLoading", rename_all = "camelCase")]
    StartedLoading { frame_id: String },
    #[serde(rename = "Page.frameStoppedLoading", rename_all = "camelCase")]
    StoppedLoading { frame_id: String },
    #[serde(rename = "Page.frameNavigated")]
    Navigated { frame: Frame },
    #[serde(rename = "Page.navigatedWithinDocument", rename_all = "camelCase")]
    NavigatedWithin { frame_id: String, url: String },
    #[serde(rename = "Page.domContentEventFired")]
    ContentLoaded {},
    #[serde(rename = "Page.loadEventFired")]
    Loaded {},
    #[serde(rename = "Page.javascriptDialogOpening")]
    DialogOpened(Dialog),
    #[serde(rename = "Page.javascriptDialogClosed")]
    DialogClosed {},
    #[serde(rename = "Runtime.consoleAPICalled")]
    Console {
        #[serde(rename = "type")]
        level: String,
        args: Vec<Argument>,
    },
    #[serde(rename = "Runtime.exceptionThrown", rename_all = "camelCase")]
    Exception { exception_details: super::Exception },
    #[serde(rename = "Inspector.detached")]
    Detached {},
    #[serde(rename = "Network.requestWillBeSent", rename_all = "camelCase")]
    RequestSent {
        request_id: String,
        frame_id: Option<String>,
        #[serde(rename = "type", default)]
        kind: Kind,
        request: Sent,
    },
    #[serde(rename = "Network.responseReceived", rename_all = "camelCase")]
    ResponseReceived { request_id: String, response: Response },
    #[serde(rename = "Network.loadingFinished", rename_all = "camelCase")]
    RequestFinished { request_id: String },
    #[serde(rename = "Network.loadingFailed", rename_all = "camelCase")]
    RequestFailed { request_id: String },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Target {
    target_id: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Frame {
    pub id: String,
    pub url: String,
    pub parent_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Sent {
    url: String,
    method: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Response {
    url: String,
    status: u16,
    mime_type: String,
}

/// An argument of `console.log`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Argument {
    value: Option<Value>,
    description: Option<String>,
    unserializable_value: Option<String>,
}

impl Argument {
    fn text(self) -> String {
        match self.value {
            Some(Value::String(text)) => text,
            Some(value) => value.to_string(),
            None => self.description.or(self.unserializable_value).unwrap_or_default(),
        }
    }
}

impl State {
    /// The debugger was away, and everything has to be turned on again.
    pub(crate) fn detached(&mut self) {
        self.is_enabled = false;
        self.network.forget_running();
        self.frames.clear();
    }

    fn log(&mut self, level: String, text: String) {
        if self.logs.len() == MAX_LOGS {
            self.logs.pop_front();
        }
        self.logs.push_back(Log { level, text, time: now_ms() });
    }

    fn is_main(&self, frame: &str) -> bool {
        self.main_frame.as_deref().is_none_or(|main| main == frame)
    }

    /// Learn from an event of the page, or of a frame of another site in it.
    pub(crate) fn apply(&mut self, event: Event, is_of_frame: bool) {
        match event {
            Event::TargetAttached { session_id, target_info } => {
                if target_info.kind == "iframe" {
                    self.frames.insert(target_info.target_id, session_id.into());
                }
                self.read = None;
            }
            Event::TargetDetached { session_id } => {
                self.frames.retain(|_, session| **session != *session_id);
                self.read = None;
            }
            // Anything else in a frame of another site is not about the page.
            _ if is_of_frame => {}
            Event::StartedNavigating { frame_id, navigation_type } => {
                self.is_navigating |= self.is_main(&frame_id) && !navigation_type.to_lowercase().contains("samedocument");
            }
            Event::StartedLoading { frame_id } => self.is_navigating |= self.is_main(&frame_id),
            Event::StoppedLoading { frame_id } => self.is_navigating &= !self.is_main(&frame_id),
            Event::Navigated { frame } => {
                if frame.parent_id.is_none() {
                    self.main_frame = Some(frame.id);
                    self.url = frame.url;
                    self.documents += 1;
                    self.read = None;
                    self.network.forget_running();
                    self.elements = Elements::default();
                }
            }
            Event::NavigatedWithin { frame_id, url } => {
                if self.is_main(&frame_id) {
                    self.url = url;
                }
            }
            Event::ContentLoaded {} | Event::Loaded {} => self.is_navigating = false,
            Event::DialogOpened(dialog) => self.dialog = Some(dialog),
            Event::DialogClosed {} => self.dialog = None,
            Event::Console { level, args } => {
                let texts: Vec<_> = args.into_iter().map(Argument::text).collect();
                self.log(level, texts.join(" "));
            }
            Event::Exception { exception_details } => self.log("error".to_owned(), exception_details.text()),
            Event::Detached {} => self.is_enabled = false,
            Event::RequestSent { request_id, frame_id, kind, request: Sent { url, method } } => {
                let is_ours = frame_id.is_none_or(|frame| self.is_main(&frame));
                self.network.started(Request::new(request_id, kind, method, url), is_ours);
            }
            Event::ResponseReceived { request_id, response: Response { url, status, mime_type } } => {
                self.network.answered(&request_id, url, status, mime_type);
            }
            Event::RequestFinished { request_id } => self.network.ended(&request_id, false),
            Event::RequestFailed { request_id } => self.network.ended(&request_id, true),
        }
    }

    /// The element that an index means.
    pub(super) fn element(&self, index: u32) -> Option<Element> {
        self.elements.get(index).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::{Event, Purpose, State};
    use serde_json::{Value, json};

    fn apply(state: &mut State, method: &str, params: &Value) {
        // In the order in which the native host sends them, with what is not used here.
        let event = json!({ "method": method, "params": params, "source": { "tabId": 7 } });
        state.apply(serde_json::from_str(&event.to_string()).unwrap(), false);
    }

    fn navigated(state: &mut State, url: &str) {
        apply(state, "Page.frameNavigated", &json!({ "frame": { "id": "main", "url": url, "loaderId": "1" }, "type": "Navigation" }));
    }

    #[test]
    fn events_that_do_not_matter_are_not_read() {
        assert!(serde_json::from_str::<Event>(r#"{ "method": "Network.dataReceived", "params": { "requestId": "1" } }"#).is_err());
    }

    #[test]
    fn a_navigation_starts_and_ends() {
        let mut state = State::default();
        navigated(&mut state, "https://example.com/");
        assert_eq!((state.url.as_str(), state.documents, state.is_navigating), ("https://example.com/", 1, false));
        apply(
            &mut state,
            "Page.frameStartedNavigating",
            &json!({ "frameId": "main", "navigationType": "sameDocument", "url": "", "loaderId": "" }),
        );
        assert!(!state.is_navigating);
        apply(&mut state, "Page.frameStartedLoading", &json!({ "frameId": "an advertisement" }));
        assert!(!state.is_navigating);
        apply(&mut state, "Page.frameStartedLoading", &json!({ "frameId": "main" }));
        assert!(state.is_navigating);
        apply(&mut state, "Page.domContentEventFired", &json!({ "timestamp": 1.5 }));
        assert!(!state.is_navigating);
        apply(
            &mut state,
            "Page.navigatedWithinDocument",
            &json!({ "frameId": "main", "url": "https://example.com/#a", "navigationType": "fragment" }),
        );
        assert_eq!((state.url.as_str(), state.documents), ("https://example.com/#a", 1));
    }

    #[test]
    fn dialogs_and_logs() {
        let mut state = State::default();
        let dialog = json!({ "type": "confirm", "message": "Sure?", "url": "https://example.com/", "hasBrowserHandler": false });
        apply(&mut state, "Page.javascriptDialogOpening", &dialog);
        assert_eq!(serde_json::to_value(&state.dialog).unwrap(), json!({ "type": "confirm", "message": "Sure?", "defaultPrompt": "" }));
        apply(&mut state, "Page.javascriptDialogClosed", &json!({ "result": true, "userInput": "" }));
        assert!(state.dialog.is_none());
        let args = json!([{ "type": "string", "value": "saved" }, { "type": "number", "value": 3 }, { "type": "object", "description": "Object" }]);
        apply(&mut state, "Runtime.consoleAPICalled", &json!({ "type": "log", "args": args, "executionContextId": 1, "timestamp": 1.0 }));
        assert_eq!(state.logs[0].text, "saved 3 Object");
    }

    #[test]
    fn frames_of_other_sites_come_and_go() {
        let mut state = State::default();
        let info = json!({ "targetId": "T", "type": "iframe", "url": "https://other.example/", "title": "", "attached": true });
        apply(&mut state, "Target.attachedToTarget", &json!({ "sessionId": "S", "targetInfo": info, "waitingForDebugger": false }));
        assert_eq!(state.frames.len(), 1);
        apply(&mut state, "Target.detachedFromTarget", &json!({ "sessionId": "S", "targetId": "T" }));
        assert!(state.frames.is_empty());
    }

    #[test]
    fn a_new_action_unsettles_the_page() {
        let mut state = State::default();
        assert!(state.activity.settled_for >= Some(Purpose::Act));
        state.activity.acted(None);
        assert!(state.activity.settled_for < Some(Purpose::Act));
        state.activity.settled_for = Some(Purpose::Act);
        assert!(state.activity.settled_for < Some(Purpose::Read));
        let since = state.activity.busy_since;
        state.activity.acted(None);
        assert_eq!(state.activity.busy_since, since, "requests that nobody waited for still count");
        state.activity.has_waited = true;
        state.activity.acted(None);
        assert!(state.activity.busy_since > since);
    }
}
