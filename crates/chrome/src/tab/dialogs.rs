//! The dialogs of a page. They are answered without being shown as long as the agent works in
//! the page; one that opens anyway blocks the page until it is closed.

use super::Tab;
use crate::{
    error::{ChromeError, Result},
    page,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::Instant;

/// After this time without the agent the browser's own dialogs are back, also when the server
/// was killed.
const HOLD: Duration = Duration::from_secs(30);
const RENEW: Duration = Duration::from_secs(10);

/// A dialog that was answered without being shown.
#[derive(Debug, Deserialize, Serialize)]
pub struct Answered {
    #[serde(rename = "type")]
    pub(super) kind: String,
    pub(super) message: String,
    #[serde(rename = "accepted")]
    pub(super) is_accepted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<String>,
    pub(super) time: u64,
}

impl Tab {
    pub(super) fn no_dialog(&self) -> Result<()> {
        self.read(|state| state.dialog.clone()).map_or(Ok(()), |dialog| Err(ChromeError::DialogOpen(dialog)))
    }

    /// Answer the dialogs of the page for some time longer, in this document and in those
    /// that it loads next. This waits only when the time has run out.
    pub(super) async fn hold_dialogs(&self) {
        let (is_blocked, held) = self.read(|state| (state.dialog.is_some(), state.answers.held.map(|held| held.elapsed())));
        if is_blocked || held.is_some_and(|age| age < RENEW) {
            return;
        }
        self.update(|state| state.answers.held = Some(Instant::now()));
        let tab = self.clone();
        let renewal = tokio::spawn(async move { tab.renew_answers().await });
        if held.is_none_or(|age| age + RENEW > HOLD) {
            // It cannot be cancelled, and there is nothing to do when it fails.
            let _ = renewal.await;
        }
    }

    async fn renew_answers(&self) {
        #[derive(Deserialize)]
        struct Added {
            identifier: String,
        }
        let until = super::state::now_ms() + u64::try_from(HOLD.as_millis()).unwrap_or_default();
        let source = page::HOLD_DIALOGS.call(&[until]);
        let next = self.cdp::<Added>("Page.addScriptToEvaluateOnNewDocument", json!({ "source": source }));
        let this = self.tell("Runtime.evaluate", json!({ "expression": source }));
        let (added, _) = tokio::join!(next, this);
        let script = added.ok().map(|added| added.identifier);
        if let Some(old) = self.update(|state| std::mem::replace(&mut state.answers.script, script)) {
            let _ = self.tell("Page.removeScriptToEvaluateOnNewDocument", json!({ "identifier": old })).await;
        }
    }

    /// Decide the next dialog of the page. Without a decision it is dismissed.
    ///
    /// # Errors
    /// When the tab cannot be reached.
    pub async fn decide_next_dialog(&self, accept: bool, prompt: Option<&str>) -> Result<()> {
        self.ready().await?;
        let decision = json!({ "accept": accept, "promptText": prompt });
        self.evaluate::<Value>(&format!("(window.__claudeCuaDialogs?.next.push({decision}), true)")).await.map(drop)
    }

    /// The dialogs of this document that were answered.
    ///
    /// # Errors
    /// When the tab cannot be reached.
    pub async fn answered_dialogs(&self) -> Result<Vec<Answered>> {
        self.ready().await?;
        self.evaluate("window.__claudeCuaDialogs?.log ?? []").await
    }

    /// The dialog that blocks the page.
    #[must_use]
    pub fn dialog(&self) -> Option<super::Dialog> {
        self.read(|state| state.dialog.clone())
    }

    /// Close the dialog that blocks the page.
    ///
    /// # Errors
    /// When there is none.
    pub async fn close_dialog(&self, accept: bool, prompt: Option<&str>) -> Result<()> {
        if self.dialog().is_none() {
            return Err(ChromeError::NoDialog);
        }
        let mut answer = json!({ "accept": accept });
        if let Some(text) = prompt {
            answer["promptText"] = text.into();
        }
        self.tell("Page.handleJavaScriptDialog", answer).await?;
        self.update(|state| state.dialog = None);
        self.acted();
        Ok(())
    }
}
