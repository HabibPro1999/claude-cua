//! The tabs of Chrome as the model sees them: which ones there are, and what is printed of
//! their states. Of a state only what changed is printed again.

use crate::action::{self, ActionError, Answer, TabAction};
use cua_chrome::{
    Browser, Chrome, ChromeError, Keep, Observation, Options, ProfileInfo, Shot, Sockets, Tab, TabId, TabInfo, View, Wanted, site,
};
use cua_observe::tree_diff;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    env,
    fmt::Write as _,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// How many tabs a message lists.
const LISTED: usize = 30;

#[derive(Debug, thiserror::Error)]
pub(crate) enum TabError {
    #[error(transparent)]
    Chrome(#[from] ChromeError),
    #[error(transparent)]
    Answer(#[from] ActionError),
    #[error("Tab {0} is closed. Use cua.listTabs() and cua.getTab() or cua.createBrowserTab().")]
    Closed(TabId),
    #[error("cua.getTab expects a tab id, {{ url }}, or {{ title }}")]
    NoReference,
    #[error("No tab matches {what}. Open tabs:\n{open}")]
    NoTab { what: String, open: String },
    #[error("{count} tabs match {what}; pass a tab id instead.\n{tabs}")]
    SeveralTabs { count: usize, what: String, tabs: String },
}

/// Which tab to get.
#[derive(Debug, Deserialize)]
pub(crate) struct Reference {
    id: Option<TabId>,
    url: Option<String>,
    title: Option<String>,
}

/// Which tabs to list.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Listing {
    profile: Option<String>,
    url: Option<String>,
    title: Option<String>,
}

impl Listing {
    fn is_search(&self) -> bool {
        self.profile.is_some() || self.url.is_some() || self.title.is_some()
    }

    fn wants(&self, tab: &TabInfo) -> bool {
        let holds =
            |text: &str, wanted: &Option<String>| wanted.as_ref().is_none_or(|wanted| text.to_lowercase().contains(&wanted.to_lowercase()));
        holds(&tab.url, &self.url) && holds(&tab.title, &self.title)
    }
}

/// A tab that can be bound now.
#[derive(Debug, Serialize)]
pub(crate) struct Opened {
    id: TabId,
    /// Its profile, when there are several.
    profile: Option<String>,
}

/// How to show a state.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Show {
    #[serde(flatten)]
    view: View,
    emit: Option<bool>,
    #[serde(default)]
    disable_diffing: bool,
}

/// Something that is known without asking Chrome.
#[derive(Debug, Deserialize)]
#[serde(tag = "what", rename_all = "camelCase")]
pub(crate) enum Known {
    Dialog,
    Console {
        level: Option<String>,
        #[serde(default)]
        clear: bool,
    },
    Requests {
        wanted: Box<Wanted>,
    },
}

struct Bound {
    tab: Tab,
    /// The state that was last printed. One that was only read is not what a change is
    /// relative to.
    printed: Option<Observation>,
}

pub(crate) struct Tabs {
    chrome: Arc<Chrome>,
    bound: Mutex<HashMap<TabId, Bound>>,
}

/// Where sessions that hold tabs are recorded.
fn records() -> Option<PathBuf> {
    let variable = |name| env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    variable("CLAUDE_CUA_STATE_DIR").or_else(|| {
        let config = variable("XDG_CONFIG_HOME").or_else(|| Some(env::home_dir()?.join(".config")))?;
        Some(config.join("claude-cua/sessions"))
    })
}

fn has_several_profiles(tabs: &[TabInfo]) -> bool {
    tabs.iter().any(|tab| tab.profile != tabs[0].profile)
}

/// The profile in which a site is open, when there is only one.
fn only_owner(tabs: &[TabInfo], wanted: &str) -> Option<String> {
    let mut owners = tabs.iter().filter(|tab| site(&tab.url) == Some(wanted)).map(|tab| &tab.profile);
    let owner = owners.next()?;
    owners.all(|other| other == owner).then(|| owner.clone())
}

/// A line for each tab.
fn list(tabs: &[TabInfo]) -> String {
    if tabs.is_empty() {
        return "(no tabs)".to_owned();
    }
    let with_profile = has_several_profiles(tabs);
    let line = |TabInfo { id, title, url, profile, group, is_ours }: &TabInfo| {
        let mut line = format!("- {id} {title:?} {url}");
        // Writing to a String cannot fail.
        if with_profile {
            let _ = write!(line, " [profile: {profile}]");
        }
        if let Some(group) = group {
            let _ = write!(line, " [group: {group}]");
        }
        if *is_ours {
            line.push_str(" [this session]");
        }
        line
    };
    tabs.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// What there is to say about the profiles when there are several.
fn describe_profiles(profiles: &[ProfileInfo]) -> Option<String> {
    if profiles.len() < 2 {
        return None;
    }
    let (connected, others): (Vec<_>, Vec<_>) = profiles.iter().partition(|profile| profile.connected);
    let connected = connected.into_iter().map(|ProfileInfo { label, account, default, .. }| {
        let account = account.as_ref().map_or_else(String::new, |account| format!(" ({account})"));
        format!("{label}{account}{}", if *default { " [default]" } else { "" })
    });
    let connected: Vec<_> = connected.collect();
    let mut text = format!("Chrome profiles connected: {}", if connected.is_empty() { "none".to_owned() } else { connected.join(", ") });
    let others: Vec<_> = others.into_iter().map(|profile| format!("{}: {}", profile.label, profile.reason.unwrap_or("unknown"))).collect();
    if !others.is_empty() {
        let _ = write!(text, "\nNot connected: {}", others.join("; "));
    }
    Some(text)
}

impl Tabs {
    pub(crate) fn new(session: &str) -> Self {
        let options =
            Options { session: session.to_owned(), sockets: Sockets::from_environment(), browsers: Browser::all(), records: records() };
        Self { chrome: Chrome::new(options), bound: Mutex::default() }
    }

    fn bound(&self) -> MutexGuard<'_, HashMap<TabId, Bound>> {
        self.bound.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tab(&self, id: TabId) -> Result<Tab, TabError> {
        self.bound().get(&id).map(|bound| bound.tab.clone()).ok_or(TabError::Closed(id))
    }

    /// The profiles, and the tabs of all that are connected, as text.
    pub(crate) async fn overview(&self) -> Result<(Value, String), TabError> {
        let (tabs, profiles) = tokio::join!(self.chrome.tabs(None), self.chrome.profiles());
        let tabs = tabs?;
        let mut parts: Vec<_> = describe_profiles(&profiles).into_iter().collect();
        let names: BTreeSet<_> = tabs.iter().map(|tab| &tab.profile).collect();
        let mut browsers = Vec::new();
        for name in &names {
            let of_profile: Vec<_> = tabs.iter().filter(|tab| tab.profile == **name).cloned().collect();
            let profile = if names.len() > 1 { format!(" (profile {name})") } else { String::new() };
            parts.push(format!("Chrome tabs{profile}:\n{}", list(&of_profile)));
            browsers.push(json!({ "id": "chrome", "profile": name, "tabs": of_profile }));
        }
        Ok((browsers.into(), parts.join("\n\n")))
    }

    pub(crate) async fn list(&self, listing: &Listing) -> Result<Answer, TabError> {
        let mut tabs = self.chrome.tabs(listing.profile.as_deref()).await?;
        tabs.retain(|tab| listing.wants(tab));
        // A search prints only what it is about.
        let profiles = if listing.is_search() { None } else { describe_profiles(&self.chrome.profiles().await) };
        let text = profiles.into_iter().chain([list(&tabs)]).collect::<Vec<_>>().join("\n");
        Ok(Answer::printed(&tabs, text)?)
    }

    pub(crate) async fn profiles(&self) -> Vec<ProfileInfo> {
        self.chrome.profiles().await
    }

    async fn name(&self, session: Option<String>) -> Result<(), TabError> {
        match session {
            Some(name) => Ok(self.chrome.name_session(name).await?),
            None => Ok(()),
        }
    }

    /// Open an empty tab for a URL. A login is in one profile, so without a profile it is the
    /// one in which the site is already open.
    pub(crate) async fn open(&self, url: Option<&str>, profile: Option<String>, name: Option<String>) -> Result<Answer, TabError> {
        self.name(name).await?;
        let tabs = self.chrome.tabs(None).await.unwrap_or_default();
        let has_several = has_several_profiles(&tabs);
        let site = url.and_then(site);
        let owner = site.filter(|_| has_several && profile.is_none()).and_then(|site| only_owner(&tabs, site));
        // A label begins with the directory, which is what finds a profile for certain.
        let (id, label) = self.chrome.create_tab(profile.as_deref().or(owner.as_deref())).await?;
        let opened = Opened { id, profile: has_several.then(|| label.clone()) };
        let note = match site.filter(|_| owner.is_some()) {
            Some(site) => {
                format!("Opened in Chrome profile {label}, where {site} is already open. Pass {{ profile }} to choose another profile.")
            }
            None if has_several => format!("Opened in Chrome profile {label}."),
            None => return Ok(Answer::silent(opened)?),
        };
        Ok(Answer::printed(opened, note)?)
    }

    /// Find a tab, and take it into this session.
    pub(crate) async fn take(
        &self,
        reference: Reference,
        profile: Option<&str>,
        takeover: bool,
        name: Option<String>,
    ) -> Result<Opened, TabError> {
        let tabs = self.chrome.tabs(profile).await?;
        let open = || list(&tabs[..tabs.len().min(LISTED)]);
        let tab = match reference {
            Reference { id: Some(id), .. } => {
                let tab = tabs.iter().find(|tab| tab.id == id);
                tab.ok_or_else(|| TabError::NoTab { what: format!("id {id}"), open: open() })?
            }
            Reference { url: Some(wanted), .. } => one(&tabs, "url", &wanted, |tab| &tab.url)?,
            Reference { title: Some(wanted), .. } => one(&tabs, "title", &wanted, |tab| &tab.title)?,
            Reference { .. } => return Err(TabError::NoReference),
        };
        if !tab.is_ours {
            self.name(name).await?;
            self.chrome.claim_tab(tab.id, takeover).await?;
        }
        Ok(Opened { id: tab.id, profile: has_several_profiles(&tabs).then(|| tab.profile.clone()) })
    }

    /// Start to work with a tab, as if nothing was known about it.
    pub(crate) fn bind(&self, id: TabId, profile: Option<String>) {
        let tab = self.chrome.bind(id, profile);
        self.bound().insert(id, Bound { tab, printed: None });
    }

    pub(crate) async fn finalize(&self, keep: impl IntoIterator<Item = (TabId, Keep)>) {
        self.chrome.finalize(keep).await;
        self.bound().clear();
    }

    pub(crate) async fn close(&self, id: TabId) -> Result<(), TabError> {
        // Closing a tab twice does no harm.
        if let Ok(tab) = self.tab(id) {
            tab.close().await;
            self.bound().remove(&id);
        }
        Ok(())
    }

    pub(crate) async fn observe(&self, id: TabId, show: &Show) -> Result<Answer, TabError> {
        let state = self.tab(id)?.observe(&show.view).await?;
        let text = state.text.clone();
        Ok(if show.emit == Some(false) { Answer::silent(text)? } else { Answer::printed(text, self.print(id, state, show))? })
    }

    /// What to print of a state: all of it, or what changed since the last one.
    fn print(&self, id: TabId, state: Observation, show: &Show) -> String {
        let mut bound = self.bound();
        // A narrow view is printed whole, and a change is not relative to it.
        let Some(bound) = bound.get_mut(&id).filter(|_| !show.view.is_narrow()) else { return state.text };
        let before = bound.printed.as_ref().filter(|before| !show.disable_diffing && before.document == state.document);
        let changes = before.and_then(|before| tree_diff(&before.text, &state.text));
        let text = changes.unwrap_or_else(|| state.text.clone());
        bound.printed = Some(state);
        text
    }

    pub(crate) async fn screenshot(&self, id: TabId, shot: &Shot) -> Result<Vec<u8>, TabError> {
        Ok(self.tab(id)?.screenshot(shot).await?)
    }

    pub(crate) async fn act(&self, id: TabId, action: TabAction) -> Result<Answer, TabError> {
        action::perform(&self.tab(id)?, action).await
    }

    pub(crate) fn know(&self, id: TabId, known: &Known) -> Result<Answer, TabError> {
        let tab = self.tab(id)?;
        Ok(match known {
            Known::Dialog => Answer::silent(tab.dialog())?,
            Known::Console { level, clear } => Answer::silent(tab.logs(level.as_deref(), *clear))?,
            Known::Requests { wanted } => {
                let requests = tab.requests(wanted)?;
                Answer::printed(&requests.shown, requests.render(&tab))?
            }
        })
    }
}

/// The one tab whose URL or title is this, or contains it.
fn one<'a>(tabs: &'a [TabInfo], what: &str, wanted: &str, text: impl Fn(&TabInfo) -> &String) -> Result<&'a TabInfo, TabError> {
    let exact: Vec<_> = tabs.iter().filter(|tab| text(tab) == wanted).collect();
    let part = wanted.to_lowercase();
    let matches = if exact.is_empty() { tabs.iter().filter(|tab| text(tab).to_lowercase().contains(&part)).collect() } else { exact };
    let what = format!("{what} {wanted:?}");
    match *matches {
        [tab] => Ok(tab),
        [] => Err(TabError::NoTab { what, open: list(&tabs[..tabs.len().min(LISTED)]) }),
        _ => {
            let several: Vec<_> = matches.into_iter().cloned().collect();
            Err(TabError::SeveralTabs { count: several.len(), what, tabs: list(&several) })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{TabInfo, list, one};

    fn tab(id: i64, title: &str, url: &str, profile: &str) -> TabInfo {
        TabInfo { id, title: title.to_owned(), url: url.to_owned(), profile: profile.to_owned(), group: None, is_ours: id == 1 }
    }

    #[test]
    fn a_tab_is_found_by_a_part_of_its_address() {
        let tabs =
            [tab(1, "Inbox", "https://mail.example/", "Default"), tab(2, "Mail settings", "https://mail.example/settings", "Default")];
        let find = |wanted| one(&tabs, "url", wanted, |tab| &tab.url).map(|tab| tab.id).map_err(|error| error.to_string());
        assert_eq!(find("https://mail.example/"), Ok(1), "all of the address is better than a part of it");
        assert_eq!(find("SETTINGS"), Ok(2));
        assert!(find("mail").unwrap_err().starts_with("2 tabs match url \"mail\"; pass a tab id instead.\n- 1 \"Inbox\""));
        assert!(find("bank").unwrap_err().starts_with("No tab matches url \"bank\". Open tabs:\n- 1"));
    }

    #[test]
    fn profiles_are_named_when_there_are_several() {
        let mut tabs = vec![tab(1, "A", "https://a.example/", "Default")];
        assert_eq!(list(&tabs), "- 1 \"A\" https://a.example/ [this session]");
        tabs.push(tab(2, "B", "https://b.example/", "Profile 3 \"Work\""));
        assert!(list(&tabs).ends_with("- 2 \"B\" https://b.example/ [profile: Profile 3 \"Work\"]"));
        assert_eq!(list(&[]), "(no tabs)");
    }
}
