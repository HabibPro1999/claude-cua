//! The apps of the user as the model sees them: a state is read when an action has had time
//! to show, printed without secrets, and only what changed is printed again.

use cua_desktop::{Button, Click, Desktop, DesktopError, PasteFormat, Point, Scroll, Session, View};
use cua_observe::{mask_secrets, tree_diff};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::HashMap, time::Duration};
use tokio::time::Instant;

/// How long an app may take to show what an action did.
const SETTLE: Duration = Duration::from_millis(350);
/// One state stays well below what Claude Code takes from a tool (about 25,000 tokens).
const MAX_STATE: usize = 32_000;

#[derive(Debug, thiserror::Error)]
pub(crate) enum AppError {
    #[error(
        "No running Hyprland session of this user was found. Start the MCP host inside the Hyprland session, and run claude-cua doctor."
    )]
    NoSession,
    #[error(transparent)]
    Desktop(#[from] DesktopError),
}

/// How to show a state.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Show {
    emit: Option<bool>,
    interactive: bool,
    secrets: bool,
    disable_diffing: bool,
    max_chars: Option<usize>,
}

/// A state that was read.
#[derive(Debug, Serialize)]
pub(crate) struct State {
    /// All of it.
    state: String,
    /// What to print of it.
    print: Option<String>,
}

/// Something to do in an app.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub(crate) enum Action {
    Click {
        target: Target,
        #[serde(default)]
        button: Button,
        count: Option<u8>,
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
    },
    PressKeys {
        keys: Vec<String>,
    },
    Paste {
        text: String,
        #[serde(default)]
        format: PasteFormat,
    },
}

/// Where to click.
#[derive(Debug, Deserialize)]
#[serde(untagged, expecting = "expected an element index from the latest app.getAXState(), or [x, y] from app.getScreenshot()")]
pub(crate) enum Target {
    Index(usize),
    Point(Point),
}

#[derive(Debug, Default)]
pub(crate) struct Apps {
    desktop: Option<Desktop>,
    known: HashMap<String, Known>,
}

#[derive(Debug, Default)]
struct Known {
    /// What was last printed. A state that was only read is not what a change is relative to.
    printed: Option<String>,
    /// When the last action ended.
    acted: Option<Instant>,
}

impl Apps {
    /// The user's desktop, which may only be there after this process has started.
    pub(crate) fn desktop(&mut self) -> Result<&mut Desktop, AppError> {
        if let Some(ref mut desktop) = self.desktop {
            return Ok(desktop);
        }
        let session = Session::find().ok_or(AppError::NoSession)?;
        Ok(self.desktop.insert(Desktop::new(session)))
    }

    fn known(&mut self, app: &str) -> &mut Known {
        self.known.entry(app.to_owned()).or_default()
    }

    /// Print the next state whole: whoever asks has not seen the one before.
    pub(crate) fn forget(&mut self, app: &str) {
        self.known(app).printed = None;
    }

    pub(crate) async fn act(&mut self, app: &str, action: Action) -> Result<(), AppError> {
        let done = self.run(app, action).await;
        // An action that fails can have done a part of its work.
        self.known(app).acted = Some(Instant::now());
        done
    }

    async fn run(&mut self, app: &str, action: Action) -> Result<(), AppError> {
        let desktop = self.desktop()?;
        match action {
            Action::Click { target, button, count } => {
                let click = Click { button, count: count.unwrap_or(1) };
                match target {
                    Target::Index(index) => desktop.click(app, index, click).await?,
                    Target::Point(point) => desktop.click_at(app, point, click).await?,
                }
            }
            Action::Drag { from, to } => desktop.drag(app, from, to).await?,
            Action::Scroll { index, direction, pages } => desktop.scroll(app, index, direction, pages.unwrap_or(1.0)).await?,
            Action::SetValue { index, value } => desktop.set_value(app, index, &value).await?,
            Action::Perform { index, name } => desktop.perform(app, index, &name).await?,
            Action::TypeText { text } => desktop.type_text(app, &text).await?,
            Action::PressKeys { keys } => {
                for key in &keys {
                    desktop.press_key(app, key).await?;
                }
            }
            Action::Paste { text, format } => desktop.paste(app, &text, format).await?,
        }
        Ok(())
    }

    pub(crate) async fn focus_window(&mut self, app: &str, title: &str) -> Result<String, AppError> {
        let focused = self.desktop()?.focus_window(app, title).await;
        // The next state can be of another window, so it is printed whole.
        *self.known(app) = Known { printed: None, acted: Some(Instant::now()) };
        Ok(focused?)
    }

    async fn settle(&self, app: &str) {
        if let Some(acted) = self.known.get(app).and_then(|known| known.acted) {
            tokio::time::sleep_until(acted + SETTLE).await;
        }
    }

    pub(crate) async fn screenshot(&mut self, app: &str) -> Result<Vec<u8>, AppError> {
        self.settle(app).await;
        Ok(self.desktop()?.screenshot(app).await?)
    }

    pub(crate) async fn observe(&mut self, app: &str, show: &Show) -> Result<State, AppError> {
        self.settle(app).await;
        let view = if show.interactive { View::Controls } else { View::Full };
        let mut state = self.desktop()?.observe(app).await?.render(view);
        if !show.secrets {
            state = mask_secrets(&state).into_owned();
        }
        let print = (show.emit != Some(false)).then(|| self.print(app, &state, show));
        Ok(State { state, print })
    }

    fn print(&mut self, app: &str, state: &str, show: &Show) -> String {
        let text = cut(state, show.max_chars.unwrap_or(MAX_STATE));
        // The controls alone are always printed whole, and a change is not relative to them.
        if show.interactive {
            return text.into_owned();
        }
        let known = self.known(app);
        let changes = known.printed.as_deref().filter(|_| !show.disable_diffing).and_then(|before| tree_diff(before, &text));
        let text = known.printed.insert(text.into_owned());
        changes.unwrap_or_else(|| text.clone())
    }
}

/// The whole lines of a state that fit.
fn cut(state: &str, max_chars: usize) -> Cow<'_, str> {
    let Some((limit, _)) = state.char_indices().nth(max_chars) else { return Cow::Borrowed(state) };
    // The line that does not fit starts after the last line break before the limit.
    let end = state[..limit].rfind('\n').unwrap_or(0);
    let left = state[end..].trim_start_matches('\n').lines().count();
    let state = &state[..end];
    Cow::Owned(format!(
        "{state}\n… {left} more lines not shown. Search the whole window with app.find(text), show only the controls with getAXState({{ interactive: true }}), or raise {{ maxChars }}."
    ))
}

#[cfg(test)]
mod tests {
    use super::{Apps, Show, cut};

    fn state(value: &str) -> String {
        let rows: Vec<_> = (0..40).map(|row| format!("  {} label Row {row}", row + 1)).collect();
        format!("0 frame Test\n{}\n41 text {value}", rows.join("\n"))
    }

    #[test]
    fn only_changes_are_printed_again() {
        let mut apps = Apps::default();
        let show = Show::default();
        assert_eq!(apps.print("editor", &state("a"), &show), state("a"));
        let second = apps.print("editor", &state("b"), &show);
        assert!(second.starts_with("(changes since the last state: 1 removed, 1 added") && second.contains("+ 41 text b"));
        assert_eq!(apps.print("editor", &state("b"), &show), "(no changes since the last state)");
        assert_eq!(apps.print("other", &state("b"), &show), state("b"));
        assert_eq!(apps.print("editor", &state("b"), &Show { disable_diffing: true, ..Show::default() }), state("b"));
        apps.known("editor").printed = None;
        assert_eq!(apps.print("editor", &state("b"), &show), state("b"));
    }

    #[test]
    fn the_controls_are_not_what_a_change_is_relative_to() {
        let mut apps = Apps::default();
        apps.print("editor", &state("a"), &Show::default());
        assert_eq!(apps.print("editor", "3 button Save", &Show { interactive: true, ..Show::default() }), "3 button Save");
        assert_eq!(apps.print("editor", &state("a"), &Show::default()), "(no changes since the last state)");
    }

    #[test]
    fn a_long_state_ends_with_a_whole_line_and_advice() {
        assert_eq!(cut("0 é\n1 é", 7), "0 é\n1 é");
        let text = cut("0 é\n1 é\n2 é", 9);
        assert!(text.starts_with("0 é\n1 é\n… 1 more lines not shown. Search"), "{text}");
        assert!(cut("one long line", 3).starts_with("\n… 1 more lines"));
    }
}
