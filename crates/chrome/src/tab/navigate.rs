//! Going to pages, and waiting for them and for what they show.

use super::{Tab, state::Purpose};
use crate::{
    error::{ChromeError, Result},
    host::PATIENCE,
    page,
};
use cua_observe::Pattern;
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::{Instant, sleep, timeout};

/// How often a page is asked something that it does not report.
const INTERVAL: Duration = Duration::from_millis(100);
/// How long a navigation may take to show in the events.
const STARTS: Duration = Duration::from_millis(500);
/// After this time a document that is complete counts, whatever the events said.
const MISSED: Duration = Duration::from_millis(1_500);

/// How far a document has to be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoadState {
    /// The document is there. Pictures and frames can still be missing.
    #[default]
    DomContentLoaded,
    /// Everything that the document asked for is there.
    #[serde(alias = "networkidle")]
    Load,
}

/// How a navigation ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Loaded {
    /// The document is there.
    Loaded,
    /// A dialog is open, and the page waits for its answer.
    Dialog,
    /// It takes longer than that.
    Timeout,
}

impl Tab {
    /// Go to an address.
    ///
    /// # Errors
    /// When Chrome cannot open it.
    pub async fn goto(&self, url: &str, wanted: LoadState, limit: Option<Duration>) -> Result<Loaded> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Navigation {
            loader_id: Option<String>,
            error_text: Option<String>,
        }
        self.ready().await?;
        self.no_dialog()?;
        let limit = limit.unwrap_or(PATIENCE);
        self.navigates();
        let Navigation { loader_id, error_text } = self.chrome.cdp(self.id, None, "Page.navigate", &json!({ "url": url }), limit).await?;
        // A place in the same document has no loader.
        if loader_id.is_none() || error_text.is_some() {
            self.update(|state| state.is_navigating = false);
        }
        if let Some(why) = error_text {
            return Err(ChromeError::Navigation { url: url.to_owned(), why });
        }
        self.arrive(wanted, limit).await
    }

    fn navigates(&self) {
        self.update(|state| {
            state.is_navigating = true;
            state.activity.navigates();
        });
    }

    async fn arrive(&self, wanted: LoadState, limit: Duration) -> Result<Loaded> {
        let end = self.wait_for_load(wanted, limit).await?;
        self.acted();
        Ok(end)
    }

    /// Load the page again.
    ///
    /// # Errors
    /// When the tab cannot be reached.
    pub async fn reload(&self, ignore_cache: bool, wanted: LoadState, limit: Option<Duration>) -> Result<Loaded> {
        self.ready().await?;
        self.no_dialog()?;
        self.navigates();
        self.tell("Page.reload", json!({ "ignoreCache": ignore_cache })).await?;
        self.arrive(wanted, limit.unwrap_or(PATIENCE)).await
    }

    /// Go back or forward in the history of the tab, and return the address there.
    ///
    /// # Errors
    /// When the history ends here.
    pub async fn go(&self, steps: i64, wanted: LoadState, limit: Option<Duration>) -> Result<(String, Loaded)> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct History {
            current_index: i64,
            entries: Vec<Entry>,
        }
        #[derive(Deserialize)]
        struct Entry {
            id: i64,
            url: String,
        }
        self.ready().await?;
        self.no_dialog()?;
        let History { current_index, entries } = self.cdp("Page.getNavigationHistory", json!({})).await?;
        let place = usize::try_from(current_index + steps).ok();
        let Some(Entry { id, url }) = place.and_then(|place| entries.into_iter().nth(place)) else {
            return Err(ChromeError::NoHistory(if steps < 0 { "previous" } else { "next" }));
        };
        self.navigates();
        self.tell("Page.navigateToHistoryEntry", json!({ "entryId": id })).await?;
        Ok((url, self.arrive(wanted, limit.unwrap_or(PATIENCE)).await?))
    }

    /// Wait until the document is loaded.
    ///
    /// # Errors
    /// When the tab cannot be reached.
    pub async fn wait_for_load(&self, wanted: LoadState, limit: Duration) -> Result<Loaded> {
        self.ready().await?;
        let started = Instant::now();
        let ended = timeout(limit, async {
            loop {
                // An old document says that it is complete until the new one is there.
                let _ = timeout(STARTS, self.until(|state| !state.is_navigating || state.dialog.is_some())).await;
                if self.dialog().is_some() {
                    return Loaded::Dialog;
                }
                let progress = self.evaluate::<String>("document.readyState").await.unwrap_or_default();
                let is_there = progress == "complete" || wanted == LoadState::DomContentLoaded && progress == "interactive";
                if is_there && (self.read(|state| !state.is_navigating) || started.elapsed() > MISSED) {
                    self.update(|state| state.is_navigating = false);
                    return Loaded::Loaded;
                }
                sleep(INTERVAL).await;
            }
        });
        Ok(ended.await.unwrap_or(Loaded::Timeout))
    }

    /// The address, as Chrome has reported it. It is empty before the first command.
    #[must_use]
    pub fn address(&self) -> String {
        self.read(|state| state.url.clone())
    }

    /// The address of the page.
    ///
    /// # Errors
    /// When the tab cannot be reached.
    pub async fn url(&self) -> Result<String> {
        self.ready().await?;
        if self.dialog().is_some() { Ok(self.read(|state| state.url.clone())) } else { self.evaluate("location.href").await }
    }

    /// The title of the page.
    ///
    /// # Errors
    /// When the tab cannot be reached.
    pub async fn title(&self) -> Result<String> {
        self.ready().await?;
        self.evaluate("document.title").await
    }

    /// Wait until the address matches, and return it.
    ///
    /// # Errors
    /// When it does not in time.
    pub async fn wait_for_url(&self, wanted: &Pattern, limit: Duration) -> Result<String> {
        self.ready().await?;
        let check = || async {
            let url: String = self.evaluate("location.href").await?;
            Ok(wanted.is_in(&url)?.then_some(url))
        };
        let what = || format!("The URL did not match {wanted} (now {})", self.read(|state| state.url.clone()));
        self.poll(check, limit, INTERVAL, what).await
    }

    /// Wait until the page shows a text, and return the line with it, or until it does not
    /// show it any more.
    ///
    /// # Errors
    /// When that does not happen in time.
    pub async fn wait_for_text(&self, wanted: &Pattern, gone: bool, limit: Duration, interval: Option<Duration>) -> Result<Option<String>> {
        self.ready().await?;
        let find = page::FIND_IN_TEXT.call(&wanted.for_page(false));
        let check = || async {
            let mut line: Option<String> = self.evaluate(&find).await?;
            if line.is_none() {
                let frames = self.read(|state| state.frames.values().cloned().collect::<Vec<_>>());
                let lines = frames.iter().map(|frame| self.evaluate_in::<Option<String>>(Some(frame), &find));
                line = join_all(lines).await.into_iter().flatten().flatten().next();
            }
            Ok(match (line, gone) {
                (None, true) => Some(None),
                (Some(line), false) => Some(Some(line)),
                _ => None,
            })
        };
        let what = || format!("The text {wanted} did not {}", if gone { "go away" } else { "appear" });
        let line = self.poll(check, limit, interval.unwrap_or(INTERVAL), what).await?;
        self.acted();
        Ok(line)
    }

    /// Wait until an expression of the agent is true for JavaScript, and return its value.
    ///
    /// # Errors
    /// When it is not in time.
    pub async fn wait_for_function(&self, expression: &str, limit: Duration, interval: Option<Duration>) -> Result<Value> {
        self.ready().await?;
        // Only JavaScript knows what is true for it.
        let expression = format!("(async () => {{ const value = await ({expression}); return value ? {{ value }} : null; }})()");
        let check = || async { Ok(self.run(&expression).await?.and_then(|mut found| found.get_mut("value").map(Value::take))) };
        let what = || "The page function did not return a truthy value".to_owned();
        let value = self.poll(check, limit, interval.unwrap_or(INTERVAL), what).await?;
        self.acted();
        Ok(value)
    }

    /// Wait until nothing moves any more after the last action.
    pub async fn settled(&self) {
        self.settle(Purpose::Read).await;
    }
}
