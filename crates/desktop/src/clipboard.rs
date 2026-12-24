//! Pasting without losing what the user had copied.

use crate::{error::DesktopError, tools::Tools};
use serde::Deserialize;
use std::time::Duration;

const TEXT: &str = "text/plain;charset=utf-8";
/// How long an app may take to read the clipboard after the paste shortcut.
const PASTE: Duration = Duration::from_millis(350);

/// What the pasted text is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PasteFormat {
    /// Plain text, which Markdown is as well.
    #[default]
    #[serde(alias = "md")]
    Text,
    /// HTML, for editors that take formatting.
    Html,
}

/// The formats a selection offers, reduced to the one to put back.
#[derive(Debug, PartialEq, Eq)]
enum Saved<'a> {
    Nothing,
    One(&'a str),
    /// Putting back only one of them would lose information.
    Several,
}

fn to_save<'a>(formats: &[&'a str]) -> Saved<'a> {
    let is_plain = |format: &str| {
        let format = format.to_lowercase();
        format.starts_with("text/plain") || ["utf8_string", "text", "string"].contains(&format.as_str())
    };
    match formats {
        [] => Saved::Nothing,
        [one] => Saved::One(one),
        [first, ..] if formats.iter().all(|format| is_plain(format)) => {
            Saved::One(formats.iter().find(|format| **format == TEXT).unwrap_or(first))
        }
        _ => Saved::Several,
    }
}

/// `wl-paste` fails when there is nothing to paste.
fn or_nothing(result: Result<Vec<u8>, DesktopError>) -> Result<Vec<u8>, DesktopError> {
    match result {
        Err(DesktopError::Tool { message, .. }) if message.contains("Nothing is copied") || message.contains("No selection") => {
            Ok(Vec::new())
        }
        other => other,
    }
}

impl Tools {
    /// The text on the clipboard, or an empty string.
    pub(crate) async fn read_clipboard(&self) -> Result<String, DesktopError> {
        let text = or_nothing(self.run("wl-paste", &["--no-newline", "--type", "text"], None).await)?;
        Ok(String::from_utf8_lossy(&text).into_owned())
    }

    /// Replace what is on the clipboard.
    pub(crate) async fn write_clipboard(&self, text: &str) -> Result<(), DesktopError> {
        self.start("wl-copy", &["--type", TEXT], text.as_bytes()).await
    }

    /// Put a text on the clipboard while `paste` runs, then put back what was there.
    pub(crate) async fn with_clipboard<T>(
        &self,
        text: &str,
        format: PasteFormat,
        paste: impl Future<Output = Result<T, DesktopError>>,
    ) -> Result<T, DesktopError> {
        let listed = or_nothing(self.run("wl-paste", &["--list-types"], None).await)?;
        let listed = String::from_utf8_lossy(&listed);
        let formats: Vec<_> = listed.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
        let saved = match to_save(&formats) {
            Saved::Nothing => None,
            Saved::One(format) => Some((format, self.selection(format).await?)),
            Saved::Several => return Err(DesktopError::RichClipboard),
        };

        let kind = if format == PasteFormat::Html { "text/html" } else { TEXT };
        // The hint keeps the text out of clipboard histories.
        self.start("wl-copy", &["--sensitive", "--type", kind], text.as_bytes()).await?;
        let pasted = paste.await;
        if pasted.is_ok() {
            tokio::time::sleep(PASTE).await;
        }
        // When the user copied something in the meantime, that stays.
        if self.selection(kind).await.is_ok_and(|now| now == text.as_bytes()) {
            match saved {
                Some((format, content)) => self.start("wl-copy", &["--type", format], &content).await?,
                None => self.start("wl-copy", &["--clear"], &[]).await?,
            }
        }
        pasted
    }

    async fn selection(&self, format: &str) -> Result<Vec<u8>, DesktopError> {
        self.run("wl-paste", &["--no-newline", "--type", format], None).await
    }
}

#[cfg(test)]
mod tests {
    use super::{Saved, TEXT, to_save};

    #[test]
    fn a_selection_is_saved_only_when_it_can_be_put_back() {
        assert_eq!(to_save(&[]), Saved::Nothing);
        assert_eq!(to_save(&["image/png"]), Saved::One("image/png"));
        assert_eq!(to_save(&["STRING", TEXT, "UTF8_STRING"]), Saved::One(TEXT));
        assert_eq!(to_save(&["text/html", "text/plain"]), Saved::Several);
    }
}
