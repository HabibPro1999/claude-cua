//! What can be done with the apps of a Mac.

use crate::{
    apps::{self, App},
    error::MacError,
    keys::{Key, key},
    runtime::{Reply, Runtime},
    script::{Scripts, tool},
    system_events::Process,
};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use cua_desktop::{Click, PasteFormat, Point, Scroll};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

/// How much of each text of a state is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged, expecting = "expected a number of characters or \"max\"")]
pub enum TextLimit {
    /// So many characters.
    Characters(u32),
    /// All of it.
    All(AllOfIt),
}

/// The word for all of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AllOfIt {
    /// Without a limit.
    Max,
}

/// Where a covered window is while it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// On a display that nobody sees.
    AgentDisplay,
    /// Back at its place.
    Restore,
}

/// How much of a window to read.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all(deserialize = "camelCase"), default)]
pub struct Limits {
    /// The length of each text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_limit: Option<TextLimit>,
    /// The number of elements.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tree_nodes: Option<u32>,
    /// How deep the tree is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tree_depth: Option<u32>,
    /// Where the window is meanwhile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_placement: Option<Placement>,
}

/// How a click reaches the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickMethod {
    /// What fits best.
    Auto,
    /// The action of the element.
    Accessibility,
    /// An event for the app alone.
    AppPost,
    /// The same for windows of Chromium in the background.
    SkyClick,
}

/// How a key reaches the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyMethod {
    /// What fits best.
    Auto,
    /// For windows of Chromium in the background.
    SkyKey,
}

/// The apps of this Mac.
#[derive(Debug, Default)]
pub struct Mac {
    runtime: Runtime,
    scripts: Scripts,
    /// The names that menu bars show, by what the code calls the apps.
    names: HashMap<String, String>,
}

/// The name of the app in the first lines of a state: `Window: "Title", App: Notes.`
fn name_in(state: &str) -> Option<&str> {
    let header = state.lines().find(|line| line.starts_with("Window: "))?;
    header.strip_suffix('.')?.rsplit_once(", App: ").map(|(_, name)| name)
}

impl Mac {
    /// Nothing is started until it is needed.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    async fn call(&mut self, tool: &'static str, app: &str, mut arguments: Value) -> Result<Reply, MacError> {
        arguments["app"] = app.into();
        // What is not given is left out, as the runtime takes no null.
        if let Value::Object(arguments) = &mut arguments {
            arguments.retain(|_, value| !value.is_null());
        }
        self.runtime.call(tool, arguments).await
    }

    async fn act(&mut self, tool: &'static str, app: &str, arguments: Value) -> Result<(), MacError> {
        self.call(tool, app, arguments).await.map(drop)
    }

    /// The apps that run or were used lately.
    ///
    /// # Errors
    /// When the runtime does not answer.
    pub async fn apps(&mut self) -> Result<Vec<App>, MacError> {
        Ok(apps::parse(&self.runtime.call("list_apps", json!({})).await?.text))
    }

    /// The state of the front window of an app, which is started when it does not run.
    ///
    /// # Errors
    /// When there is no such app, or the user has not allowed to read it.
    pub async fn observe(&mut self, app: &str, limits: &Limits) -> Result<String, MacError> {
        let mut arguments = serde_json::to_value(limits).map_err(|error| MacError::Runtime(error.to_string()))?;
        // Taking a picture is most of the work, and the state does not need one.
        arguments["include_screenshot"] = false.into();
        let state = self.call("get_app_state", app, arguments).await?.text;
        if let Some(name) = name_in(&state) {
            self.names.insert(app.to_owned(), name.to_owned());
        }
        Ok(state.lines().filter(|line| !line.starts_with("Screenshot omitted by include_screenshot")).collect::<Vec<_>>().join("\n"))
    }

    /// A picture of the front window of an app.
    ///
    /// # Errors
    /// When there is none.
    pub async fn screenshot(&mut self, app: &str) -> Result<Vec<u8>, MacError> {
        let image = self.call("get_app_state", app, json!({ "text_limit": 1 })).await?.image;
        image.and_then(|image| BASE64_STANDARD.decode(image).ok()).ok_or_else(|| MacError::NoPicture(app.to_owned()))
    }

    /// Click an element of the last state.
    ///
    /// # Errors
    /// When the runtime refuses it.
    pub async fn click(&mut self, app: &str, index: usize, click: Click, method: Option<ClickMethod>) -> Result<(), MacError> {
        let target = json!({ "element_index": index.to_string() });
        self.click_target(app, target, click, method).await
    }

    /// Click a point of the window, in the pixels of its screenshot.
    ///
    /// # Errors
    /// When the runtime refuses it.
    pub async fn click_at(&mut self, app: &str, point: Point, click: Click, method: Option<ClickMethod>) -> Result<(), MacError> {
        self.click_target(app, json!({ "x": point.x, "y": point.y }), click, method).await
    }

    async fn click_target(&mut self, app: &str, mut target: Value, click: Click, method: Option<ClickMethod>) -> Result<(), MacError> {
        target["mouse_button"] = json!(click.button);
        target["click_count"] = click.count.into();
        target["click_method"] = json!(method);
        self.act("click", app, target).await
    }

    /// Drag from one point of the window to another.
    ///
    /// # Errors
    /// When the runtime refuses it.
    pub async fn drag(&mut self, app: &str, from: Point, to: Point) -> Result<(), MacError> {
        self.act("drag", app, json!({ "from_x": from.x, "from_y": from.y, "to_x": to.x, "to_y": to.y })).await
    }

    /// Scroll at an element by pages.
    ///
    /// # Errors
    /// When the runtime refuses it.
    pub async fn scroll(&mut self, app: &str, index: usize, direction: Scroll, pages: f64) -> Result<(), MacError> {
        self.act("scroll", app, json!({ "element_index": index.to_string(), "direction": direction, "pages": pages })).await
    }

    /// Replace the value of an element.
    ///
    /// # Errors
    /// When the element does not take it.
    pub async fn set_value(&mut self, app: &str, index: usize, value: &str) -> Result<(), MacError> {
        self.act("set_value", app, json!({ "element_index": index.to_string(), "value": value })).await
    }

    /// Run an action that an element lists.
    ///
    /// # Errors
    /// When the element does not have it.
    pub async fn perform(&mut self, app: &str, index: usize, action: &str) -> Result<(), MacError> {
        self.act("perform_secondary_action", app, json!({ "element_index": index.to_string(), "action": action })).await
    }

    /// Type a text where the app has its cursor.
    ///
    /// # Errors
    /// When the runtime refuses it.
    pub async fn type_text(&mut self, app: &str, text: &str, method: Option<KeyMethod>) -> Result<(), MacError> {
        self.act("type_text", app, json!({ "text": text, "key_method": method })).await
    }

    /// Press a key or a chord, such as "Return" or "cmd+s".
    ///
    /// # Errors
    /// When the runtime has no such key.
    pub async fn press_key(&mut self, app: &str, chord: &str, method: Option<KeyMethod>) -> Result<(), MacError> {
        match key(chord)? {
            Key::Press(key) => self.act("press_key", app, json!({ "key": key, "key_method": method })).await,
            Key::Type(text) => self.type_text(app, &text, method).await,
        }
    }

    /// Paste a text, and put back what the user had copied.
    ///
    /// # Errors
    /// When the pasteboard could not be put back.
    pub async fn paste(&mut self, app: &str, text: &str, format: PasteFormat, method: Option<KeyMethod>) -> Result<(), MacError> {
        let scripts = self.scripts.clone();
        scripts.with_pasteboard(text, format, self.press_key(app, "super+v", method)).await
    }

    async fn process(&mut self, app: &str) -> Process {
        if !self.names.contains_key(app) {
            let little = Limits { text_limit: Some(TextLimit::Characters(1)), max_tree_nodes: Some(1), ..Limits::default() };
            // Without a state, the name is what the code calls the app.
            let _ = self.observe(app, &little).await;
        }
        self.names.get(app).map_or_else(|| Process::of(app), |name| Process::Name(name.clone()))
    }

    /// The names in the menu bar, in a menu, or in a submenu. A separator is "-".
    ///
    /// # Errors
    /// When there is no such menu, or the user has not allowed it.
    pub async fn menu_items(&mut self, app: &str, path: &[String]) -> Result<Vec<String>, MacError> {
        let process = self.process(app).await;
        self.scripts.menu_items(&process, path).await
    }

    /// Run a menu command, and return its path as the app writes it.
    ///
    /// # Errors
    /// When there is no such item, or it is disabled.
    pub async fn menu(&mut self, app: &str, path: &[String]) -> Result<Vec<String>, MacError> {
        let process = self.process(app).await;
        self.scripts.click_menu(&process, path).await
    }

    /// The titles of the windows of an app.
    ///
    /// # Errors
    /// When the user has not allowed it.
    pub async fn windows(&mut self, app: &str) -> Result<Vec<String>, MacError> {
        let process = self.process(app).await;
        self.scripts.windows(&process).await
    }

    /// Bring a window in front of the others of its app.
    ///
    /// # Errors
    /// When no title fits.
    pub async fn focus_window(&mut self, app: &str, title: &str) -> Result<String, MacError> {
        let process = self.process(app).await;
        self.scripts.raise_window(&process, title).await
    }

    /// The text on the user's pasteboard.
    ///
    /// # Errors
    /// When it cannot be read.
    pub async fn read_clipboard(&self) -> Result<String, MacError> {
        tool("/usr/bin/pbpaste", None).await
    }

    /// Replace what is on the user's pasteboard.
    ///
    /// # Errors
    /// When it cannot be written.
    pub async fn write_clipboard(&self, text: &str) -> Result<(), MacError> {
        tool("/usr/bin/pbcopy", Some(text)).await.map(drop)
    }

    /// End the runtime, which puts back the windows that it has moved.
    pub async fn close(&mut self) {
        self.runtime.close().await;
    }
}

#[cfg(test)]
mod tests;
