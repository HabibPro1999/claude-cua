//! The Chrome of the user, with all its connected profiles. Every request about a tab goes to
//! the profile that the tab is in.

use crate::{
    error::{ChromeError, Result},
    host::{Host, Identity, PATIENCE, Sockets},
    page,
    profiles::{self, Browser, Extension, Profile},
    sessions::{self, Kept},
    tab::{State, Tab},
    wire::Listener,
};
use futures_util::future::join_all;
use serde::{
    Deserialize, Serialize,
    de::{DeserializeOwned, IgnoredAny},
};
use serde_json::{Value, json, value::RawValue};
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::watch;

/// The number that Chrome gives a tab.
pub type TabId = i64;

/// The name of this session's group of tabs, unless it gets another one.
const SESSION_NAME: &str = "🤖 Claude";

/// Why a tab of the agent stays open when its session ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Keep {
    /// It is a result for the user.
    Deliverable,
    /// The user goes on with it.
    Handoff,
}

/// Where things are.
#[derive(Debug)]
pub struct Options {
    /// An id that ends with the id of this process: "claude-cua-", 14 digits, "-", process id.
    pub session: String,
    /// Where the native hosts listen.
    pub sockets: Sockets,
    /// The browsers whose profiles have names.
    pub browsers: Vec<Browser>,
    /// Where sessions that hold tabs are recorded, if anywhere.
    pub records: Option<PathBuf>,
}

/// A tab of the user or of a session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TabInfo {
    /// Its number.
    pub id: TabId,
    /// The title of the page.
    pub title: String,
    /// The address of the page.
    pub url: String,
    /// The profile that it is in.
    pub profile: String,
    /// The title of the group that it is in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Whether this session holds it.
    #[serde(rename = "session", skip_serializing_if = "std::ops::Not::not")]
    pub is_ours: bool,
}

/// A profile that has the extension.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInfo {
    /// The directory of the profile, such as "Profile 3".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    /// The name that Chrome shows.
    pub display_name: String,
    /// The email address of its account.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The browser, the directory and the name.
    pub label: String,
    /// Whether its tabs can be used now.
    pub connected: bool,
    /// Whether a new tab opens here unless another profile is named.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub default: bool,
    /// The version of the extension.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Why it is not connected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

/// A tab as the extension describes it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    id: TabId,
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    tab_group: Option<String>,
}

/// A file that Chrome saves, or has saved.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Download {
    pub id: String,
    pub filename: String,
    pub status: DownloadStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DownloadStatus {
    Started,
    InProgress,
    Complete,
    Failed,
    Canceled,
}

/// Downloads that started while this session was connected, by their ids.
pub(crate) type Downloads = BTreeMap<String, Download>;

/// Where a tab is.
#[derive(Clone, Debug)]
enum Owner {
    One(Arc<Host>),
    /// Two browsers use the same number.
    Several,
}

/// What the hosts report by themselves, for the tabs that are bound.
#[derive(Debug, Default)]
struct Inbox {
    tabs: Mutex<HashMap<TabId, Arc<watch::Sender<State>>>>,
    downloads: watch::Sender<Downloads>,
}

impl Inbox {
    fn tabs(&self) -> MutexGuard<'_, HashMap<TabId, Arc<watch::Sender<State>>>> {
        self.tabs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn update(&self, tab: TabId, change: impl FnOnce(&mut State)) {
        if let Some(state) = self.tabs().get(&tab) {
            state.send_modify(change);
        }
    }
}

impl Listener for Inbox {
    fn notified(&self, method: &str, params: &RawValue) {
        #[derive(Deserialize)]
        struct Event {
            source: Source,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Source {
            tab_id: Option<TabId>,
            session_id: Option<String>,
        }
        match method {
            "onCDPEvent" => {
                let Ok(Event { source: Source { tab_id: Some(tab), session_id } }) = serde_json::from_str(params.get()) else { return };
                // Most events are of no interest, and do not wake up those who wait.
                if self.tabs().contains_key(&tab)
                    && let Ok(event) = serde_json::from_str(params.get())
                {
                    self.update(tab, |state| state.apply(event, session_id.is_some()));
                }
            }
            "onDownloadChange" => {
                let Ok(download) = serde_json::from_str::<Download>(params.get()) else { return };
                self.downloads.send_if_modified(|downloads| {
                    let is_ours = download.status == DownloadStatus::Started || downloads.contains_key(&download.id);
                    if is_ours {
                        downloads.insert(download.id.clone(), download);
                    }
                    is_ours
                });
            }
            _ => {}
        }
    }
}

/// The connection to the user's Chrome.
#[derive(Debug)]
pub struct Chrome {
    identity: Arc<Identity>,
    sockets: Sockets,
    browsers: Vec<Browser>,
    records: Option<PathBuf>,
    name: Mutex<String>,
    hosts: Mutex<Vec<Arc<Host>>>,
    /// One at a time looks for hosts.
    looking: tokio::sync::Mutex<()>,
    owners: Mutex<HashMap<TabId, Owner>>,
    keep: Mutex<Kept>,
    inbox: Arc<Inbox>,
    is_recorded: AtomicBool,
    has_swept: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Chrome {
    /// Nothing is connected until it is needed.
    #[must_use]
    pub fn new(options: Options) -> Arc<Self> {
        let Options { session, sockets, browsers, records } = options;
        Arc::new(Self {
            identity: Arc::new(Identity::new(session)),
            sockets,
            browsers,
            records,
            name: Mutex::new(SESSION_NAME.to_owned()),
            hosts: Mutex::default(),
            looking: tokio::sync::Mutex::default(),
            owners: Mutex::default(),
            keep: Mutex::default(),
            inbox: Arc::default(),
            is_recorded: AtomicBool::new(false),
            has_swept: AtomicBool::new(false),
        })
    }

    /// Connect to every host that runs, one for each profile in which the extension is on.
    async fn hosts(&self) -> Result<Vec<Arc<Host>>> {
        let _turn = self.looking.lock().await;
        let known = self.open_hosts();
        let hosts = self.sockets.all().into_iter().map(|socket| {
            let known = known.iter().find(|host| host.socket == socket).cloned();
            self.connect(socket, known)
        });
        let hosts: Vec<_> = join_all(hosts).await.into_iter().flatten().collect();
        lock(&self.hosts).clone_from(&hosts);
        if hosts.is_empty() { Err(ChromeError::NotConnected) } else { Ok(hosts) }
    }

    async fn connect(&self, socket: PathBuf, known: Option<Arc<Host>>) -> Option<Arc<Host>> {
        match known {
            Some(host) => Some(host),
            None => Host::connect(socket, self.identity.clone(), &self.browsers, self.inbox.clone()).await,
        }
    }

    fn open_hosts(&self) -> Vec<Arc<Host>> {
        lock(&self.hosts).iter().filter(|host| host.is_open()).cloned().collect()
    }

    fn default_host(&self, hosts: &[Arc<Host>]) -> Option<Arc<Host>> {
        let newest = self.sockets.newest();
        hosts.iter().find(|host| Some(&host.socket) == newest.as_ref()).or(hosts.first()).cloned()
    }

    /// The host of a profile, by its directory, name or email address; without one, the
    /// newest host.
    async fn host_for(&self, profile: Option<&str>) -> Result<Arc<Host>> {
        let hosts = self.hosts().await?;
        let Some(wanted) = profile.filter(|profile| !profile.is_empty()) else {
            return self.default_host(&hosts).ok_or(ChromeError::NotConnected);
        };
        let named: Vec<_> = hosts.iter().filter_map(|host| Some((host.profile.as_ref().ok()?, host))).collect();
        let connected = || hosts.iter().map(|host| host.label()).collect::<Vec<_>>().join(", ");
        match &*profiles::matching(&named, wanted, |(profile, _)| profile) {
            [(_, host)] => return Ok(Arc::clone(host)),
            [] => {}
            several => {
                let profiles: Vec<_> = several.iter().map(|(profile, _)| format!("- {}", profile.describe())).collect();
                let profiles = profiles.join("\n");
                return Err(ChromeError::SeveralProfiles { wanted: wanted.to_owned(), profiles });
            }
        }
        let installed = self.installed();
        match *profiles::matching(&installed, wanted, |(profile, _)| profile) {
            [(profile, Extension::On)] => Err(ChromeError::ProfileClosed { profile: profile.to_string(), connected: connected() }),
            [(profile, Extension::Off { waits_for_the_user })] => {
                let why = if *waits_for_the_user { " (Chrome waits for the user to approve it)" } else { "" };
                Err(ChromeError::ExtensionOff { profile: profile.to_string(), why, connected: connected() })
            }
            _ => Err(ChromeError::NoProfile { wanted: wanted.to_owned(), connected: connected() }),
        }
    }

    /// The profiles that have the extension.
    fn installed(&self) -> Vec<(Profile, Extension)> {
        let profiles = self.browsers.iter().flat_map(Browser::profiles);
        profiles.filter_map(|profile| profile.extension().map(|extension| (profile, extension))).collect()
    }

    /// The profiles that are connected, and those that have the extension but are not.
    pub async fn profiles(&self) -> Vec<ProfileInfo> {
        let hosts = self.hosts().await.unwrap_or_default();
        let default = self.default_host(&hosts);
        let connected = hosts.iter().map(|host| {
            let profile = host.profile.as_ref().ok();
            ProfileInfo {
                directory: profile.map(|profile| profile.directory.clone()),
                display_name: profile.map_or_else(|| host.label(), |profile| profile.name.clone()),
                account: profile.map(|profile| profile.account.clone()).filter(|account| !account.is_empty()),
                label: host.label(),
                connected: true,
                default: default.as_ref().is_some_and(|default| Arc::ptr_eq(default, host)),
                version: host.version.clone(),
                reason: None,
            }
        });
        let is_connected = |profile: &Profile| hosts.iter().any(|host| host.profile.as_ref() == Ok(profile));
        let others = self.installed().into_iter().filter(|(profile, _)| !is_connected(profile)).map(|(profile, extension)| ProfileInfo {
            label: profile.to_string(),
            directory: Some(profile.directory),
            display_name: profile.name,
            account: Some(profile.account).filter(|account| !account.is_empty()),
            connected: false,
            default: false,
            version: None,
            reason: Some(match extension {
                Extension::On => "no Chrome window of this profile is open",
                Extension::Off { .. } => "extension turned off in this profile; the user must turn it on in chrome://extensions",
            }),
        });
        connected.chain(others).collect()
    }

    /// The tabs of one profile, or of all.
    ///
    /// # Errors
    /// When no profile is connected, or none matches.
    pub async fn tabs(&self, profile: Option<&str>) -> Result<Vec<TabInfo>> {
        let hosts = match profile {
            Some(_) => vec![self.host_for(profile).await?],
            None => self.hosts().await?,
        };
        let lists = join_all(hosts.iter().map(|host| self.tabs_of(host))).await;
        // One profile that does not answer does not hide the others.
        if lists.iter().all(Result::is_err) {
            return lists.into_iter().next().unwrap_or(Err(ChromeError::NotConnected));
        }
        Ok(lists.into_iter().flatten().flatten().collect())
    }

    async fn tabs_of(&self, host: &Arc<Host>) -> Result<Vec<TabInfo>> {
        let none = json!({});
        let (all, ours) = tokio::try_join!(
            host.call::<Vec<Listed>>("getUserTabs", &none, PATIENCE),
            host.call::<Vec<Listed>>("getTabs", &none, PATIENCE)
        )?;
        let tabs = all.into_iter().map(|Listed { id, title, url, tab_group }| {
            self.remember(id, host);
            TabInfo { id, title, url, profile: host.label(), group: tab_group, is_ours: ours.iter().any(|tab| tab.id == id) }
        });
        Ok(tabs.collect())
    }

    fn remember(&self, tab: TabId, host: &Arc<Host>) {
        let mut owners = lock(&self.owners);
        let owner = match owners.get(&tab) {
            Some(Owner::Several) => Owner::Several,
            Some(Owner::One(known)) if known.is_open() && !Arc::ptr_eq(known, host) => Owner::Several,
            _ => Owner::One(host.clone()),
        };
        owners.insert(tab, owner);
    }

    async fn host_of(&self, tab: TabId) -> Result<Arc<Host>> {
        let known = |chrome: &Self| lock(&chrome.owners).get(&tab).cloned();
        let owner = match known(self) {
            Some(Owner::One(host)) if !host.is_open() => None,
            owner => owner,
        };
        let owner = if owner.is_some() {
            owner
        } else {
            self.tabs(None).await?;
            known(self)
        };
        match owner {
            Some(Owner::One(host)) if host.is_open() => Ok(host),
            Some(Owner::Several) => Err(ChromeError::SameTabId(tab)),
            _ => Err(ChromeError::NoTab(tab)),
        }
    }

    /// Open an empty tab in the background, in this session's group.
    ///
    /// # Errors
    /// When the profile is not connected.
    pub async fn create_tab(self: &Arc<Self>, profile: Option<&str>) -> Result<(TabId, String)> {
        let host = self.host_for(profile).await?;
        host.name_session(&self.name()).await?;
        let Listed { id, .. } = host.call("createTab", &json!({}), PATIENCE).await?;
        self.remember(id, &host);
        self.holds_tabs();
        Ok((id, host.label()))
    }

    /// Put a tab of the user into this session's group. One that another session holds is
    /// taken when that session is over, or when `takeover` says so.
    ///
    /// # Errors
    /// When there is no such tab, or a running session uses it.
    pub async fn claim_tab(self: &Arc<Self>, tab: TabId, takeover: bool) -> Result<()> {
        let host = self.host_of(tab).await?;
        self.claim(&host, tab, takeover).await?;
        self.holds_tabs();
        Ok(())
    }

    async fn claim(&self, host: &Host, tab: TabId, takeover: bool) -> Result<()> {
        host.name_session(&self.name()).await?;
        let params = json!({ "tabId": tab });
        let refusal = match host.call::<IgnoredAny>("claimUserTab", &params, PATIENCE).await {
            Err(ChromeError::Refused(refusal)) => refusal,
            claimed => return claimed.map(drop),
        };
        let Some((_, owner)) = refusal.split_once("already part of browser session ") else { return Err(ChromeError::Refused(refusal)) };
        let owner = owner.split_whitespace().next().unwrap_or_default();
        if !takeover && !sessions::is_over(owner) {
            return Err(ChromeError::InUse { tab, owner: owner.to_owned() });
        }
        // Nothing is closed: a tab that is kept leaves the group of that session.
        let tabs: Vec<Listed> = host.call_as(owner, "getTabs", &json!({})).await?;
        let keep = tabs.into_iter().map(|tab| (tab.id, Keep::Deliverable)).collect();
        finalize_as(host, owner, &keep).await?;
        host.call::<IgnoredAny>("claimUserTab", &params, PATIENCE).await.map(drop)
    }

    /// Work with a tab of this session. What an earlier binding of it knew is forgotten.
    #[must_use]
    pub fn bind(self: &Arc<Self>, tab: TabId, profile: Option<String>) -> Tab {
        let state = Arc::new(watch::Sender::new(State::default()));
        self.inbox.tabs().insert(tab, state.clone());
        Tab::new(tab, profile, self.clone(), state)
    }

    fn name(&self) -> String {
        lock(&self.name).clone()
    }

    /// Name this session's group of tabs.
    ///
    /// # Errors
    /// When Chrome does not answer.
    pub async fn name_session(&self, name: String) -> Result<()> {
        lock(&self.name).clone_from(&name);
        let hosts = self.used_hosts();
        join_all(hosts.iter().map(|host| host.name_session(&name))).await.into_iter().collect()
    }

    fn used_hosts(&self) -> Vec<Arc<Host>> {
        self.open_hosts().into_iter().filter(|host| host.is_used()).collect()
    }

    /// Keep a tab open when this session ends, or not.
    pub fn keep(&self, tab: TabId, reason: Option<Keep>) {
        match reason {
            Some(reason) => lock(&self.keep).insert(tab, reason),
            None => lock(&self.keep).remove(&tab),
        };
        if self.is_recorded.load(Ordering::Relaxed) {
            self.record();
        }
    }

    /// A tab is closed.
    pub(crate) fn forget(&self, tab: TabId) {
        self.keep(tab, None);
        self.inbox.tabs().remove(&tab);
        for host in self.open_hosts() {
            host.attached().remove(&tab);
        }
    }

    /// Send a command to a tab, or to a frame of another site in it, which has a session of
    /// its own.
    pub(crate) async fn cdp<T: DeserializeOwned>(
        &self,
        tab: TabId,
        frame: Option<&str>,
        method: &str,
        params: &Value,
        limit: Duration,
    ) -> Result<T> {
        let host = self.host_of(tab).await?;
        let mut target = json!({ "tabId": tab });
        if let Some(session) = frame {
            target["sessionId"] = session.into();
        }
        // The extension gives up after a time of its own unless it is told another one.
        let command = json!({ "target": target, "method": method, "commandParams": params, "timeoutMs": limit.as_millis() });
        let execute = || host.call::<T>("executeCdp", &command, limit + Duration::from_secs(1));
        let attach = async || {
            host.call::<IgnoredAny>("attach", &json!({ "tabId": tab }), PATIENCE).await?;
            host.attached().insert(tab);
            Ok::<_, ChromeError>(())
        };
        let is_attached = host.attached().contains(&tab);
        let first = async {
            if !is_attached {
                attach().await?;
            }
            execute().await
        };
        let error = match first.await {
            Err(error) if error.is_detached() || error.has_left() => error,
            done => return done,
        };
        // The debugger goes away when the tab crashes, DevTools opens or the extension starts
        // again, and a tab leaves the session when the user moves it out of the group.
        host.attached().remove(&tab);
        if error.has_left() {
            self.claim(&host, tab, false).await?;
        }
        attach().await?;
        self.inbox.update(tab, State::detached);
        execute().await
    }

    /// Ask the extension about a tab.
    pub(crate) async fn call<T: DeserializeOwned>(&self, tab: TabId, method: &str, params: &Value, limit: Duration) -> Result<T> {
        self.host_of(tab).await?.call(method, params, limit).await
    }

    pub(crate) fn downloads(&self) -> watch::Receiver<Downloads> {
        self.inbox.downloads.subscribe()
    }

    /// End the session: close the tabs that it opened, and give back those of the user. The
    /// tabs in `keep`, and those that were marked before, stay open.
    pub async fn finalize(&self, keep: impl IntoIterator<Item = (TabId, Keep)>) {
        let mut kept = std::mem::take(&mut *lock(&self.keep));
        kept.extend(keep);
        join_all(self.used_hosts().iter().map(|host| finalize(host, &kept))).await;
        if let Some(records) = self.records.as_ref().filter(|_| self.is_recorded.swap(false, Ordering::Relaxed)) {
            // Without the file there is nothing to forget.
            let _ = sessions::forget(records, &self.identity.session);
        }
    }

    /// From now on there is something to clean up after this session, and time to look for
    /// what others left.
    fn holds_tabs(self: &Arc<Self>) {
        self.record();
        if !self.has_swept.swap(true, Ordering::Relaxed) {
            let chrome = self.clone();
            tokio::spawn(async move { chrome.sweep().await });
        }
    }

    fn record(&self) {
        if let Some(records) = &self.records {
            // Cleaning up after a crash is a help, not a requirement.
            let is_saved = sessions::save(records, &self.identity.session, &lock(&self.keep)).is_ok();
            self.is_recorded.store(is_saved, Ordering::Relaxed);
        }
    }

    /// End the sessions whose servers were killed.
    async fn sweep(&self) {
        let Some(records) = &self.records else { return };
        for ended in sessions::ended(records) {
            let mut is_done = false;
            for host in self.open_hosts() {
                let tabs: Vec<Listed> = host.call_as(&ended.session, "getTabs", &json!({})).await.unwrap_or_default();
                if !tabs.is_empty() {
                    let keep = tabs.iter().filter_map(|tab| Some((tab.id, *ended.keep.get(&tab.id)?))).collect();
                    is_done |= finalize_as(&host, &ended.session, &keep).await.is_ok();
                }
            }
            ended.settle(is_done);
        }
    }
}

fn entries(keep: &Kept) -> Value {
    keep.iter().map(|(tab, reason)| json!({ "tabId": tab, "status": reason })).collect()
}

async fn finalize_as(host: &Host, session: &str, keep: &Kept) -> Result<()> {
    host.call_as::<IgnoredAny>(session, "finalizeTabs", &json!({ "keep": entries(keep) })).await.map(drop)
}

/// End this session in one profile. What fails here cannot be helped any more.
async fn finalize(host: &Host, keep: &Kept) {
    let limit = PATIENCE / 2;
    let tabs: Vec<_> = host.attached().iter().copied().collect();
    let release = tabs.into_iter().map(|tab| async move {
        let params = json!({ "expression": page::RELEASE_DIALOGS });
        let command = json!({ "target": { "tabId": tab }, "method": "Runtime.evaluate", "commandParams": params });
        host.call::<IgnoredAny>("executeCdp", &command, Duration::from_millis(1500)).await
    });
    join_all(release).await;
    // One tab that is not there any more fails the whole request.
    let open: Vec<Listed> = host.call("getTabs", &json!({}), limit).await.unwrap_or_default();
    let keep = open.iter().filter_map(|tab| Some((tab.id, *keep.get(&tab.id)?))).collect();
    let _ = host.call::<IgnoredAny>("finalizeTabs", &json!({ "keep": entries(&keep) }), limit).await;
    host.finalized();
}
