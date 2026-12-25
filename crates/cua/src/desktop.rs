//! The desktop of this machine: Hyprland, or the apps of a Mac.

use cua_desktop::{Button, Click, PasteFormat, Point, Scroll, Session, View};
use cua_mac::{ClickMethod, KeyMethod, Limits, Mac, MacError};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, thiserror::Error)]
pub(crate) enum DesktopError {
    #[error(
        "No running Hyprland session of this user was found. Start the MCP host inside the Hyprland session, and run claude-cua doctor."
    )]
    NoSession,
    #[error(transparent)]
    Hyprland(#[from] cua_desktop::DesktopError),
    #[error(transparent)]
    Mac(#[from] MacError),
    #[error("The commands of menus are for macOS. Use app.find(), app.click() or app.pressKey() for menu commands.")]
    NoMenus,
    #[error("getAXState({{ interactive: true }}) is for Linux apps. Use app.find(text) to search a large window.")]
    NoControls,
}

/// How much of a window to read.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Reading {
    pub interactive: bool,
    /// These are for a Mac.
    #[serde(flatten)]
    pub limits: Limits,
}

/// Something to do in an app. The methods of clicks and keys are for a Mac.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub(crate) enum Action {
    Click {
        target: Target,
        #[serde(default)]
        button: Button,
        count: Option<u8>,
        method: Option<ClickMethod>,
    },
    Drag {
        from: Point,
        to: Point,
    },
    Scroll {
        index: usize,
        direction: Scroll,
        pages: Option<f64>,
    },
    SetValue {
        index: usize,
        value: String,
    },
    Perform {
        index: usize,
        name: String,
    },
    TypeText {
        text: String,
        method: Option<KeyMethod>,
    },
    PressKeys {
        keys: Vec<String>,
        method: Option<KeyMethod>,
    },
    Paste {
        text: String,
        #[serde(default)]
        format: PasteFormat,
        method: Option<KeyMethod>,
    },
}

/// Where to click.
#[derive(Debug, Deserialize)]
#[serde(untagged, expecting = "expected an element index from the latest app.getAXState(), or [x, y] from app.getScreenshot()")]
pub(crate) enum Target {
    Index(usize),
    Point(Point),
}

#[derive(Debug)]
pub(crate) enum Desktop {
    Hyprland(Box<cua_desktop::Desktop>),
    Mac(Box<Mac>),
}

type Result<T> = std::result::Result<T, DesktopError>;

impl Desktop {
    /// The user's desktop, which may only be there after this process has started.
    pub(crate) fn find() -> Result<Self> {
        if cfg!(target_os = "macos") {
            return Ok(Self::Mac(Box::default()));
        }
        let session = Session::find().ok_or(DesktopError::NoSession)?;
        Ok(Self::Hyprland(Box::new(cua_desktop::Desktop::new(session))))
    }

    /// The apps for the code, and as a text.
    pub(crate) async fn apps(&mut self) -> Result<(Value, String)> {
        let (apps, lines): (Value, Vec<_>) = match self {
            Self::Hyprland(desktop) => {
                let apps = desktop.apps().await?;
                (apps.iter().map(|id| json!({ "id": id })).collect(), apps.iter().map(|id| format!("- {id}")).collect())
            }
            Self::Mac(mac) => {
                let apps = mac.apps().await?;
                let line = |app: &cua_mac::App| {
                    let running = if app.is_running { " running" } else { "" };
                    format!("- {} ({}){running}", app.display_name, app.id)
                };
                (json!(apps), apps.iter().map(line).collect())
            }
        };
        let what = if matches!(self, Self::Mac(_)) { "Apps" } else { "Running apps" };
        let text = if lines.is_empty() { "No app has a window.".to_owned() } else { format!("{what}:\n{}", lines.join("\n")) };
        Ok((apps, text))
    }

    pub(crate) async fn observe(&mut self, app: &str, reading: &Reading) -> Result<String> {
        match self {
            Self::Hyprland(desktop) => {
                let view = if reading.interactive { View::Controls } else { View::Full };
                Ok(desktop.observe(app).await?.render(view))
            }
            Self::Mac(_) if reading.interactive => Err(DesktopError::NoControls),
            Self::Mac(mac) => Ok(mac.observe(app, &reading.limits).await?),
        }
    }

    pub(crate) async fn screenshot(&mut self, app: &str) -> Result<Vec<u8>> {
        Ok(match self {
            Self::Hyprland(desktop) => desktop.screenshot(app).await?,
            Self::Mac(mac) => mac.screenshot(app).await?,
        })
    }

    pub(crate) async fn windows(&mut self, app: &str) -> Result<Vec<String>> {
        Ok(match self {
            Self::Hyprland(desktop) => desktop.windows(app).await?.into_iter().map(|window| window.title).collect(),
            Self::Mac(mac) => mac.windows(app).await?,
        })
    }

    pub(crate) async fn focus_window(&mut self, app: &str, title: &str) -> Result<String> {
        Ok(match self {
            Self::Hyprland(desktop) => desktop.focus_window(app, title).await?,
            Self::Mac(mac) => mac.focus_window(app, title).await?,
        })
    }

    /// Run a menu command, and return its path as the app writes it.
    pub(crate) async fn menu(&mut self, app: &str, path: &[String]) -> Result<Vec<String>> {
        let Self::Mac(mac) = self else { return Err(DesktopError::NoMenus) };
        Ok(mac.menu(app, path).await?)
    }

    pub(crate) async fn menu_items(&mut self, app: &str, path: &[String]) -> Result<Vec<String>> {
        let Self::Mac(mac) = self else { return Err(DesktopError::NoMenus) };
        Ok(mac.menu_items(app, path).await?)
    }

    pub(crate) async fn read_clipboard(&self) -> Result<String> {
        Ok(match self {
            Self::Hyprland(desktop) => desktop.read_clipboard().await?,
            Self::Mac(mac) => mac.read_clipboard().await?,
        })
    }

    pub(crate) async fn write_clipboard(&self, text: &str) -> Result<()> {
        match self {
            Self::Hyprland(desktop) => desktop.write_clipboard(text).await?,
            Self::Mac(mac) => mac.write_clipboard(text).await?,
        }
        Ok(())
    }

    pub(crate) async fn act(&mut self, app: &str, action: Action) -> Result<()> {
        match self {
            Self::Hyprland(desktop) => act_on_hyprland(desktop, app, action).await?,
            Self::Mac(mac) => act_on_mac(mac, app, action).await?,
        }
        Ok(())
    }

    pub(crate) async fn close(&mut self) {
        if let Self::Mac(mac) = self {
            mac.close().await;
        }
    }
}

async fn act_on_hyprland(
    desktop: &mut cua_desktop::Desktop,
    app: &str,
    action: Action,
) -> std::result::Result<(), cua_desktop::DesktopError> {
    match action {
        Action::Click { target, button, count, .. } => {
            let click = Click { button, count: count.unwrap_or(1) };
            match target {
                Target::Index(index) => desktop.click(app, index, click).await,
                Target::Point(point) => desktop.click_at(app, point, click).await,
            }
        }
        Action::Drag { from, to } => desktop.drag(app, from, to).await,
        Action::Scroll { index, direction, pages } => desktop.scroll(app, index, direction, pages.unwrap_or(1.0)).await,
        Action::SetValue { index, value } => desktop.set_value(app, index, &value).await,
        Action::Perform { index, name } => desktop.perform(app, index, &name).await,
        Action::TypeText { text, .. } => desktop.type_text(app, &text).await,
        Action::PressKeys { keys, .. } => {
            for key in &keys {
                desktop.press_key(app, key).await?;
            }
            Ok(())
        }
        Action::Paste { text, format, .. } => desktop.paste(app, &text, format).await,
    }
}

async fn act_on_mac(mac: &mut Mac, app: &str, action: Action) -> std::result::Result<(), MacError> {
    match action {
        Action::Click { target, button, count, method } => {
            let click = Click { button, count: count.unwrap_or(1) };
            match target {
                Target::Index(index) => mac.click(app, index, click, method).await,
                Target::Point(point) => mac.click_at(app, point, click, method).await,
            }
        }
        Action::Drag { from, to } => mac.drag(app, from, to).await,
        Action::Scroll { index, direction, pages } => mac.scroll(app, index, direction, pages.unwrap_or(1.0)).await,
        Action::SetValue { index, value } => mac.set_value(app, index, &value).await,
        Action::Perform { index, name } => mac.perform(app, index, &name).await,
        Action::TypeText { text, method } => mac.type_text(app, &text, method).await,
        Action::PressKeys { keys, method } => {
            for key in &keys {
                mac.press_key(app, key, method).await?;
            }
            Ok(())
        }
        Action::Paste { text, format, method } => mac.paste(app, &text, format, method).await,
    }
}
