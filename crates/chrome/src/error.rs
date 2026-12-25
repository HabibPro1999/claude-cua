//! What can go wrong, with what to do about it: a model reads these messages.

use crate::{TabId, tab::Dialog};
use std::time::Duration;

pub(crate) type Result<T, E = ChromeError> = std::result::Result<T, E>;

/// Why something was not done.
#[derive(Debug, thiserror::Error)]
#[expect(missing_docs, reason = "the messages say it")]
pub enum ChromeError {
    #[error(
        "Chrome is not connected: no Open Browser Use host is running. Open Chrome with the Open Browser Use extension turned on (run `claude-cua doctor`)."
    )]
    NotConnected,
    #[error("The connection to Chrome was closed.")]
    Closed,
    #[error("Chrome did not answer {method} within {} ms.", limit.as_millis())]
    Timeout { method: String, limit: Duration },
    /// What Chrome or the extension says.
    #[error("{0}")]
    Refused(String),
    #[error("The request could not be written: {0}")]
    Request(serde_json::Error),
    #[error("The request is too large.")]
    TooLarge,
    #[error("Chrome answered {method} in an unknown way: {error}")]
    Answer { method: String, error: serde_json::Error },
    /// An error of JavaScript in the page.
    #[error("{0}")]
    Page(String),
    #[error("The page answered in an unknown way: {0}")]
    PageAnswer(serde_json::Error),
    #[error("The picture could not be read: {0}")]
    Image(base64::DecodeError),
    #[error(transparent)]
    TooSlow(#[from] cua_observe::TooSlow),

    #[error("Several connected Chrome profiles match {wanted:?}; pass the directory instead:\n{profiles}")]
    SeveralProfiles { wanted: String, profiles: String },
    #[error(
        "Chrome profile {profile} has Open Browser Use installed but turned off{why}. Ask the user to open chrome://extensions in that profile and turn on Open Browser Use. This is needed once per profile. Connected profiles: {connected}."
    )]
    ExtensionOff { profile: String, why: &'static str, connected: String },
    #[error(
        "Chrome profile {profile} has Open Browser Use turned on, but it is not connected. Ask the user to open a window of that profile. Connected profiles: {connected}."
    )]
    ProfileClosed { profile: String, connected: String },
    #[error(
        "No connected Chrome profile matches {wanted:?}. Connected profiles: {connected}. Install Open Browser Use in other profiles to use them (run `claude-cua doctor`)."
    )]
    NoProfile { wanted: String, connected: String },

    #[error("No Chrome tab with id {0} in any connected profile. Use cua.listTabs() for current ids.")]
    NoTab(TabId),
    #[error("Tab id {0} exists in two browsers; claude-cua cannot tell which one you mean.")]
    SameTabId(TabId),
    #[error(
        "Tab {tab} is in use by another running session ({owner}). Wait for that session to finish, or take the tab from it with cua.getTab({tab}, {{ takeover: true }})."
    )]
    InUse { tab: TabId, owner: String },

    #[error("A JavaScript {} dialog is open ({:?}). Call tab.acceptDialog() or tab.dismissDialog() first.", .0.kind, .0.message)]
    DialogOpen(Dialog),
    #[error("No JavaScript dialog is open")]
    NoDialog,

    #[error(
        "Unknown element index {index} for tab {tab}. Use an index from this tab's latest getAXState(); indices reset when the page navigates."
    )]
    NoElement { index: u32, tab: TabId },
    #[error("This needs an element: an index from getAXState(), or a locator, not coordinates.")]
    NotAPoint,
    #[error("That element no longer exists in the page. Call getAXState() for fresh indices, or use a locator.")]
    ElementGone,
    #[error("That element is in a frame that is gone. Call getAXState() for fresh indices.")]
    FrameGone,
    #[error("That element is not in the accessibility tree (it is hidden, or it was removed). Use a visible ancestor, or getText().")]
    NotInTree,
    #[error("The element has no visible box (hidden, collapsed, or zero size). Observe again or use another element.")]
    NoBox,
    #[error("No element at ({}, {})", .0[0], .0[1])]
    NothingThere([f64; 2]),
    #[error("{locator} {problem} within {} ms.", limit.as_millis())]
    NotFound { locator: String, problem: String, limit: Duration },
    #[error("{locator} matched {count} elements: {elements}. Narrow it with a name, .filter({{ hasText }}), .first(), or .nth(i).")]
    Ambiguous { locator: String, count: usize, elements: String },
    #[error("tab.find expects text or a RegExp, for example tab.find(\"save\") or tab.find(/total/i, {{ role: \"row\" }})")]
    NothingToFind,
    #[error(
        "Unsupported browser action {0:?}. Supported: focus, blur, hover, scrollIntoView, rightClick, doubleClick, check, uncheck, expand, collapse."
    )]
    NoAction(String),

    #[error(
        "Unknown key {0:?}. Use names like Return, Tab, Escape, BackSpace, Delete, Up, Down, Left, Right, Home, End, Page_Up, Page_Down, space, F1-F12, KP_0-KP_9, or a single character."
    )]
    Key(String),
    #[error("Unknown modifier {name:?} in {chord:?}. Use ctrl, shift, alt/option, or cmd/super/meta.")]
    Modifier { name: String, chord: String },
    #[error("click key option accepts modifiers only (ctrl, shift, alt, cmd), got {0:?}")]
    ClickModifier(String),
    #[error(
        "Nothing was pasted: the focused element takes no text. Pass the field as the target (an index or a locator), or click into the editor first."
    )]
    NothingPasted,
    #[error(
        "drag needs real mouse input, and this tab is in the background. Call await tab.activate() first (it brings the tab to the front), then drag."
    )]
    DragInBackground,
    #[error(
        "File upload is blocked by Chrome: open chrome://extensions, click Details under \"Open Browser Use\", and turn on \"Allow access to file URLs\". Then retry."
    )]
    UploadBlocked,

    #[error("Navigation to {url} failed: {why}")]
    Navigation { url: String, why: String },
    #[error("No {0} history entry")]
    NoHistory(&'static str),
    #[error("{what} within {} ms{}. Pass a longer {{ timeoutMs }}, with a js timeout_ms above it.", limit.as_millis(), last_error(problem.as_deref()))]
    NotInTime { what: String, limit: Duration, problem: Option<String> },
    #[error("No logged request {0:?}. Use an id from tab.requests().")]
    NoRequest(String),
    #[error("The body of {0} is not available any more (Chrome keeps bodies for a short time; the page left, or the response had none).")]
    BodyGone(String),
    #[error("The body of {0} is not available yet (the response is still loading).")]
    BodyNotYet(String),
    #[error("No download started within {} ms.", .0.as_millis())]
    NoDownload(Duration),
    #[error("The download started, but was not complete within {} ms.", .0.as_millis())]
    DownloadRuns(Duration),
}

fn last_error(problem: Option<&str>) -> String {
    problem.map_or_else(String::new, |problem| format!(" (last error: {problem})"))
}

impl ChromeError {
    fn says(&self, parts: &[&str]) -> bool {
        matches!(self, Self::Refused(message) if parts.iter().any(|part| message.contains(part)))
    }

    /// The debugger is not attached to the tab any more.
    pub(crate) fn is_detached(&self) -> bool {
        self.says(&["not attached", "etached", "nattached", "No tab with given id"])
    }

    /// The tab is not in this session's group any more.
    pub(crate) fn has_left(&self) -> bool {
        self.says(&["is not part of browser session"])
    }

    /// The document was replaced while it was asked something.
    pub(crate) fn is_of_navigation(&self) -> bool {
        self.says(&["context was destroyed", "Cannot find context", "Inspected target navigated"]) || matches!(self, Self::ElementGone)
    }

    /// The same error for a command about an element, which may be gone.
    pub(crate) fn of_element(self) -> Self {
        let is_gone = self.says(&[
            "No node",
            "Could not find node",
            "does not belong to the document",
            "Node is detached",
            "Session with given id not found",
        ]);
        if is_gone { Self::ElementGone } else { self }
    }

    pub(crate) fn of_upload(self) -> Self {
        if self.says(&["ot allowed"]) { Self::UploadBlocked } else { self }
    }
}
