//! How a tree is printed for the model. A browser window has more than a thousand elements,
//! most of them unnamed wrappers and text that repeats its parent's name.

use crate::{
    element::{Element, Kind, Tree},
    role::Role,
};
use std::fmt::Write as _;

/// Deeper levels are printed at this one.
const MAX_INDENT: usize = 16;
/// How much of its content stands for the name of a control that has none.
const MAX_WORDS: usize = 80;

/// How much of a window to print.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// Everything that says something.
    #[default]
    Full,
    /// Only what can be operated, under the named structure it is in.
    Controls,
}

impl Tree {
    /// The tree as text, one element per line, each with its index.
    #[must_use]
    pub fn render(&self, view: View) -> String {
        let mut printer = Printer { tree: self, out: String::new() };
        if !self.elements.is_empty() {
            match view {
                View::Full => printer.full(0, 0),
                View::Controls => printer.controls(0, 0),
            }
        }
        printer.out
    }
}

fn squash(text: &str) -> String {
    text.split_whitespace().collect()
}

struct Printer<'a> {
    tree: &'a Tree,
    out: String,
}

impl<'a> Printer<'a> {
    fn children(&self, index: usize) -> impl Iterator<Item = (usize, &'a Element)> + use<'a> {
        let elements = &self.tree.elements;
        elements[index].children.iter().map(move |&child| (child, &elements[child]))
    }

    /// The children as they are shown: an unnamed wrapper that does nothing gives way to its own.
    fn shown_children(&self, index: usize) -> Vec<usize> {
        self.children(index)
            .flat_map(|(at, child)| {
                let says_nothing = child.kind() == Kind::Wrapper
                    && child.name.is_empty()
                    && child.value.is_none()
                    && child.states.labels().next().is_none()
                    && child.notable_actions().next().is_none()
                    && !child.is_pressable();
                if says_nothing { self.shown_children(at) } else { vec![at] }
            })
            .collect()
    }

    /// Text without anything of its own to operate or to look into.
    fn is_plain_text(&self, index: usize) -> bool {
        let element = &self.tree.elements[index];
        matches!(element.role, Role::Label | Role::Static) && element.children.is_empty() && !element.is_pressable()
    }

    fn full(&mut self, index: usize, depth: usize) {
        let mut children = self.shown_children(index);
        let mut text = String::new();
        if !children.is_empty() && children.iter().all(|&child| self.is_plain_text(child)) {
            let names = children.iter().map(|&child| self.tree.elements[child].name.as_str());
            let joined = names.filter(|name| !name.is_empty()).collect::<Vec<_>>().join(" ");
            let name = &self.tree.elements[index].name;
            if name.is_empty() {
                text = joined;
                children.clear();
            } else if squash(name).contains(&squash(&joined)) {
                children.clear();
            }
        }
        self.line(index, depth, &text);
        for child in children {
            self.full(child, depth + 1);
        }
    }

    fn controls(&mut self, index: usize, depth: usize) {
        let element = &self.tree.elements[index];
        let is_control = element.kind() == Kind::Control;
        // A clickable area around other controls says no more than they do.
        let operable = is_control || element.is_pressable() && (!element.name.is_empty() || !self.holds_control(index));
        let words = if operable && element.name.is_empty() { self.words(index) } else { String::new() };
        let named = !element.name.is_empty();

        let inner = if operable && (is_control || named || !words.is_empty()) {
            self.line(index, depth, &words);
            depth + 1
        } else if element.role == Role::Heading && named {
            self.line(index, depth, "");
            depth
        } else if element.kind() == Kind::Context && named && self.holds_control(index) {
            self.line(index, depth, "");
            depth + 1
        } else {
            depth
        };
        for (child, _) in self.children(index) {
            self.controls(child, inner);
        }
    }

    fn holds_control(&self, index: usize) -> bool {
        self.children(index).any(|(at, child)| child.kind() == Kind::Control || child.is_pressable() || self.holds_control(at))
    }

    /// The first words inside a control that has no name of its own.
    fn words(&self, index: usize) -> String {
        let mut words = Vec::new();
        self.collect_words(index, &mut words);
        let text = words.join(" ");
        match text.char_indices().nth(MAX_WORDS) {
            Some((end, _)) => format!("{}…", &text[..end]),
            None => text,
        }
    }

    fn collect_words(&self, index: usize, words: &mut Vec<&'a str>) {
        for (at, child) in self.children(index) {
            if words.iter().map(|word| word.len()).sum::<usize>() > MAX_WORDS {
                return;
            }
            if child.name.is_empty() { self.collect_words(at, words) } else { words.push(&child.name) }
        }
    }

    fn line(&mut self, index: usize, depth: usize, text: &str) {
        let element = &self.tree.elements[index];
        let out = &mut self.out;
        if !out.is_empty() {
            out.push('\n');
        }
        // Writing to a String cannot fail.
        let _ = write!(out, "{:indent$}{index} {}", "", element.role.name(), indent = 2 * depth.min(MAX_INDENT));
        if !element.name.is_empty() {
            let _ = write!(out, " {}", element.name);
        }
        if !text.is_empty() {
            let _ = write!(out, ": {text}");
        }
        if let Some(value) = &element.value {
            let _ = write!(out, " Value: {value}");
        }
        for label in element.states.labels() {
            let _ = write!(out, " ({label})");
        }
        if element.kind() == Kind::Control && !element.states.is_enabled() {
            out.push_str(" (disabled)");
        }
        for (at, action) in element.notable_actions().enumerate() {
            let _ = write!(out, "{}{action}", if at == 0 { ", Secondary Actions: " } else { ", " });
        }
    }
}
