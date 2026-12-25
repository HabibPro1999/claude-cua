//! The user, who has the same Chrome open and tabs of their own in it.

use cua_chrome::{Chrome, Keep, LoadState, Options, Sockets, TabId, TabInfo};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

pub struct User(Arc<Chrome>);

impl User {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let session = format!("claude-cua-{number:014}-{}", std::process::id());
        Self(Chrome::new(Options { session, sockets: Sockets::from_environment(), browsers: Vec::new(), records: None }))
    }

    /// Open a page. The tab opens in the background, and belongs to no session.
    pub async fn open(&self, url: &str) -> TabId {
        let (tab, profile) = self.0.create_tab(None).await.unwrap();
        self.0.bind(tab, Some(profile)).goto(url, LoadState::Load, Some(Duration::from_secs(20))).await.unwrap();
        self.0.finalize([(tab, Keep::Deliverable)]).await;
        tab
    }

    /// The open tabs of a site.
    pub async fn tabs(&self, site: &str) -> Vec<TabInfo> {
        let mut tabs = self.0.tabs(None).await.unwrap();
        tabs.retain(|tab| tab.url.starts_with(site));
        tabs
    }

    /// Close every tab of a site.
    pub async fn close(&self, site: &str) {
        for tab in self.tabs(site).await {
            self.0.claim_tab(tab.id, false).await.unwrap();
            self.0.bind(tab.id, None).close().await;
        }
    }
}
