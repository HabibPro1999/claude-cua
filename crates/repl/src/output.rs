//! What a call printed.

use std::fmt::Write as _;

/// Claude Code cuts results above about 25,000 tokens. A dense tree is about three characters
/// per token, so the text is cut here first, with advice.
const MAX_TEXT: usize = 60_000;
/// Text of this length that an observation already printed is not printed a second time.
const MIN_REPEAT: usize = 200;

/// One thing that a call printed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// Text.
    Text(String),
    /// A picture.
    Image {
        /// Its bytes in base64.
        data: String,
        /// Its media type.
        media_type: &'static str,
    },
}

/// What a call returned.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    /// What it printed, in order.
    pub items: Vec<Item>,
    /// Whether it ended with an error, which is then the last item.
    pub is_error: bool,
}

impl Output {
    /// All of the text.
    #[must_use]
    pub fn text(&self) -> String {
        let texts = self.items.iter().filter_map(|item| match item {
            Item::Text(text) => Some(text.as_str()),
            Item::Image { .. } => None,
        });
        texts.collect::<Vec<_>>().join("\n")
    }
}

/// Collects what the running call prints.
#[derive(Debug, Default)]
pub(crate) struct Collector {
    items: Vec<Item>,
    /// The places of the items that observations printed.
    observations: Vec<usize>,
}

impl Collector {
    pub(crate) fn write(&mut self, text: String, is_observation: bool) {
        // nodeRepl.write(await app.getAXState()) would show the state twice.
        let repeats = |at: &usize| matches!(&self.items[*at], Item::Text(shown) if shown.contains(&text));
        if !is_observation && text.len() >= MIN_REPEAT && self.observations.iter().any(repeats) {
            return;
        }
        if is_observation {
            self.observations.push(self.items.len());
        }
        self.items.push(Item::Text(text));
    }

    pub(crate) fn image(&mut self, data: String, media_type: &'static str) {
        self.items.push(Item::Image { data, media_type });
    }

    /// The output of a call that ended with a value, or with an error.
    pub(crate) fn finish(mut self, result: Result<Option<String>, String>) -> Output {
        let is_error = result.is_err();
        match result {
            Err(error) => self.items.push(Item::Text(error)),
            // The value of the last expression counts when nothing else was printed.
            Ok(value) if self.items.is_empty() => self.items.push(Item::Text(value.unwrap_or_else(|| "(no output)".to_owned()))),
            Ok(_) => {}
        }
        let mut room = MAX_TEXT;
        for item in &mut self.items {
            if let Item::Text(text) = item {
                room = cut(text, room);
            }
        }
        Output { items: self.items, is_error }
    }
}

/// Cut a text to the room that is left, and return the room after it.
fn cut(text: &mut String, room: usize) -> usize {
    let length = text.chars().count();
    if length <= room {
        return room - length;
    }
    let end = text.char_indices().nth(room).map_or(text.len(), |(end, _)| end);
    text.truncate(end);
    // Writing to a String cannot fail.
    let _ = write!(
        text,
        "\n… output truncated ({} more characters). Write less per call: read one part (a locator, {{ viewport: true }}, tab.find(text), {{ offset }}), or slice the value yourself.",
        length - room
    );
    0
}

/// The media type of a picture, from its first bytes in base64.
pub(crate) fn media_type(base64: &str) -> Option<&'static str> {
    match base64 {
        _ if base64.starts_with("iVBORw0KGgo") => Some("image/png"),
        _ if base64.starts_with("/9j/") => Some("image/jpeg"),
        _ if base64.starts_with("UklGR") => Some("image/webp"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Collector, Item, MAX_TEXT};

    #[test]
    fn a_state_that_was_shown_is_not_repeated() {
        let state = "12 button Save\n".repeat(20);
        let mut output = Collector::default();
        output.write(format!("Window\n{state}"), true);
        output.write(state.clone(), false);
        output.write("short".into(), false);
        assert_eq!(output.finish(Ok(None)).items, [Item::Text(format!("Window\n{state}")), Item::Text("short".into())]);
    }

    #[test]
    fn long_output_is_cut_between_characters_and_says_so() {
        let mut output = Collector::default();
        output.write("é".repeat(MAX_TEXT - 1), false);
        output.write("€uro".into(), false);
        output.write("nothing left".into(), false);
        let items = output.finish(Ok(None)).items;
        assert!(matches!(&items[1], Item::Text(text) if text.starts_with("€\n… output truncated (3 more")));
        assert!(matches!(&items[2], Item::Text(text) if text.starts_with("\n… output truncated (12 more")));
    }

    #[test]
    fn the_last_value_is_shown_only_when_nothing_was_printed() {
        assert_eq!(Collector::default().finish(Ok(Some("42".into()))).text(), "42");
        assert_eq!(Collector::default().finish(Ok(None)).text(), "(no output)");
        let mut output = Collector::default();
        output.write("printed".into(), false);
        assert_eq!(output.finish(Ok(Some("42".into()))).text(), "printed");
    }
}
