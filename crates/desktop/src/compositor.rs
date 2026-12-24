//! Hyprland's own sockets: windows, focus and instructions.
//!
//! The control socket is used directly and not through `hyprctl`: it answers faster, and
//! what is typed is not on a command line that other programs can read.

use crate::{error::DesktopError, session::Session};
use serde::{Deserialize, de::DeserializeOwned};
use std::{fmt::Write as _, io, time::Duration};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, Lines},
    net::UnixStream,
    time::timeout,
};

const ANSWER_WITHIN: Duration = Duration::from_secs(10);
/// Instructions sent together. More could exceed what Hyprland reads at once.
const BATCH: usize = 50;

/// A window as Hyprland describes it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Window {
    /// Hyprland's name for it, a hexadecimal number.
    pub address: String,
    /// The app's class, which is how the model names an app.
    pub class: String,
    /// The title.
    pub title: String,
    /// The process it belongs to.
    pub pid: i64,
    /// Its top left corner in layout coordinates.
    pub at: [i32; 2],
    /// Its size in layout coordinates.
    pub size: [i32; 2],
    /// Whether it is shown at all, on any workspace.
    pub mapped: bool,
    /// The workspace it is on.
    pub workspace: Workspace,
    /// The monitor it is on.
    pub monitor: i64,
    /// Whether it is an X11 window.
    pub xwayland: bool,
    /// Tags from window rules, for example "terminal".
    pub tags: Vec<String>,
    /// 0 for the focused window, 1 for the one before it, and so on.
    #[serde(rename = "focusHistoryID")]
    pub focus_rank: i64,
    /// What screen capture names it by.
    pub stable_id: String,
}

/// A workspace.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Workspace {
    /// Its name.
    pub name: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Monitor {
    pub id: i64,
    pub scale: f64,
    pub active_workspace: Workspace,
    pub special_workspace: Workspace,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Keyboard {
    pub main: bool,
    pub rules: String,
    pub model: String,
    pub layout: String,
    pub variant: String,
    pub options: String,
}

/// A text as a Lua string literal.
pub(crate) fn lua(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for char in text.chars() {
        match char {
            '"' | '\\' => quoted.extend(['\\', char]),
            // Writing to a String cannot fail.
            _ if char.is_control() => drop(write!(quoted, "\\{:03}", u32::from(char))),
            _ => quoted.push(char),
        }
    }
    quoted.push('"');
    quoted
}

/// Several requests as one. A semicolon separates them, so one inside must be escaped.
fn batch(expressions: &[String]) -> String {
    let requests: Vec<_> =
        expressions.iter().map(|expression| format!("dispatch {}", expression.replace('\\', "\\\\").replace(';', "\\;"))).collect();
    format!("[[BATCH]]{}", requests.join(";"))
}

/// Hyprland, as this crate uses it.
#[derive(Clone, Debug)]
pub(crate) struct Compositor {
    session: Session,
}

impl Compositor {
    pub(crate) const fn new(session: Session) -> Self {
        Self { session }
    }

    async fn request(&self, request: &str) -> Result<String, DesktopError> {
        let exchange = async {
            let mut socket = UnixStream::connect(self.session.control_socket()).await?;
            socket.write_all(request.as_bytes()).await?;
            let mut answer = String::new();
            socket.read_to_string(&mut answer).await?;
            Ok(answer)
        };
        timeout(ANSWER_WITHIN, exchange).await.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into())).map_err(DesktopError::Unreachable)
    }

    async fn query<T: DeserializeOwned>(&self, name: &str) -> Result<T, DesktopError> {
        Ok(serde_json::from_str(&self.request(&format!("j/{name}")).await?)?)
    }

    /// All windows, the most recently focused first.
    pub(crate) async fn windows(&self) -> Result<Vec<Window>, DesktopError> {
        let mut windows: Vec<Window> = self.query("clients").await?;
        windows.retain(|window| window.mapped && !window.class.is_empty());
        windows.sort_by_key(|window| window.focus_rank);
        Ok(windows)
    }

    /// The window with the focus. An empty workspace has none.
    pub(crate) async fn focused(&self) -> Result<Option<Window>, DesktopError> {
        let window: Window = self.query("activewindow").await?;
        Ok(Some(window).filter(|window| !window.address.is_empty()))
    }

    pub(crate) async fn monitors(&self) -> Result<Vec<Monitor>, DesktopError> {
        self.query("monitors").await
    }

    /// The keyboard whose layout Hyprland uses for keys that it sends itself.
    pub(crate) async fn keyboard(&self) -> Result<Option<Keyboard>, DesktopError> {
        #[derive(Deserialize)]
        struct Devices {
            #[serde(default)]
            keyboards: Vec<Keyboard>,
        }
        let mut keyboards = self.query::<Devices>("devices").await?.keyboards;
        let main = keyboards.iter().position(|keyboard| keyboard.main).unwrap_or(0);
        Ok((main < keyboards.len()).then(|| keyboards.swap_remove(main)))
    }

    /// Carry out one Lua dispatcher.
    pub(crate) async fn dispatch(&self, expression: &str) -> Result<(), DesktopError> {
        let answer = self.request(&format!("dispatch {expression}")).await?;
        if answer.trim() == "ok" { Ok(()) } else { Err(DesktopError::Dispatch(answer.trim().to_owned())) }
    }

    /// Carry out many dispatchers that send keys, in order.
    pub(crate) async fn dispatch_keys(&self, expressions: &[String]) -> Result<(), DesktopError> {
        for together in expressions.chunks(BATCH) {
            let answer = self.request(&batch(together)).await?;
            let answers: Vec<_> = answer.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
            if let Some(refusal) = answers.iter().find(|line| **line != "ok") {
                return Err(DesktopError::Keys((*refusal).to_owned()));
            }
            if answers.len() != together.len() {
                return Err(DesktopError::Keys("no complete answer".to_owned()));
            }
        }
        Ok(())
    }

    /// The focus changes from now on.
    pub(crate) async fn focus_changes(&self) -> Result<FocusChanges, DesktopError> {
        let socket = UnixStream::connect(self.session.event_socket()).await.map_err(DesktopError::Unreachable)?;
        Ok(FocusChanges { events: BufReader::new(socket).lines() })
    }
}

/// Reports each window that gets the focus.
#[derive(Debug)]
pub(crate) struct FocusChanges {
    events: Lines<BufReader<UnixStream>>,
}

impl FocusChanges {
    /// The address of the next window that gets the focus, or `None` when Hyprland is gone.
    pub(crate) async fn next(&mut self) -> Option<String> {
        while let Ok(Some(event)) = self.events.next_line().await {
            if let Some(address) = focused_address(&event) {
                return Some(address);
            }
        }
        None
    }
}

/// From an event line, `EVENT>>DATA`. The address comes without the prefix that windows have.
fn focused_address(event: &str) -> Option<String> {
    let address = event.strip_prefix("activewindowv2>>")?.trim();
    (!address.is_empty() && address != ",").then(|| format!("0x{}", address.trim_start_matches("0x")))
}

#[cfg(test)]
mod tests {
    use super::{Window, batch, focused_address, lua};

    #[test]
    fn text_cannot_leave_a_lua_string() {
        assert_eq!(lua("special:magic"), r#""special:magic""#);
        assert_eq!(lua("a\"); os.exit() --\\\n"), r#""a\"); os.exit() --\\\010""#);
    }

    #[test]
    fn separators_inside_a_batch_are_escaped() {
        assert_eq!(batch(&["a()".into(), r#"b(";\")"#.into()]), r#"[[BATCH]]dispatch a();dispatch b("\;\\")"#);
    }

    #[test]
    fn only_focus_events_with_a_window_count() {
        assert_eq!(focused_address("activewindowv2>>55bc0f1c8c00").as_deref(), Some("0x55bc0f1c8c00"));
        assert_eq!(focused_address("activewindowv2>>"), None);
        assert_eq!(focused_address("openwindow>>55bc0f1c8c00,1,zenity,Title"), None);
    }

    #[test]
    fn an_empty_workspace_has_no_focused_window() {
        assert_eq!(serde_json::from_str::<Window>("{}").unwrap(), Window::default());
    }
}
