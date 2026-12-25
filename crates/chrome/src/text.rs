//! Small helpers for texts that are shown.

/// The text on one line, with single spaces.
pub(crate) fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// At most so many characters of a text.
pub(crate) fn cut(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// The address without its scheme and its fragment.
pub(crate) fn short_url(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once(':')?;
    if scheme == "javascript" {
        return None;
    }
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let rest = rest.split_once('#').map_or(rest, |(rest, _)| rest);
    // Nothing is left of a link to a place on a page without an address.
    let rest = rest.strip_suffix('/').filter(|host| !host.contains('/')).unwrap_or(rest);
    (!rest.is_empty()).then(|| cut(rest, 80))
}

/// The host and the port of an address.
#[must_use]
pub fn site(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::{cut, flat, short_url, site};

    #[test]
    fn texts_are_made_shorter() {
        assert_eq!(flat("  a\n\t b\u{a0}c "), "a b c");
        assert_eq!((cut("€uro", 2), cut("€uro", 4)), ("€u…".to_owned(), "€uro".to_owned()));
    }

    #[test]
    fn addresses() {
        assert_eq!(short_url("https://example.com/").as_deref(), Some("example.com"));
        assert_eq!(short_url("https://example.com/a/?b=c#d").as_deref(), Some("example.com/a/?b=c"));
        assert_eq!(short_url("mailto:me@example.com").as_deref(), Some("me@example.com"));
        assert_eq!(short_url("javascript:void(0)"), None);
        assert_eq!(site("http://user@localhost:3000?x"), Some("localhost:3000"));
        assert_eq!(site("about:blank"), None);
    }
}
