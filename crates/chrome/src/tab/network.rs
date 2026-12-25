//! The requests of the page: which are running, and what the last ones were.

use super::Tab;
use crate::error::{ChromeError, Result};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use cua_observe::Pattern;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    fmt::Write as _,
    time::Duration,
};
use tokio::time::Instant;

pub(super) const MAX_REQUESTS: usize = 400;
/// A request that runs longer than this is a long poll or a stream, and nobody waits for it.
pub(super) const LONG: Duration = Duration::from_secs(5);
/// Nor is it remembered after this time, if its end was missed.
const LOST: Duration = Duration::from_mins(1);
const SHOWN: usize = 30;
const MAX_URL: usize = 200;

/// What a request is for, in lower case, such as "fetch" or "document".
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(from = "String")]
pub struct Kind(String);

impl From<String> for Kind {
    fn from(kind: String) -> Self {
        Self(kind.to_lowercase())
    }
}

impl Kind {
    /// Whether it decides what the page shows next. Images, fonts, pings and streams do not.
    fn matters(&self) -> bool {
        self.is_data() || ["script", "stylesheet"].contains(&&*self.0)
    }

    /// Whether it is the data or the document of a page.
    fn is_data(&self) -> bool {
        ["document", "xhr", "fetch"].contains(&&*self.0)
    }
}

/// A request that the page has made.
#[derive(Clone, Debug)]
pub(super) struct Request {
    id: String,
    kind: Kind,
    method: String,
    url: String,
    status: Option<u16>,
    media_type: String,
    started: Instant,
    ended: Option<Instant>,
    has_failed: bool,
    /// The number of requests before it.
    place: u64,
}

impl Request {
    pub(super) fn new(id: String, kind: Kind, method: String, url: String) -> Self {
        Self {
            id,
            kind,
            method,
            url,
            status: None,
            media_type: String::new(),
            started: Instant::now(),
            ended: None,
            has_failed: false,
            place: 0,
        }
    }
}

/// A request as the model sees it.
#[derive(Clone, Debug, Serialize)]
pub struct RequestInfo {
    id: String,
    method: String,
    url: String,
    #[serde(rename = "type")]
    kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<u16>,
    #[serde(rename = "ms", skip_serializing_if = "Option::is_none")]
    milliseconds: Option<u128>,
    #[serde(rename = "failed", skip_serializing_if = "std::ops::Not::not")]
    has_failed: bool,
}

impl From<&Request> for RequestInfo {
    fn from(request: &Request) -> Self {
        Self {
            id: request.id.clone(),
            method: request.method.clone(),
            url: request.url.clone(),
            kind: request.kind.clone(),
            status: request.status,
            milliseconds: request.ended.map(|ended| (ended - request.started).as_millis()),
            has_failed: request.has_failed,
        }
    }
}

/// A response that was waited for.
#[derive(Debug, Serialize)]
pub struct Response {
    #[serde(flatten)]
    request: RequestInfo,
    /// Data when it is JSON, else a text.
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<Value>,
}

/// Which requests to list.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Wanted {
    url: Option<Pattern>,
    /// Kinds of requests; "all" for every kind, and nothing for data and documents.
    types: Option<Vec<String>>,
    failed: Option<bool>,
    limit: Option<usize>,
    /// Only requests after this moment.
    since: Option<Moment>,
}

/// The last requests that match.
#[derive(Debug)]
pub struct Requests {
    /// The last of them.
    pub shown: Vec<RequestInfo>,
    total: usize,
    has_types: bool,
}

#[derive(Debug, Default)]
pub(super) struct Network {
    /// The last requests, the oldest first.
    log: VecDeque<Request>,
    /// How many there have been.
    count: u64,
    /// Requests of the page itself that decide what it shows next.
    running: HashMap<String, Instant>,
    /// When one of them last started or ended.
    pub changed: Option<Instant>,
}

impl Network {
    pub(super) fn started(&mut self, mut request: Request, is_of_page: bool) {
        request.place = self.count;
        self.count += 1;
        // A redirect has the id of the request before it, and takes its place.
        self.log.retain(|known| known.id != request.id);
        if self.log.len() == MAX_REQUESTS {
            self.log.pop_front();
        }
        if is_of_page && request.kind.matters() {
            self.changed = Some(request.started);
            self.running.retain(|_, started| started.elapsed() < LOST);
            self.running.insert(request.id.clone(), request.started);
        }
        self.log.push_back(request);
    }

    fn find(&mut self, id: &str) -> Option<&mut Request> {
        self.log.iter_mut().rev().find(|request| request.id == id)
    }

    pub(super) fn answered(&mut self, id: &str, url: String, status: u16, media_type: String) {
        if let Some(request) = self.find(id) {
            (request.url, request.status, request.media_type) = (url, Some(status), media_type);
        }
    }

    pub(super) fn ended(&mut self, id: &str, has_failed: bool) {
        let now = Instant::now();
        if let Some(request) = self.find(id) {
            (request.ended, request.has_failed) = (Some(now), has_failed);
        }
        if self.running.remove(id).is_some() {
            self.changed = Some(now);
        }
    }

    pub(super) fn forget_running(&mut self) {
        self.running.clear();
    }

    /// Whether a request runs that started since then, and is not older than `age`.
    pub(super) fn is_busy(&self, since: Option<Instant>, age: Duration) -> bool {
        self.running.values().any(|&started| since.is_none_or(|since| started >= since) && started.elapsed() < age)
    }

    fn list(&self, wanted: &Wanted) -> Result<Requests> {
        let has_kind = |kind: &Kind| match &wanted.types {
            None => kind.is_data(),
            Some(kinds) => kinds.iter().any(|name| name == "all" || name.to_lowercase() == kind.0),
        };
        let has_failed = |request: &Request| request.has_failed || request.status.is_some_and(|status| status >= 400);
        let mut found: Vec<&Request> = self.log.iter().filter(|request| has_kind(&request.kind)).collect();
        found.retain(|request| wanted.failed.is_none_or(|failed| failed == has_failed(request)));
        found.retain(|request| wanted.since.is_none_or(|since| request.place >= since.0));
        if let Some(url) = &wanted.url {
            let matches = url.which(found.iter().map(|request| &*request.url))?;
            found = matches.into_iter().map(|at| found[at]).collect();
        }
        let total = found.len();
        let left_out = total.saturating_sub(wanted.limit.unwrap_or(SHOWN));
        let shown = found.into_iter().skip(left_out).map(RequestInfo::from).collect();
        Ok(Requests { shown, total, has_types: wanted.types.is_some() })
    }

    /// The first request to a URL since then that has ended.
    fn answer(&self, url: &Pattern, since: Moment) -> Result<Option<Request>> {
        let ended: Vec<_> = self.log.iter().filter(|request| request.place >= since.0 && request.ended.is_some()).collect();
        let matches = url.which(ended.iter().map(|request| &*request.url))?;
        Ok(matches.first().map(|&at| ended[at].clone()))
    }
}

impl Requests {
    /// The list as the model reads it.
    #[must_use]
    pub fn render(&self, tab: &Tab) -> String {
        let tab = tab.id();
        if self.shown.is_empty() {
            let kind = if self.has_types { "" } else { "data " };
            return format!(
                "No {kind}requests match in tab {tab} (the log starts when the tab is bound and holds the last {MAX_REQUESTS})."
            );
        }
        let plural = if self.total == 1 { "" } else { "s" };
        let mut out = format!("{} request{plural} in tab {tab}", self.total);
        // Writing to a String cannot fail.
        if self.total > self.shown.len() {
            let _ = write!(out, " (last {} shown)", self.shown.len());
        }
        out.push_str("; read one with tab.responseBody(id):");
        for RequestInfo { id, method, url, kind, status, milliseconds, has_failed } in &self.shown {
            let status = status.map_or_else(|| if *has_failed { "failed" } else { "…" }.to_owned(), |status| status.to_string());
            let _ = write!(out, "\n{id}  {method} {status} {}", kind.0);
            if let Some(milliseconds) = milliseconds {
                let _ = write!(out, " {milliseconds}ms");
            }
            let _ = write!(out, "  {}", crate::text::cut(url, MAX_URL));
        }
        out
    }
}

/// A point in the log of requests: how many there were.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Moment(u64);

impl Tab {
    /// The last requests of the page.
    ///
    /// # Errors
    /// When the regular expression for their URLs takes too long.
    pub fn requests(&self, wanted: &Wanted) -> Result<Requests> {
        self.read(|state| state.network.list(wanted))
    }

    /// The body of a response in the log.
    ///
    /// # Errors
    /// When there is no such request, or Chrome does not have the body any more.
    pub async fn response_body(&self, id: &str) -> Result<Value> {
        self.ready().await?;
        let request = self.update(|state| state.network.find(id).cloned());
        self.body(&request.ok_or_else(|| ChromeError::NoRequest(id.to_owned()))?).await
    }

    async fn body(&self, request: &Request) -> Result<Value> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Body {
            body: String,
            base64_encoded: bool,
        }
        let body = self.cdp::<Body>("Network.getResponseBody", json!({ "requestId": request.id })).await;
        let Ok(Body { body, base64_encoded }) = body else {
            let url = request.url.chars().take(120).collect();
            return Err(if request.ended.is_some() { ChromeError::BodyGone(url) } else { ChromeError::BodyNotYet(url) });
        };
        let bytes = if base64_encoded { BASE64_STANDARD.decode(&body).ok() } else { None };
        let text = bytes.map_or(body, |bytes| String::from_utf8_lossy(&bytes).into_owned());
        let is_json = request.media_type.to_lowercase().contains("json");
        let data = is_json.then(|| serde_json::from_str(&text).ok()).flatten();
        Ok(data.unwrap_or(Value::String(text)))
    }

    /// From when on [`wait_for_response`](Self::wait_for_response) looks. Ask before the
    /// action that causes the response.
    ///
    /// # Errors
    /// When the tab cannot be reached.
    pub async fn moment(&self) -> Result<Moment> {
        self.ready().await?;
        Ok(Moment(self.read(|state| state.network.count)))
    }

    /// Wait for a response from a URL.
    ///
    /// # Errors
    /// When there is none in time.
    pub async fn wait_for_response(&self, url: &Pattern, since: Moment, with_body: bool, limit: Duration) -> Result<Response> {
        let check = || async { self.read(|state| state.network.answer(url, since)) };
        let what = || format!("No response matched {url}");
        let request = self.poll(check, limit, Duration::from_millis(50), what).await?;
        self.acted();
        let body = if with_body && !request.has_failed { self.body(&request).await.ok() } else { None };
        Ok(Response { request: (&request).into(), body })
    }

    /// Wait until the page makes no request for some time.
    ///
    /// # Errors
    /// When it does not stop in time.
    pub async fn wait_for_network_idle(&self, idle: Duration, limit: Duration) -> Result<()> {
        self.ready().await?;
        let check = || async {
            Ok(self.read(|state| {
                let since = state.network.changed.max(state.activity.last);
                let is_quiet = since.is_none_or(|since| since.elapsed() >= idle);
                (is_quiet && !state.network.is_busy(None, 2 * LONG)).then_some(())
            }))
        };
        self.poll(check, limit, Duration::from_millis(50), || "The page did not stop making requests".to_owned()).await?;
        self.acted();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, LONG, Network, Request, Wanted};
    use serde_json::json;

    fn request(id: &str, kind: &str) -> Request {
        Request::new(id.to_owned(), Kind::from(kind.to_owned()), "GET".to_owned(), format!("https://example.com/{id}"))
    }

    fn ids(network: &Network, wanted: serde_json::Value) -> Vec<String> {
        network.list(&serde_json::from_value::<Wanted>(wanted).unwrap()).unwrap().shown.into_iter().map(|request| request.id).collect()
    }

    #[test]
    fn only_requests_that_change_the_page_keep_it_busy() {
        let mut network = Network::default();
        network.started(request("logo", "Image"), true);
        network.started(request("advertisement", "Document"), false);
        assert!(!network.is_busy(None, LONG) && network.changed.is_none());
        network.started(request("orders", "Fetch"), true);
        assert!(network.is_busy(None, LONG));
        network.ended("orders", false);
        assert!(!network.is_busy(None, LONG) && network.changed.is_some());
    }

    #[test]
    fn the_log_is_narrowed() {
        let mut network = Network::default();
        for (id, kind) in [("page", "Document"), ("logo", "Image"), ("orders", "XHR"), ("users", "Fetch")] {
            network.started(request(id, kind), true);
        }
        network.answered("orders", "https://example.com/orders?page=1".to_owned(), 500, "application/json".to_owned());
        network.ended("orders", false);
        assert_eq!(ids(&network, json!({})), ["page", "orders", "users"]);
        assert_eq!(ids(&network, json!({ "limit": 1 })), ["users"]);
        assert_eq!(ids(&network, json!({ "types": ["Image"] })), ["logo"]);
        assert_eq!(ids(&network, json!({ "types": ["all"], "failed": true })), ["orders"]);
        assert_eq!(ids(&network, json!({ "url": { "regex": "page=\\d", "flags": "" } })), ["orders"]);
        network.started(request("orders", "XHR"), true);
        assert_eq!(ids(&network, json!({})), ["page", "users", "orders"], "a redirect takes the place of its request");
    }
}
