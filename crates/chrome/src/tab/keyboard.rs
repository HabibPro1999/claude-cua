//! Typing, keys, pasting and setting values.

use super::{Button, Click, Evaluated, Tab, Target, pointer::complete};
use crate::{
    error::{ChromeError, Result},
    keys::Chord,
    page,
    tree::Element,
};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::time::{Instant, sleep};

/// What a line break in a text types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Newline {
    /// Return, which sends a message or a form.
    #[serde(rename = "enter")]
    Return,
    /// Return with shift, which never sends.
    #[serde(rename = "shift+enter")]
    ShiftReturn,
}

impl Newline {
    fn chord(self) -> &'static str {
        match self {
            Self::Return => "Return",
            Self::ShiftReturn => "shift+Return",
        }
    }
}

/// How to type a text.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Typing {
    /// With an event for each key, for pages that listen to them.
    per_key: bool,
    delay_ms: u64,
    newline: Option<Newline>,
}

/// What a pasted text is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PasteFormat {
    /// Plain text, also when it is Markdown.
    #[default]
    #[serde(alias = "md")]
    Text,
    /// HTML, for editors that show it.
    Html,
}

/// A text to select, and what is around it.
#[derive(Clone, Debug, Deserialize)]
pub struct Selection {
    text: String,
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    suffix: String,
    #[serde(default)]
    #[serde(rename = "selectionType")]
    kind: SelectionType,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum SelectionType {
    #[default]
    Text,
    CursorBefore,
    CursorAfter,
}

/// The text of a piece of HTML, for editors that take nothing else.
fn without_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some((text, tag)) = rest.split_once('<') {
        out.push_str(text);
        let Some((tag, after)) = tag.split_once('>') else {
            out.push('<');
            rest = tag;
            continue;
        };
        let name = tag.trim().trim_end_matches('/').trim_end().to_lowercase();
        if ["br", "/p", "/div", "/li", "/h1", "/h2", "/h3", "/h4", "/h5", "/h6"].contains(&&*name) {
            out.push('\n');
        }
        rest = after;
    }
    out.push_str(rest);
    out.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

impl Tab {
    /// The frame of another site that has the focus, or nothing for the page itself.
    async fn focused_frame(&self) -> Option<Arc<str>> {
        #[derive(Deserialize)]
        struct Described {
            node: Id,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Id {
            backend_node_id: i64,
        }
        if self.read(|state| state.frames.is_empty()) {
            return None;
        }
        let group = super::Group::new(self, None);
        let focused = json!({ "expression": page::FOCUSED, "objectGroup": group.name });
        let object = self.cdp::<Evaluated>("Runtime.evaluate", focused).await.ok()?.object().ok()?.object_id?;
        let Described { node } = self.cdp("DOM.describeNode", json!({ "objectId": object })).await.ok()?;
        self.frame_in(&Element { frame: None, node: node.backend_node_id }).await
    }

    /// Give the focus to a target; without one it stays where it is.
    async fn focus_on(&self, target: Option<&Target>) -> Result<()> {
        self.ready().await?;
        self.no_dialog()?;
        let Some(target) = target else { return Ok(()) };
        if let Target::Point(_) = target {
            return self.click(target, &Click::default()).await;
        }
        let element = self.element(target).await?;
        match self.focus_element(&element).await {
            Ok(()) => Ok(()),
            // What does not take the focus may give it to something in it when it is clicked.
            Err(_) => self.click_element(element, &Click::default()).await,
        }
    }

    async fn focus_element(&self, element: &Element) -> Result<()> {
        self.about::<IgnoredAny>(element, "DOM.focus", json!({})).await.map(drop)
    }

    /// Give the focus to an element.
    ///
    /// # Errors
    /// When there is no such element, or it does not take the focus.
    pub async fn focus(&self, target: &Target) -> Result<()> {
        self.focus_element(&self.element(target).await?).await?;
        self.acted();
        Ok(())
    }

    async fn press_chord(&self, chord: &str, duration: Duration) -> Result<()> {
        let Chord { down, up } = Chord::parse(chord)?;
        let tab = self.clone();
        complete(async move {
            tab.unless_dialog(tab.tell("Input.dispatchKeyEvent", down)).await?;
            sleep(duration).await;
            // While a dialog is open the page gets no keys.
            if tab.dialog().is_none() { tab.unless_dialog(tab.tell("Input.dispatchKeyEvent", up)).await } else { Ok(()) }
        })
        .await
    }

    /// Press keys, one after the other.
    ///
    /// # Errors
    /// When there is no such key or element.
    pub async fn press_keys(&self, target: Option<&Target>, chords: &[String], duration: Duration) -> Result<()> {
        for chord in chords {
            Chord::parse(chord)?;
        }
        self.focus_on(target).await?;
        for chord in chords {
            self.press_chord(chord, duration).await?;
        }
        self.acted();
        Ok(())
    }

    /// What a line break types where the focus is. Return alone sends the message of a chat,
    /// so in an editor with several lines it comes with shift. In a field with one line there
    /// is no other line, and Return is what is meant.
    async fn newline(&self, text: &str, wanted: Option<Newline>) -> &'static str {
        let newline = match wanted {
            Some(newline) => newline,
            None if !text.contains('\n') => Newline::Return,
            None => {
                let frame = self.focused_frame().await;
                let has_lines = self.evaluate_in::<bool>(frame.as_deref(), page::FOCUS_IS_MULTILINE).await.unwrap_or(false);
                if has_lines { Newline::ShiftReturn } else { Newline::Return }
            }
        };
        newline.chord()
    }

    /// Type a text where the focus is, or into an element.
    ///
    /// # Errors
    /// When there is no such element.
    pub async fn type_text(&self, target: Option<&Target>, text: &str, typing: Typing) -> Result<()> {
        self.focus_on(target).await?;
        let newline = self.newline(text, typing.newline).await;
        if typing.per_key {
            self.type_keys(text, newline, Duration::from_millis(typing.delay_ms)).await?;
        } else {
            for (at, line) in text.split('\n').enumerate() {
                if at > 0 {
                    self.press_chord(newline, Duration::ZERO).await?;
                }
                if !line.is_empty() {
                    self.tell("Input.insertText", json!({ "text": line })).await?;
                }
            }
        }
        self.acted();
        Ok(())
    }

    async fn type_keys(&self, text: &str, newline: &str, delay: Duration) -> Result<()> {
        for character in text.chars() {
            match character {
                '\n' => self.press_chord(newline, Duration::ZERO).await?,
                '\t' => self.press_chord("Tab", Duration::ZERO).await?,
                key => {
                    let down = json!({ "type": "keyDown", "key": key, "text": key, "unmodifiedText": key });
                    self.unless_dialog(self.tell("Input.dispatchKeyEvent", down)).await?;
                    self.unless_dialog(self.tell("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": key }))).await?;
                }
            }
            sleep(delay).await;
        }
        Ok(())
    }

    /// Paste a text where the focus is, or into an element. The clipboard is not used.
    ///
    /// # Errors
    /// When nothing there takes text.
    pub async fn paste(&self, target: Option<&Target>, text: &str, format: PasteFormat) -> Result<()> {
        self.focus_on(target).await?;
        let (plain, html) = match format {
            PasteFormat::Text => (text.to_owned(), None),
            PasteFormat::Html => (without_tags(text), Some(text)),
        };
        // The event has to be sent in the frame that has the focus.
        let frame = self.focused_frame().await;
        let outcome: String = self.evaluate_in(frame.as_deref(), &page::PASTE.call(&json!([plain, html]))).await?;
        self.acted();
        if outcome == "ignored" { Err(ChromeError::NothingPasted) } else { Ok(()) }
    }

    /// Set the value of a form field, an editor or a list, and return what it is then.
    ///
    /// # Errors
    /// When there is no such element, or it has no value.
    pub async fn set_value(&self, target: &Target, value: &str) -> Result<Value> {
        let element = self.element(target).await?;
        self.set(&element, value).await
    }

    async fn set(&self, element: &Element, value: &str) -> Result<Value> {
        let now = self.call(element, page::SET_VALUE, &[value]).await?;
        self.acted();
        Ok(now)
    }

    /// Fill in a text field. The page has reacted when this returns, so unless it asks the
    /// network for something, the next action need not wait.
    ///
    /// # Errors
    /// When there is no such element, or it has no value.
    pub async fn fill(&self, target: &Target, value: &str) -> Result<()> {
        let element = self.element(target).await?;
        let started = Instant::now();
        self.call::<Value>(&element, page::SET_VALUE, &[value]).await?;
        self.update(|state| state.activity.acted(Some(started)));
        Ok(())
    }

    /// Select a text in an element, and return what is selected then.
    ///
    /// # Errors
    /// When the text is not there.
    pub async fn select_text(&self, target: &Target, selection: &Selection) -> Result<String> {
        let Selection { text, prefix, suffix, kind } = selection;
        let element = self.element(target).await?;
        let selected = self.call(&element, page::SELECT_TEXT, &json!([text, prefix, suffix, kind])).await?;
        self.acted();
        Ok(selected)
    }

    /// Do something else with an element, by the name of the action.
    ///
    /// # Errors
    /// When there is no such action or element.
    pub async fn perform(&self, target: &Target, action: &str) -> Result<()> {
        let name: String = action.to_lowercase().chars().filter(|character| !" _-".contains(*character)).collect();
        let element = self.element(target).await?;
        match &*name {
            "focus" => self.focus_element(&element).await?,
            "blur" => self.call::<Value>(&element, page::BLUR, &[(); 0]).await.map(drop)?,
            "hover" => self.hover_element(element).await?,
            "scrollintoview" => self.scroll_into_view(&element).await?,
            "rightclick" | "contextmenu" | "showmenu" => self.click_element(element, &Click::with(Button::Right, 1)).await?,
            "doubleclick" => self.click_element(element, &Click::with(Button::Left, 2)).await?,
            "check" => self.set(&element, "true").await.map(drop)?,
            "uncheck" => self.set(&element, "false").await.map(drop)?,
            "expand" | "collapse" => {
                if self.is_expanded(&element).await? != (name == "expand") {
                    self.click_element(element, &Click::default()).await?;
                }
            }
            _ => return Err(ChromeError::NoAction(action.to_owned())),
        }
        self.acted();
        Ok(())
    }

    async fn is_expanded(&self, element: &Element) -> Result<bool> {
        let tree = self.tree().await?;
        Ok(tree.find(element).is_some_and(|node| tree.nodes[node].is("expanded")))
    }
}

#[cfg(test)]
mod tests {
    use super::without_tags;

    #[test]
    fn html_becomes_text() {
        assert_eq!(without_tags("<p>a <b>b</b><br/>c</p>d &lt;e&gt; &amp;"), "a b\nc\nd <e> &");
        assert_eq!(without_tags("1 < 2"), "1 < 2");
    }
}
