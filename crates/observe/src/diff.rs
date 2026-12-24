//! Line diff for accessibility trees, to keep repeated observations small.
//!
//! Lines are compared whole, element index included. An element that keeps its text but
//! gets a new index shows up as removed and added, so a diff never hides an index change.

use std::fmt::Write as _;

/// Above this many table cells a diff costs more than printing the tree.
const MAX_CELLS: usize = 4_000_000;
/// Unchanged lines shown around a change.
const CONTEXT: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Kept,
    Removed,
    Added,
}

/// A compact diff of two states, or `None` when the full state is the better answer.
#[must_use]
pub fn tree_diff(previous: &str, next: &str) -> Option<String> {
    if previous == next {
        return Some("(no changes since the last state)".to_owned());
    }
    let before: Vec<&str> = previous.split('\n').collect();
    let after: Vec<&str> = next.split('\n').collect();
    let lines = diff_lines(&before, &after)?;

    let count = |wanted| lines.iter().filter(|(change, _)| *change == wanted).count();
    let (removed, added) = (count(Change::Removed), count(Change::Added));
    if removed + added > (after.len() / 2).max(8) {
        return None;
    }
    let text = render(&lines, removed, added);
    // Only worth it when it saves at least a fifth.
    (text.len() * 5 < next.len() * 4).then_some(text)
}

fn render(lines: &[(Change, &str)], removed: usize, added: usize) -> String {
    let mut out =
        format!("(changes since the last state: {removed} removed, {added} added; unchanged lines omitted, their indices stay valid)");
    let mut last_shown = None;
    for (at, (change, line)) in lines.iter().enumerate() {
        let near = &lines[at.saturating_sub(CONTEXT)..lines.len().min(at + CONTEXT + 1)];
        if near.iter().all(|(change, _)| *change == Change::Kept) {
            continue;
        }
        if last_shown.is_some_and(|last| last + 1 < at) {
            out.push_str("\n  …");
        }
        last_shown = Some(at);
        let mark = match change {
            Change::Kept => ' ',
            Change::Removed => '-',
            Change::Added => '+',
        };
        // Writing to a String cannot fail.
        let _ = write!(out, "\n{mark} {line}");
    }
    out
}

/// The longest common subsequence as an edit list, or `None` when the input is too large.
fn diff_lines<'a>(before: &[&'a str], after: &[&'a str]) -> Option<Vec<(Change, &'a str)>> {
    let start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let (rest_before, rest_after) = (&before[start..], &after[start..]);
    let end = rest_before.iter().rev().zip(rest_after.iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, tail) = rest_before.split_at(rest_before.len() - end);
    let b = &rest_after[..rest_after.len() - end];

    let width = b.len() + 1;
    let cells = (a.len() + 1) * width;
    if cells > MAX_CELLS {
        return None;
    }
    // Filled from the end, so that the walk below goes forward.
    let mut table = vec![0_u32; cells];
    for (i, left) in a.iter().enumerate().rev() {
        for (j, right) in b.iter().enumerate().rev() {
            table[i * width + j] =
                if left == right { table[(i + 1) * width + j + 1] + 1 } else { table[(i + 1) * width + j].max(table[i * width + j + 1]) };
        }
    }

    let mut lines: Vec<_> = before[..start].iter().map(|line| (Change::Kept, *line)).collect();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            lines.push((Change::Kept, a[i]));
            i += 1;
            j += 1;
        } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
            lines.push((Change::Removed, a[i]));
            i += 1;
        } else {
            lines.push((Change::Added, b[j]));
            j += 1;
        }
    }
    lines.extend(a[i..].iter().map(|line| (Change::Removed, *line)));
    lines.extend(b[j..].iter().map(|line| (Change::Added, *line)));
    lines.extend(tail.iter().map(|line| (Change::Kept, *line)));
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::tree_diff;

    fn tree(changed: impl Fn(usize) -> bool) -> String {
        let line = |i| format!("[{i}] button \"B{i}\"{}", if changed(i) { " disabled" } else { "" });
        (0..40).map(line).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn shows_only_changed_lines_with_context() {
        let diff = tree_diff(&tree(|_| false), &tree(|i| i == 20)).unwrap();
        assert!(diff.contains("1 removed, 1 added"));
        assert!(diff.contains("  [19] button \"B19\"\n- [20] button \"B20\"\n+ [20] button \"B20\" disabled\n  [21]"));
        assert!(!diff.contains("[5]"));
    }

    #[test]
    fn separates_changes_that_are_apart() {
        let diff = tree_diff(&tree(|_| false), &tree(|i| i == 3 || i == 30)).unwrap();
        assert_eq!(diff.matches("  …").count(), 1);
    }

    #[test]
    fn falls_back_to_the_full_tree_when_most_lines_change() {
        assert_eq!(tree_diff(&tree(|_| false), &tree(|_| true)), None);
    }

    #[test]
    fn reports_identical_trees() {
        assert_eq!(tree_diff("a\nb", "a\nb").as_deref(), Some("(no changes since the last state)"));
    }
}
