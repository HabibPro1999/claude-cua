//! A native host with its extension, as far as the tests need them.

use cua_chrome::{Browser, Chrome, Options, Sockets};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{UnixListener, UnixStream},
};

/// The id of the session in these tests.
pub const SESSION: &str = "claude-cua-tests";

/// A directory of one test.
pub struct Directory(PathBuf);

impl Directory {
    pub fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("cua-chrome-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Chrome with the hosts of this directory.
    pub fn chrome(&self, browsers: Vec<Browser>, records: Option<PathBuf>) -> Arc<Chrome> {
        Chrome::new(Options { session: SESSION.to_owned(), sockets: Sockets::in_directory(self.0.clone()), browsers, records })
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One request that arrived.
#[derive(Clone, Debug)]
pub struct Call {
    /// The method; for a command to a tab, that of the command.
    pub method: String,
    pub params: Value,
}

#[derive(Default)]
struct State {
    calls: Vec<Call>,
    /// What the next call of a method fails with.
    failures: HashMap<String, Vec<String>>,
    tabs: Vec<Value>,
    /// The session that holds a tab.
    owners: HashMap<i64, String>,
    next_tab: i64,
}

/// One profile of Chrome in which the extension runs.
#[derive(Clone)]
pub struct Host {
    instance: Arc<str>,
    state: Arc<Mutex<State>>,
}

impl Host {
    /// Listen in a directory. New tabs get the numbers from `next_tab` on.
    pub fn start(directory: &Directory, name: &str, instance: &str, tabs: &[Value], next_tab: i64) -> Self {
        let state = State { tabs: tabs.to_vec(), next_tab, ..State::default() };
        let host = Self { instance: instance.into(), state: Arc::new(Mutex::new(state)) };
        let listener = UnixListener::bind(directory.path(name)).unwrap();
        let accepting = host.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(accepting.clone().serve(stream));
            }
        });
        host
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// The calls of these methods, in their order.
    pub fn calls(&self, methods: &[&str]) -> Vec<Call> {
        self.state().calls.iter().filter(|call| methods.contains(&&*call.method)).cloned().collect()
    }

    /// Their names only.
    pub fn methods(&self, methods: &[&str]) -> Vec<String> {
        self.calls(methods).into_iter().map(|call| call.method).collect()
    }

    pub fn fail_next(&self, method: &str, message: &str) {
        self.state().failures.entry(method.to_owned()).or_default().push(message.to_owned());
    }

    pub fn owner(&self, tab: i64) -> Option<String> {
        self.state().owners.get(&tab).cloned()
    }

    pub fn give(&self, tab: i64, session: &str) {
        self.state().owners.insert(tab, session.to_owned());
    }

    async fn serve(self, mut stream: UnixStream) -> io::Result<()> {
        loop {
            let length = stream.read_u32_le().await?;
            let mut message = vec![0; usize::try_from(length).unwrap()];
            stream.read_exact(&mut message).await?;
            let request: Value = serde_json::from_slice(&message)?;
            let answer = match self.answer(request["method"].as_str().unwrap(), &request["params"]) {
                Ok(result) => json!({ "jsonrpc": "2.0", "id": request["id"], "result": result }),
                Err(message) => json!({ "jsonrpc": "2.0", "id": request["id"], "error": { "message": message } }),
            };
            let answer = frame(&answer);
            if answer.len() < 10_000 {
                stream.write_all(&answer).await?;
                continue;
            }
            // Two events in one piece, and then a large answer in small ones.
            let event = |method| json!({ "method": "onCDPEvent", "params": { "source": { "tabId": 7 }, "method": method, "params": {} } });
            stream.write_all(&[frame(&event("Network.dataReceived")), frame(&event("Page.loadEventFired"))].concat()).await?;
            for piece in answer.chunks(4_099) {
                stream.write_all(piece).await?;
                tokio::task::yield_now().await;
            }
        }
    }

    fn answer(&self, method: &str, params: &Value) -> Result<Value, String> {
        let command = params["method"].as_str().filter(|_| method == "executeCdp");
        let mut state = self.state();
        let name = command.unwrap_or(method);
        state.calls.push(Call { method: name.to_owned(), params: params.clone() });
        if let Some(failures) = state.failures.get_mut(name).filter(|failures| !failures.is_empty()) {
            return Err(failures.remove(0));
        }
        let session = params["session_id"].as_str().unwrap_or_default().to_owned();
        let tab = params["tabId"].as_i64().unwrap_or_default();
        Ok(match name {
            "getInfo" => json!({ "version": "1.1.0", "metadata": { "extensionInstanceId": *self.instance } }),
            "getUserTabs" => state.tabs.clone().into(),
            "getTabs" => {
                state.tabs.iter().filter(|tab| state.owners.get(&tab["id"].as_i64().unwrap()) == Some(&session)).cloned().collect()
            }
            "createTab" => {
                let tab = json!({ "id": state.next_tab, "title": "", "url": "about:blank" });
                let id = state.next_tab;
                state.next_tab += 1;
                state.owners.insert(id, session);
                state.tabs.push(tab.clone());
                tab
            }
            "claimUserTab" => match state.owners.get(&tab) {
                Some(owner) if *owner != session => return Err(format!("Tab {tab} is already part of browser session {owner}")),
                _ => {
                    state.owners.insert(tab, session);
                    json!({ "id": tab })
                }
            },
            "finalizeTabs" => {
                state.owners.retain(|_, owner| *owner != session);
                json!({})
            }
            "Page.getFrameTree" => json!({ "frameTree": { "frame": { "id": "main", "url": "https://mail.example/" } } }),
            "Page.addScriptToEvaluateOnNewDocument" => json!({ "identifier": "1" }),
            "Test.large" => json!({ "text": "x".repeat(300_000) }),
            _ => json!({ "ok": true }),
        })
    }
}

/// A message with its length in front of it.
fn frame(message: &Value) -> Vec<u8> {
    let message = message.to_string().into_bytes();
    [&u32::try_from(message.len()).unwrap().to_le_bytes()[..], &message].concat()
}

/// The browser whose data is in a directory.
pub fn browser(directory: &Path) -> Browser {
    Browser { id: "chrome", name: "Google Chrome", directory: directory.to_owned() }
}
