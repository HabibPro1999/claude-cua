//! States and page text stay in the transcript of the conversation, so the keys and tokens
//! that a page shows are masked in them. Code that needs a value reads it on purpose.

use regex::{Captures, Regex};
use std::{borrow::Cow, sync::LazyLock};

/// Formats that are secrets by their shape.
const KNOWN: &str = r"(?x)\b(?:
    sk-[A-Za-z0-9_-]{20,} | re_[A-Za-z0-9_]{20,} | rnd_[A-Za-z0-9]{20,} | whsec_[A-Za-z0-9+/=_-]{20,}
  | gh[pousr]_[A-Za-z0-9]{30,} | github_pat_[A-Za-z0-9_]{30,} | glpat-[A-Za-z0-9_-]{20,} | xox[abprs]-[A-Za-z0-9-]{20,}
  | AKIA[0-9A-Z]{16} | AIza[0-9A-Za-z_-]{35}
  | eyJ[A-Za-z0-9_-]{15,}\.eyJ[A-Za-z0-9_-]{15,}\.[A-Za-z0-9_-]{10,}
)";
const PRIVATE_KEY: &str = r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?(?:-----END [A-Z ]*PRIVATE KEY-----|\z)";
/// `user:password@` in a connection string.
const URL_PASSWORD: &str = r"(?i)(?<before>\b[a-z][a-z0-9+.-]*://[^\s:/@]+:)(?<password>[^\s@/]{3,})@";

#[expect(clippy::expect_used, reason = "the patterns are constants, and the tests compile each one")]
fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a constant pattern is valid")
}

static SHAPES: LazyLock<[Regex; 2]> = LazyLock::new(|| [compile(PRIVATE_KEY), compile(KNOWN)]);
static PASSWORDS: LazyLock<Regex> = LazyLock::new(|| compile(URL_PASSWORD));

fn hidden(text: &str) -> String {
    format!("‹secret hidden: {} characters›", text.chars().count())
}

/// The text with keys, tokens, private keys and URL passwords replaced by a note of their length.
#[must_use]
pub fn mask_secrets(text: &str) -> Cow<'_, str> {
    let mut masked = Cow::Borrowed(text);
    for shape in SHAPES.iter() {
        if let Cow::Owned(next) = shape.replace_all(&masked, |found: &Captures| hidden(&found[0])) {
            masked = Cow::Owned(next);
        }
    }
    let password = |found: &Captures| format!("{}{}@", &found["before"], hidden(&found["password"]));
    if let Cow::Owned(next) = PASSWORDS.replace_all(&masked, password) {
        masked = Cow::Owned(next);
    }
    masked
}

/// Whether the value of a form field is most likely a key or a token: one long run of mixed
/// letters and digits. Only for field values: in running text that is often a commit or an id.
#[must_use]
pub fn looks_like_token(value: &str) -> bool {
    let text = value.trim();
    text.len() >= 32
        && !text.starts_with(['/', '~', '.'])
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-+/=".contains(&byte))
        && text.bytes().any(|byte| byte.is_ascii_digit())
        && text.bytes().any(|byte| byte.is_ascii_alphabetic())
}

/// A field value as a state may show it.
#[must_use]
pub fn mask_field_value(value: &str) -> Cow<'_, str> {
    if looks_like_token(value) {
        let length = value.trim().len();
        return Cow::Owned(format!("‹secret hidden: {length} characters; read it with locator.inputValue()›"));
    }
    mask_secrets(value)
}

#[cfg(test)]
mod tests {
    use super::{looks_like_token, mask_field_value, mask_secrets};

    #[test]
    fn masks_keys_and_passwords() {
        let key = format!("re_{}", "Ab12".repeat(8));
        assert_eq!(mask_secrets(&format!("API key {key} created")), "API key ‹secret hidden: 35 characters› created");
        assert_eq!(
            mask_secrets("postgres://app:s3cretpass@db.internal:5432/main"),
            "postgres://app:‹secret hidden: 10 characters›@db.internal:5432/main"
        );
        let pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----";
        assert_eq!(mask_secrets(pem), format!("‹secret hidden: {} characters›", pem.len()));
        assert!(!mask_secrets("-----BEGIN PRIVATE KEY-----\ncut off").contains("cut off"));
    }

    #[test]
    fn leaves_ordinary_text_alone() {
        for plain in ["Deploy succeeded for 3f2a9c1: fix login", "https://example.com/with/1234567890/segments", "Total: 42 €"] {
            assert_eq!(mask_secrets(plain), plain);
        }
    }

    #[test]
    fn a_field_value_that_looks_like_a_token_is_masked() {
        assert!(mask_field_value(&"f3A9".repeat(10)).contains("secret hidden: 40 characters; read it with"));
        for plain in ["~/Projects/a1/a-very-long-path-without-any-space", "https://example.com/a1b2c3d4e5f6a7b8c9", "short1"] {
            assert!(!looks_like_token(plain), "{plain}");
        }
    }
}
