//! Finding elements in a state. The state is an indented tree, so an element is inside the
//! nearest lines above it that are indented less.

use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// How many of the elements around a match are named.
const MAX_PATH: usize = 2;
/// How much of each of them is shown.
const MAX_NAME: usize = 50;
pub(crate) const DEFAULT_LIMIT: usize = 25;

/// What to look for.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Wanted {
    /// Lines with this text, in upper or lower case.
    Text(String),
    /// These lines of the state, counted from 0.
    Lines(Vec<usize>),
}

/// The elements that match.
#[derive(Debug, Serialize)]
pub(crate) struct Found {
    /// The first of them, up to the limit.
    pub matches: Vec<Match>,
    #[serde(skip)]
    total: usize,
}

/// One element that matches.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Match {
    index: usize,
    line: String,
    path: Vec<String>,
}

/// An element line starts with its index. The header above the tree does not.
fn element_index(line: &str) -> Option<usize> {
    line.trim_start().split_once(' ')?.0.parse().ok()
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// A line without its actions, cut to a readable length.
fn short(line: &str) -> String {
    let name = line.split("Secondary Actions:").next().unwrap_or(line).trim().trim_end_matches(',');
    match name.char_indices().nth(MAX_NAME) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name.to_owned(),
    }
}

fn path(lines: &[&str], at: usize) -> Vec<String> {
    let mut level = indent(lines[at]);
    let mut path = Vec::new();
    for line in lines[..at].iter().rev() {
        if level == 0 || path.len() == MAX_PATH {
            break;
        }
        if !line.trim().is_empty() && indent(line) < level {
            level = indent(line);
            if element_index(line).is_some() {
                path.push(short(line));
            }
        }
    }
    path.reverse();
    path
}

pub(crate) fn search(state: &str, wanted: &Wanted, limit: usize) -> Found {
    let lines: Vec<&str> = state.split('\n').collect();
    let hits: Vec<usize> = match wanted {
        Wanted::Text(text) => {
            let text = text.to_lowercase();
            (0..lines.len()).filter(|&at| lines[at].to_lowercase().contains(&text)).collect()
        }
        Wanted::Lines(hits) => hits.iter().copied().filter(|&at| at < lines.len()).collect(),
    };
    let elements: Vec<_> = hits.into_iter().filter_map(|at| Some((at, element_index(lines[at])?))).collect();
    let matches = elements.iter().take(limit);
    let matches = matches.map(|&(at, index)| Match { index, line: lines[at].trim().to_owned(), path: path(&lines, at) }).collect();
    Found { matches, total: elements.len() }
}

impl Found {
    /// The result as the model reads it.
    pub(crate) fn render(&self, named: &str, place: &str) -> String {
        if self.total == 0 {
            return format!("No element matches {named} in {place}. Try another word, or a screenshot.");
        }
        let plural = if self.total == 1 { "match" } else { "matches" };
        let mut out = format!("{} {plural} for {named} in {place}", self.total);
        // Writing to a String cannot fail.
        if self.total > self.matches.len() {
            let _ = write!(out, " (first {} shown)", self.matches.len());
        }
        out.push(':');
        for Match { line, path, .. } in &self.matches {
            let _ = write!(out, "\n{line}");
            if !path.is_empty() {
                let _ = write!(out, "   (in {})", path.join(" > "));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{Wanted, search};

    const STATE: &str = "Hyprland editor [focused] 800x600
Window: \"Save as\", App: editor.
0 frame Save as
  1 panel Files, Secondary Actions: click
    2 label Report
    3 button Save, Secondary Actions: click
  4 button Cancel";

    fn text(text: &str) -> Wanted {
        Wanted::Text(text.to_owned())
    }

    #[test]
    fn elements_are_found_with_what_they_are_in() {
        let found = search(STATE, &text("SAVE"), 25);
        assert_eq!(
            found.render("\"SAVE\"", "editor"),
            "2 matches for \"SAVE\" in editor:\n0 frame Save as\n3 button Save, Secondary Actions: click   (in 0 frame Save as > 1 panel Files)"
        );
        assert_eq!(found.matches[1].index, 3);
    }

    #[test]
    fn a_limit_shows_how_many_there_are() {
        let found = search(STATE, &text("button"), 1);
        assert_eq!(found.matches.len(), 1);
        assert!(found.render("\"button\"", "editor").starts_with("2 matches for \"button\" in editor (first 1 shown):\n"));
    }

    #[test]
    fn lines_that_are_no_elements_do_not_count() {
        let found = search(STATE, &Wanted::Lines(vec![0, 1, 4, 99]), 25);
        assert_eq!(found.matches.iter().map(|found| found.index).collect::<Vec<_>>(), [2]);
        assert_eq!(
            search(STATE, &text("nowhere"), 25).render("/x/", "editor"),
            "No element matches /x/ in editor. Try another word, or a screenshot."
        );
    }
}
