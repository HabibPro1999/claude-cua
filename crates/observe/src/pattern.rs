//! A text, or a regular expression with the syntax and the meaning that it has in JavaScript.

use regress::{Flags, Regex};
use serde::Deserialize;
use std::{borrow::Cow, fmt, sync::mpsc, thread, time::Duration};

/// How long a regular expression may take for all that it is tried on. With nested repetition
/// it can take years, and nothing else would run in that time.
const PATIENCE: Duration = Duration::from_secs(1);

/// What to look for: `"text"`, or `{ "regex": "source", "flags": "i" }`.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "Written")]
pub enum Pattern {
    /// A text, in upper or lower case.
    Text(String),
    /// A regular expression.
    Regex {
        /// What is between the slashes.
        source: String,
        /// The flags, without the two that make a JavaScript object remember a position.
        flags: String,
        /// The expression, ready to use.
        compiled: Regex,
    },
}

#[derive(Deserialize)]
#[serde(untagged, expecting = "expected a text or a regular expression")]
enum Written {
    Text(String),
    Regex { regex: String, flags: String },
}

/// A regular expression that would hold everything up.
#[derive(Debug, thiserror::Error)]
#[error("The regular expression {0} takes too long. Write it without a repetition inside a repetition.")]
pub struct TooSlow(String);

impl TryFrom<Written> for Pattern {
    type Error = regress::Error;

    fn try_from(written: Written) -> Result<Self, Self::Error> {
        match written {
            Written::Text(text) => Ok(Self::Text(text)),
            Written::Regex { regex, flags } => Self::regex(regex, &flags),
        }
    }
}

impl Pattern {
    /// A regular expression.
    ///
    /// # Errors
    /// When the syntax is wrong.
    pub fn regex(source: String, flags: &str) -> Result<Self, regress::Error> {
        let flags = flags.replace(['g', 'y'], "");
        // Without `u`, JavaScript sees half characters. Nobody wants to match those.
        let compiled = Regex::with_flags(&source, Flags::from(&*flags))?;
        Ok(Self::Regex { source, flags, compiled })
    }

    /// Which of the texts contain it, by their positions.
    ///
    /// # Errors
    /// When a regular expression takes too long.
    pub fn which<T: Into<String>>(&self, texts: impl IntoIterator<Item = T>) -> Result<Vec<usize>, TooSlow> {
        let texts = texts.into_iter().map(Into::into);
        match self {
            Self::Text(wanted) => {
                let wanted = wanted.to_lowercase();
                Ok(texts.enumerate().filter(|(_, text)| text.to_lowercase().contains(&wanted)).map(|(at, _)| at).collect())
            }
            Self::Regex { compiled, .. } => {
                let (compiled, texts) = (compiled.clone(), texts.collect::<Vec<_>>());
                let (found, answer) = mpsc::channel();
                thread::spawn(move || {
                    let positions = (0..texts.len()).filter(|&at| compiled.find(&texts[at]).is_some()).collect();
                    // Nobody waits any more when it took too long.
                    let _ = found.send(positions);
                });
                answer.recv_timeout(PATIENCE).map_err(|_| TooSlow(self.to_string()))
            }
        }
    }

    /// Whether a text contains it.
    ///
    /// # Errors
    /// When a regular expression takes too long.
    pub fn is_in(&self, text: &str) -> Result<bool, TooSlow> {
        Ok(!self.which([text])?.is_empty())
    }

    /// How page functions take it: the text or the source, the mode, and the flags.
    #[must_use]
    pub fn for_page(&self, exact: bool) -> [Cow<'_, str>; 3] {
        let (text, mode, flags) = match self {
            Self::Text(text) => (text, if exact { "exact" } else { "includes" }, ""),
            Self::Regex { source, flags, .. } => (source, "regex", &**flags),
        };
        [Cow::Borrowed(text), Cow::Borrowed(mode), Cow::Borrowed(flags)]
    }
}

/// As JavaScript writes it.
impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => write!(f, "{text:?}"),
            Self::Regex { source, flags, .. } => write!(f, "/{source}/{flags}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Pattern;

    fn pattern(json: &str) -> Pattern {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_text_is_found_in_any_case() {
        let save = pattern(r#""Save""#);
        assert_eq!(save.which(["autosave is on", "sav e", "SAVE"]).unwrap(), [0, 2]);
        assert_eq!(save.to_string(), "\"Save\"");
        assert_eq!(save.for_page(true), ["Save", "exact", ""]);
    }

    #[test]
    fn a_regular_expression_means_what_it_means_in_javascript() {
        let total = pattern(r#"{ "regex": "(?<=total )\\d+$", "flags": "gi" }"#);
        assert_eq!(total.which(["Total 42", "Total 42", "Total 42 €"]).unwrap(), [0, 1], "it does not remember a position");
        assert_eq!(total.to_string(), r"/(?<=total )\d+$/i");
        assert_eq!(total.for_page(false), [r"(?<=total )\d+$", "regex", "i"]);
    }

    #[test]
    fn a_regular_expression_does_not_hold_everything_up() {
        let nested = pattern(r#"{ "regex": "^(a+)+$", "flags": "" }"#);
        assert!(nested.is_in("aaa").unwrap());
        assert!(nested.is_in(&format!("{}b", "a".repeat(40))).unwrap_err().to_string().contains("/^(a+)+$/ takes too long"));
    }

    #[test]
    fn wrong_syntax_is_an_error() {
        assert!(serde_json::from_str::<Pattern>(r#"{ "regex": "(", "flags": "" }"#).is_err());
        assert!(serde_json::from_str::<Pattern>("7").unwrap_err().to_string().contains("expected a text or a regular expression"));
    }
}
