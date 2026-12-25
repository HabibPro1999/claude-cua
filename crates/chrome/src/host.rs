//! One connected Chrome profile: its native host, and what this session has done there.

use crate::{
    TabId,
    error::Result,
    profiles::{self, Browser, EXTENSION, Profile},
    wire::{Caller, Connection, Listener},
};
use serde::{
    Deserialize, Serialize,
    de::{DeserializeOwned, IgnoredAny},
};
use serde_json::json;
use std::{
    collections::HashSet,
    env, fs,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

/// How long a host may take to say what it is. One without its extension never does.
const PROBE: Duration = Duration::from_secs(2);
/// How long a request may take unless it says something else.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

/// Where the native hosts listen.
#[derive(Clone, Debug)]
pub struct Sockets {
    directory: PathBuf,
    /// The only socket to use, instead of all in the directory.
    only: Option<PathBuf>,
}

impl Sockets {
    /// The place that the extension uses, or what `CLAUDE_CUA_OBU_SOCKET_DIR` and
    /// `CLAUDE_CUA_OBU_SOCKET` say.
    #[must_use]
    pub fn from_environment() -> Self {
        let directory = env::var_os("CLAUDE_CUA_OBU_SOCKET_DIR").map_or_else(|| "/tmp/open-browser-use".into(), PathBuf::from);
        Self { directory, only: env::var_os("CLAUDE_CUA_OBU_SOCKET").map(PathBuf::from) }
    }

    /// All sockets in a directory.
    #[must_use]
    pub fn in_directory(directory: PathBuf) -> Self {
        Self { directory, only: None }
    }

    /// The socket of the host that started last. It removes the record of itself when it
    /// ends, even if older ones still run.
    pub(crate) fn newest(&self) -> Option<PathBuf> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Active {
            socket_path: PathBuf,
        }
        self.only.clone().or_else(|| {
            let record = fs::read(self.directory.join("active.json")).ok()?;
            serde_json::from_slice::<Active>(&record).ok().map(|active| active.socket_path)
        })
    }

    /// All sockets, the newest first. Those of hosts that were killed are still there.
    pub(crate) fn all(&self) -> Vec<PathBuf> {
        if let Some(only) = &self.only {
            return vec![only.clone()];
        }
        let entries = fs::read_dir(&self.directory).into_iter().flatten().flatten();
        let mut sockets: Vec<(SystemTime, PathBuf)> = entries
            .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "sock"))
            .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
            .collect();
        sockets.sort_unstable_by(|a, b| b.cmp(a));
        sockets.into_iter().map(|(_, socket)| socket).collect()
    }
}

/// How this session introduces itself.
#[derive(Debug)]
pub(crate) struct Identity {
    pub session: String,
    /// The extension wants one, and this server knows no turns.
    turn: String,
}

impl Identity {
    pub(crate) fn new(session: String) -> Self {
        Self { turn: format!("{session}-turn"), session }
    }
}

#[derive(Debug)]
pub(crate) struct Host {
    pub socket: PathBuf,
    /// The version of the extension.
    pub version: Option<String>,
    /// The profile, or a name for one that could not be found.
    pub profile: Result<Profile, String>,
    identity: Arc<Identity>,
    connection: Connection,
    /// Tabs that the debugger is attached to.
    attached: Mutex<HashSet<TabId>>,
    is_used: AtomicBool,
    /// The name that the group of this session has here.
    named: Mutex<Option<String>>,
}

#[derive(Deserialize)]
struct Info {
    version: Option<String>,
    #[serde(default)]
    metadata: Metadata,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Metadata {
    extension_id: Option<String>,
    extension_instance_id: String,
}

impl Host {
    /// Connect to a socket, if a host with its extension is behind it.
    pub(crate) async fn connect(
        socket: PathBuf,
        identity: Arc<Identity>,
        browsers: &[Browser],
        listener: Arc<dyn Listener>,
    ) -> Option<Arc<Self>> {
        let connection = Connection::open(&socket, listener).await.ok()?;
        let info: Info = connection.request(&identity.caller(), "getInfo", &json!({}), PROBE).await.ok()?;
        let instance = &info.metadata.extension_instance_id;
        let extension = info.metadata.extension_id.as_deref().unwrap_or(EXTENSION);
        let profile = Some(instance).filter(|instance| !instance.is_empty());
        let profile = profile.and_then(|instance| profiles::with_instance(browsers, extension, instance));
        let profile = profile.ok_or_else(|| format!("unknown profile (instance {})", instance.chars().take(8).collect::<String>()));
        let host = Self {
            socket,
            version: info.version,
            profile,
            identity,
            connection,
            attached: Mutex::default(),
            is_used: AtomicBool::new(false),
            named: Mutex::default(),
        };
        Some(Arc::new(host))
    }

    pub(crate) fn label(&self) -> String {
        match &self.profile {
            Ok(profile) => profile.to_string(),
            Err(unknown) => unknown.clone(),
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.connection.is_open()
    }

    pub(crate) fn is_used(&self) -> bool {
        self.is_used.load(Ordering::Relaxed)
    }

    pub(crate) fn attached(&self) -> MutexGuard<'_, HashSet<TabId>> {
        self.attached.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) async fn call<T: DeserializeOwned>(&self, method: &str, params: &impl Serialize, limit: Duration) -> Result<T> {
        self.is_used.store(true, Ordering::Relaxed);
        self.connection.request(&self.identity.caller(), method, params, limit).await
    }

    /// Ask on behalf of another session, to end it.
    pub(crate) async fn call_as<T: DeserializeOwned>(&self, session: &str, method: &str, params: &impl Serialize) -> Result<T> {
        self.connection.request(&Caller { session_id: session, ..self.identity.caller() }, method, params, PATIENCE / 2).await
    }

    /// Name the group of this session. A profile that joins later gets the name before its
    /// first tab.
    pub(crate) async fn name_session(&self, name: &str) -> Result<()> {
        if self.name().as_deref() != Some(name) {
            self.call::<IgnoredAny>("nameSession", &json!({ "name": name }), PATIENCE).await?;
            *self.name() = Some(name.to_owned());
        }
        Ok(())
    }

    fn name(&self) -> MutexGuard<'_, Option<String>> {
        self.named.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The extension has forgotten this session.
    pub(crate) fn finalized(&self) {
        self.attached().clear();
        *self.name() = None;
    }
}

impl Identity {
    fn caller(&self) -> Caller<'_> {
        Caller { session_id: &self.session, turn_id: &self.turn }
    }
}
