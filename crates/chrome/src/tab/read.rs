//! Reading a page: its text, as Markdown, and its tables.

use super::{Tab, Target, state::Purpose};
use crate::{
    error::Result,
    page::{self, Function},
};
use cua_observe::mask_secrets;
use futures_util::future::join_all;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{borrow::Cow, fmt};

const MAX_TEXT: usize = 20_000;
/// More text of a page is not looked at.
const MAX_PAGE: usize = 2_000_000;
const MAX_ROWS: usize = 100;

/// How a text is written.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// As the page shows it.
    Text,
    /// With headings, links, lists, tables and code.
    Markdown,
}

/// Which part of a text to read.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Part {
    offset: usize,
    max_chars: Option<usize>,
    links: Option<bool>,
    secrets: bool,
}

/// A part of the text of a page or an element.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Text {
    /// The part.
    pub text: String,
    /// Where it ends.
    end: usize,
    /// How long the whole text is.
    total: usize,
}

/// For the model, with what is left to read.
impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { text, end, total } = self;
        if end < total {
            write!(
                f,
                "{text}\n… {} more characters ({total} in all). Continue with {{ offset: {end} }}, or pass a locator to read one part.",
                total - end
            )
        } else {
            f.write_str(if text.is_empty() { "(no text)" } else { text })
        }
    }
}

/// A table of a page.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Table {
    /// The names of the columns, if there are any.
    pub headers: Vec<String>,
    /// The first rows.
    pub rows: Vec<Vec<String>>,
    /// How many there are.
    pub total_rows: usize,
    #[serde(skip_serializing)]
    caption: String,
    #[serde(skip_serializing)]
    tables: usize,
}

/// For the model.
impl fmt::Display for Table {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { headers, rows, total_rows, caption, tables } = self;
        f.write_str("Table")?;
        if !caption.is_empty() {
            write!(f, " {caption:?}")?;
        }
        let columns = rows.iter().chain([headers]).map(Vec::len).max().unwrap_or_default();
        write!(f, ": {total_rows} rows × {columns} columns")?;
        if *tables > 1 {
            write!(f, " (the largest of {tables} tables here; pass a locator for another)")?;
        }
        for row in Some(headers).filter(|headers| !headers.is_empty()).into_iter().chain(rows) {
            write!(f, "\n{}", row.join(" | "))?;
        }
        if *total_rows > rows.len() {
            write!(f, "\n… {} more rows. Pass {{ maxRows }}.", total_rows - rows.len())?;
        }
        Ok(())
    }
}

/// Put the text of a frame where the text of the page says that the frame is. A frame that it
/// does not mention is hidden.
fn insert_frame(page: &mut String, line: &str, text: &str) {
    if let Some(at) = page.find(line).filter(|_| !text.is_empty()) {
        page.insert_str(at + line.len(), &format!("\n{text}\n[end of frame]"));
    }
}

fn masked(text: &str) -> String {
    mask_secrets(text).into_owned()
}

impl Tab {
    /// Call a function on an element, or on the page.
    async fn in_page<T: DeserializeOwned>(&self, target: Option<&Target>, function: Function, arguments: &Value) -> Result<T> {
        let Some(target) = target else { return self.evaluate(&function.call(arguments)).await };
        let element = self.element_to_read(target, true).await?;
        // An element that holds a frame of another site stands for the document in it.
        match self.frame_in(&element).await {
            Some(frame) => self.evaluate_in(Some(&frame), &function.call(arguments)).await,
            None => self.call(&element, function, arguments).await,
        }
    }

    /// The text of the page, or of an element.
    ///
    /// # Errors
    /// When there is no such element.
    pub async fn text(&self, target: Option<&Target>, format: Format, part: Part) -> Result<Text> {
        self.ready().await?;
        self.settle(Purpose::Read).await;
        let max_chars = part.max_chars.unwrap_or(MAX_TEXT);
        let arguments = |offset: usize, max_chars: usize| json!([format, offset, max_chars, part.links.unwrap_or(true)]);
        let frames = if target.is_none() { self.foreign_frames().await } else { Vec::new() };
        let mut read: Text = if frames.is_empty() {
            self.in_page(target, page::READ_TEXT, &arguments(part.offset, max_chars)).await?
        } else {
            let whole = page::READ_TEXT.call(&arguments(0, MAX_PAGE));
            let texts = frames.iter().map(async |frame| {
                let line = self.call::<String>(&frame.owner, page::FRAME_LINE, &[(); 0]);
                tokio::try_join!(line, self.evaluate_in::<Text>(Some(&frame.session), &whole)).ok()
            });
            let (page, frames) = tokio::join!(self.evaluate::<Text>(&whole), join_all(texts));
            let mut page = page?.text;
            for (line, frame) in frames.into_iter().flatten() {
                insert_frame(&mut page, &line, &frame.text);
            }
            let total = page.chars().count();
            let text = page.chars().skip(part.offset).take(max_chars).collect();
            Text { text, end: total.min(part.offset + max_chars), total }
        };
        if !part.secrets
            && let Cow::Owned(text) = mask_secrets(&read.text)
        {
            read.text = text;
        }
        Ok(read)
    }

    /// The table that is at, in or around an element, or the largest one of the page.
    ///
    /// # Errors
    /// When there is no table.
    pub async fn table(&self, target: Option<&Target>, max_rows: Option<usize>, secrets: bool) -> Result<Table> {
        self.ready().await?;
        self.settle(Purpose::Read).await;
        let mut table: Table = self.in_page(target, page::READ_TABLE, &json!([max_rows.unwrap_or(MAX_ROWS)])).await?;
        if !secrets {
            for cell in table.headers.iter_mut().chain(table.rows.iter_mut().flatten()) {
                *cell = masked(cell);
            }
        }
        Ok(table)
    }
}

#[cfg(test)]
mod tests {
    use super::{Table, Text, insert_frame};

    #[test]
    fn a_part_of_a_text_says_how_to_go_on() {
        let text = |end| Text { text: "abc".to_owned(), end, total: 10 };
        assert_eq!(text(10).to_string(), "abc");
        assert!(text(5).to_string().starts_with("abc\n… 5 more characters (10 in all). Continue with { offset: 5 }"));
    }

    #[test]
    fn a_table_is_shown_with_its_size() {
        let table = Table {
            headers: vec!["Name".to_owned(), "Status".to_owned()],
            rows: vec![vec!["a".to_owned(), "Live".to_owned()]],
            total_rows: 3,
            caption: "Services".to_owned(),
            tables: 1,
        };
        assert_eq!(table.to_string(), "Table \"Services\": 3 rows × 2 columns\nName | Status\na | Live\n… 2 more rows. Pass { maxRows }.");
    }

    #[test]
    fn the_text_of_a_frame_goes_where_the_frame_is() {
        let mut page = "above\n[frame: Card]\nbelow".to_owned();
        insert_frame(&mut page, "[frame: Card]", "Pay");
        insert_frame(&mut page, "[frame: Hidden]", "Nothing");
        assert_eq!(page, "above\n[frame: Card]\nPay\n[end of frame]\nbelow");
    }
}
