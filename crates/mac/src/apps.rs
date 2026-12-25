//! The apps of the user, as the runtime lists them.

use serde::Serialize;

/// An app that runs, or that was used lately.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct App {
    /// Its bundle identifier.
    pub id: String,
    /// The name that the user knows.
    pub display_name: String,
    /// Whether it runs now.
    pub is_running: bool,
    /// The day on which it was last used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_date: Option<String>,
    /// How often it was used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_count: Option<u32>,
}

/// Read lines such as `Calculator — com.apple.calculator [running, uses=4]`.
pub(crate) fn parse(list: &str) -> Vec<App> {
    if list.trim().starts_with("No running top-level apps are visible") {
        return Vec::new();
    }
    list.lines().map(str::trim).filter(|line| !line.is_empty()).map(parse_line).collect()
}

fn parse_line(line: &str) -> App {
    let parts = line.strip_suffix(']').and_then(|line| line.rsplit_once(" [")).and_then(|(app, marks)| {
        let (name, id) = app.split_once(" — ").or_else(|| app.split_once(" -- "))?;
        Some((name.trim(), id.trim(), marks))
    });
    let Some((name, id, marks)) = parts else {
        return App { id: line.to_owned(), display_name: line.to_owned(), ..App::default() };
    };
    let mark = |wanted: &str| marks.split(',').find_map(|mark| mark.trim().strip_prefix(wanted));
    App {
        id: id.to_owned(),
        display_name: name.to_owned(),
        is_running: mark("running") == Some(""),
        last_used_date: mark("last-used=").map(str::to_owned),
        use_count: mark("uses=").and_then(|count| count.parse().ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::{App, parse};

    #[test]
    fn a_list_becomes_apps() {
        let list = "Calculator — com.apple.calculator [running, uses=4]\n\nNotes -- com.apple.Notes [last-used=2026-01-05]\nOdd line\n";
        let app = |id: &str, name: &str| App { id: id.into(), display_name: name.into(), ..App::default() };
        let expected = [
            App { is_running: true, use_count: Some(4), ..app("com.apple.calculator", "Calculator") },
            App { last_used_date: Some("2026-01-05".into()), ..app("com.apple.Notes", "Notes") },
            app("Odd line", "Odd line"),
        ];
        assert_eq!(parse(list), expected);
        assert_eq!(parse("No running top-level apps are visible to the runtime."), []);
    }
}
