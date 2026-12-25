//! The accessibility tree as lines of text with the numbers of the elements. One walk serves
//! the whole page, a part of it, what is on screen, what can be operated, and a search.

use crate::{
    element::Elements,
    text::{cut, flat, short_url},
    tree::{Element, Node, Tree},
};
use cua_observe::{Pattern, TooSlow, mask_field_value, mask_secrets};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
};

const MAX_INDENT: usize = 24;
const MAX_DESCRIPTION: usize = 120;
/// How much text tells an item without a name from the others.
const MAX_SNIPPET: usize = 80;
/// How many of the elements around a match are named, and with how much of their names.
const MAX_PATH: usize = 2;
const MAX_PATH_NAME: usize = 40;

const TEXT: &str = "StaticText";
/// Roles that say nothing by themselves.
const WRAPPERS: &[&str] =
    &["generic", "none", "presentation", "LayoutTable", "LayoutTableRow", "LayoutTableCell", "Section", "div", "ListMarker"];
const CONTROLS: &[&str] = &[
    "button",
    "link",
    "textbox",
    "searchbox",
    "combobox",
    "checkbox",
    "radio",
    "switch",
    "slider",
    "spinbutton",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "tab",
    "option",
    "treeitem",
    "listbox",
    "MenuListOption",
    "ListBoxOption",
    "TextField",
    "PopUpButton",
    "DisclosureTriangle",
    "ToggleButton",
    "ColorWell",
    "Date",
    "DateTime",
    "InputTime",
    "heading",
];
/// Structure that says where an element is.
const LANDMARKS: &[&str] = &[
    "dialog",
    "alertdialog",
    "navigation",
    "main",
    "banner",
    "contentinfo",
    "complementary",
    "form",
    "search",
    "region",
    "menu",
    "menubar",
    "toolbar",
    "tablist",
    "tabpanel",
    "table",
    "grid",
    "row",
    "listitem",
    "article",
    "group",
    "radiogroup",
    "tree",
];
const ITEMS: &[&str] = &["row", "listitem", "article", "group"];
const STATES: &[&str] = &["focused", "disabled", "required", "invalid", "readonly", "selected", "modal", "multiselectable", "busy"];

/// Where an element is, seen from the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Position {
    Inside,
    Above,
    Below,
    /// Left or right of it, or without a size.
    Elsewhere,
}

/// Where the elements of the page are, and what a pointer can do with them.
#[derive(Debug, Default)]
pub(crate) struct Layout {
    pub positions: HashMap<Element, Position>,
    /// Elements that a pointer cursor starts at. They can be clicked, even without a role.
    pub clickable: HashSet<Element>,
}

/// What to show.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look<'a> {
    /// Only this node and what is in it.
    pub root: Option<usize>,
    /// Only what can be operated, under its headings and landmarks.
    pub is_interactive: bool,
    /// Only what is on screen.
    pub is_viewport: bool,
    pub layout: Option<&'a Layout>,
    pub max_lines: usize,
    pub max_chars: usize,
    /// The most characters of one name or text.
    pub max_text: usize,
    pub shows_secrets: bool,
}

impl Default for Look<'_> {
    fn default() -> Self {
        Self {
            root: None,
            is_interactive: false,
            is_viewport: false,
            layout: None,
            max_lines: 1200,
            max_chars: usize::MAX,
            max_text: 300,
            shows_secrets: false,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Line {
    pub index: Option<u32>,
    pub depth: usize,
    pub role: String,
    pub name: String,
    /// The line without its indentation and its number.
    pub text: String,
}

#[derive(Debug, Default)]
pub(crate) struct Rendered {
    pub lines: Vec<Line>,
    /// How many more lines there are.
    pub left_out: usize,
    /// How many elements are above and below the viewport.
    pub above: usize,
    pub below: usize,
}

impl Rendered {
    pub(crate) fn text(&self) -> String {
        self.lines.iter().map(Line::whole).collect::<Vec<_>>().join("\n")
    }
}

impl Line {
    fn whole(&self) -> String {
        let indent = "  ".repeat(self.depth.min(MAX_INDENT));
        self.index.map_or_else(|| format!("{indent}{}", self.text), |index| format!("{indent}[{index}] {}", self.text))
    }
}

pub(crate) fn render(tree: &Tree, elements: &mut Elements, look: Look<'_>) -> Rendered {
    let mut walk = Walk { tree, elements, look, marks: HashMap::new(), chars: 0, out: Rendered::default() };
    if let Some(root) = look.root.or_else(|| (!tree.nodes.is_empty()).then_some(0)) {
        if walk.is_narrow() {
            walk.mark(root, true);
        }
        if walk.is_transparent(root) {
            for child in walk.visible_children(root) {
                walk.node(child, 0);
            }
        } else {
            walk.node(root, 0);
        }
    }
    walk.out
}

/// What a narrow view does with a node.
#[derive(Clone, Copy, Debug)]
struct Mark {
    is_shown: bool,
    holds_shown: bool,
}

struct Walk<'a> {
    tree: &'a Tree,
    elements: &'a mut Elements,
    look: Look<'a>,
    marks: HashMap<usize, Mark>,
    chars: usize,
    out: Rendered,
}

impl<'a> Walk<'a> {
    fn at(&self, node: usize) -> &'a Node {
        &self.tree.nodes[node]
    }

    fn is_narrow(&self) -> bool {
        self.look.is_interactive || self.look.is_viewport
    }

    fn is_clickable(&self, node: usize) -> bool {
        let layout = self.look.layout.zip(self.at(node).element.as_ref());
        layout.is_some_and(|(layout, element)| layout.clickable.contains(element))
    }

    /// Its children take its place.
    fn is_transparent(&self, at: usize) -> bool {
        let node = self.at(at);
        !self.is_clickable(at)
            && (node.is_ignored || node.is_frame_root || WRAPPERS.contains(&&*node.role) && node.name.is_empty() && node.value.is_empty())
    }

    fn is_operable(&self, at: usize) -> bool {
        let node = self.at(at);
        let role = &*node.role;
        // A wrapper that takes the focus is usually an area that scrolls.
        !["RootWebArea", "Iframe"].contains(&role)
            && (CONTROLS.contains(&role) || self.is_clickable(at) || !WRAPPERS.contains(&role) && node.is("focusable"))
    }

    fn visible_children(&self, node: usize) -> Vec<usize> {
        let mut out = Vec::new();
        self.collect_children(node, &mut out);
        out
    }

    fn collect_children(&self, node: usize, out: &mut Vec<usize>) {
        for &child in &self.at(node).children {
            let Node { role, name, .. } = self.at(child);
            // The space between two elements on a line is a text of its own.
            if role == "LineBreak" || role == TEXT && name.trim().is_empty() {
                continue;
            }
            if self.is_transparent(child) {
                self.collect_children(child, out);
            } else {
                out.push(child);
            }
        }
    }

    /// Find out what a narrow view shows, and return whether it is this node or something in it.
    fn mark(&mut self, at: usize, is_parent_inside: bool) -> bool {
        let node = self.at(at);
        let mut is_inside = true;
        if self.look.is_viewport {
            let position = self.look.layout.zip(node.element.as_ref()).and_then(|(layout, element)| layout.positions.get(element));
            is_inside = position.map_or(is_parent_inside, |&position| position == Position::Inside);
            if !self.is_transparent(at) && node.role != TEXT && node.role != "LineBreak" {
                match position {
                    Some(Position::Above) => self.out.above += 1,
                    Some(Position::Below) => self.out.below += 1,
                    _ => {}
                }
            }
        }
        let mut holds_shown = false;
        for &child in &node.children {
            holds_shown |= self.mark(child, is_inside);
        }
        let is_shown = is_inside && !node.is_ignored && (!self.look.is_interactive || self.is_operable(at));
        self.marks.insert(at, Mark { is_shown, holds_shown });
        is_shown || holds_shown
    }

    /// The text in a node that its controls do not already say.
    fn snippet(&self, node: usize) -> String {
        let mut text = String::new();
        self.collect_text(node, &mut text);
        cut(&flat(&text), MAX_SNIPPET)
    }

    fn collect_text(&self, node: usize, text: &mut String) {
        for &child in &self.at(node).children {
            if text.len() > 4 * MAX_SNIPPET {
                return;
            }
            if self.at(child).role == TEXT {
                text.push_str(&self.at(child).name);
                text.push(' ');
            } else if !self.is_operable(child) {
                self.collect_text(child, text);
            }
        }
    }

    fn node(&mut self, at: usize, depth: usize) {
        let node = self.at(at);
        let children = self.visible_children(at);
        if self.is_narrow() {
            let Some(mark) = self.marks.get(&at).copied() else { return };
            if !mark.is_shown {
                if mark.holds_shown {
                    self.context(at, depth, children);
                }
                return;
            }
        }
        // A node with nothing but texts in it has them on its own line.
        let is_text = |&child: &usize| self.at(child).role == TEXT && self.at(child).children.is_empty();
        if !children.is_empty() && children.iter().all(is_text) {
            let texts: Vec<_> = children.iter().map(|&child| self.at(child).name.as_str()).collect();
            let text = flat(&texts.join(" "));
            // The name is often the same text with other spaces.
            let [name, plain] = [&node.name, &text].map(|text| text.split_whitespace().collect::<String>());
            let is_said = !name.is_empty() && (name.contains(&plain) || plain.contains(&name));
            self.emit(at, depth, if is_said { "" } else { &text });
            return;
        }
        self.emit(at, depth, "");
        for child in children {
            self.node(child, depth + 1);
        }
    }

    /// A node that is not shown itself, with something in it that is.
    fn context(&mut self, at: usize, depth: usize, children: Vec<usize>) {
        let node = self.at(at);
        let role = &*node.role;
        // An item without a name is told from the others by its text, and without a text its
        // line says nothing.
        let is_item = ITEMS.contains(&role) && node.name.is_empty();
        let text = if is_item { self.snippet(at) } else { String::new() };
        let is_context = LANDMARKS.contains(&role) && (!is_item || !text.is_empty() || !self.look.is_interactive);
        if is_context {
            self.emit(at, depth, &text);
        }
        for child in children {
            self.node(child, if is_context { depth + 1 } else { depth });
        }
    }

    fn emit(&mut self, at: usize, depth: usize, inline: &str) {
        let node = self.at(at);
        let index = node.element.as_ref().map(|element| self.elements.number(element));
        let line = Line { index, depth, role: node.role.clone(), name: node.name.clone(), text: self.describe(at, inline) };
        let length = line.whole().chars().count() + 1;
        // After the first line that does not fit there are no more, so nothing is missing in between.
        if self.out.left_out > 0 || self.out.lines.len() >= self.look.max_lines || self.chars + length > self.look.max_chars {
            self.out.left_out += 1;
            return;
        }
        self.chars += length;
        self.out.lines.push(line);
    }

    fn describe(&self, at: usize, inline: &str) -> String {
        let node = self.at(at);
        let role = &*node.role;
        let short = |text: &str| cut(&flat(text), self.look.max_text);
        let name = short(&node.name);
        let is_wrapper = node.is_ignored || WRAPPERS.contains(&role);
        let mut line = match role {
            TEXT => format!("text {name:?}"),
            _ if is_wrapper && self.is_clickable(at) => "clickable".to_owned(),
            _ => role.to_owned(),
        };
        // Writing to a String cannot fail.
        if role != TEXT && !name.is_empty() {
            let _ = write!(line, " {name:?}");
        }
        if !inline.is_empty() {
            let _ = write!(line, ": {}", short(inline));
        }
        let value = if self.look.shows_secrets { short(&node.value) } else { short(&mask_field_value(&node.value)) };
        if !value.is_empty() && value != name {
            let _ = write!(line, " value={value:?}");
        }
        let description = cut(&flat(&node.description), MAX_DESCRIPTION);
        if !description.is_empty() && description != name {
            let _ = write!(line, " desc={description:?}");
        }
        describe_properties(node, &mut line);
        if role == "link"
            && let Some(url) = node.property("url").and_then(Value::as_str).and_then(short_url)
        {
            let _ = write!(line, " → {url}");
        }
        if role == "Iframe" && node.children.is_empty() {
            line.push_str(" (frame content not shown)");
        }
        if self.look.shows_secrets { line } else { mask_secrets(&line).into_owned() }
    }
}

fn describe_properties(node: &Node, line: &mut String) {
    if let Some(level) = node.property("level") {
        let _ = write!(line, " level={level}");
    }
    match node.property("checked") {
        Some(checked) if checked == "false" => line.push_str(" unchecked"),
        Some(checked) if checked == "mixed" => line.push_str(" mixed"),
        Some(_) => line.push_str(" checked"),
        None => {}
    }
    if node.property("pressed").is_some_and(|pressed| pressed != "false") {
        line.push_str(" pressed");
    }
    if node.property("expanded").is_some() {
        line.push_str(if node.is("expanded") { " expanded" } else { " collapsed" });
    }
    for state in STATES.iter().filter(|state| node.is(state)) {
        let _ = write!(line, " {state}");
    }
    if let Some(popup) = node.property("hasPopup").and_then(Value::as_str).filter(|popup| *popup != "false") {
        let _ = write!(line, " haspopup={popup}");
    }
}

/// An element that a search has found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Match {
    /// Its number, unless it is not an element.
    pub index: Option<u32>,
    /// Its role.
    pub role: String,
    /// Its name.
    pub name: String,
    /// Its line in the state.
    pub line: String,
    /// The landmarks that it is in.
    pub path: Vec<String>,
}

/// The lines that match, without the texts that only repeat the match of their parent.
pub(crate) fn search(lines: &[Line], wanted: Option<&Pattern>, roles: Option<&[&str]>) -> Result<Vec<Match>, TooSlow> {
    let hits: HashSet<usize> = match wanted {
        Some(wanted) => wanted.which(lines.iter().map(|line| &*line.text))?.into_iter().collect(),
        None => (0..lines.len()).collect(),
    };
    let is_match = |at: usize| hits.contains(&at) && roles.is_none_or(|roles| roles.contains(&&*lines[at].role));
    let mut path: Vec<usize> = Vec::new();
    let mut matches = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        path.truncate(line.depth);
        if is_match(at) && !(line.role == TEXT && path.last().is_some_and(|&parent| is_match(parent))) {
            let landmarks: Vec<_> = path.iter().map(|&outer| &lines[outer]).filter(|outer| LANDMARKS.contains(&&*outer.role)).collect();
            let named = |outer: &&Line| match &*outer.name {
                "" => outer.role.clone(),
                name => format!("{} {:?}", outer.role, cut(&flat(name), MAX_PATH_NAME)),
            };
            matches.push(Match {
                index: line.index,
                role: line.role.clone(),
                name: line.name.clone(),
                line: line.text.clone(),
                path: landmarks[landmarks.len().saturating_sub(MAX_PATH)..].iter().map(named).collect(),
            });
        }
        path.push(at);
    }
    Ok(matches)
}

#[cfg(test)]
mod tests {
    use super::{Layout, Look, Position, render, search};
    use crate::{
        element::Elements,
        tree::{Element, Tree},
    };
    use cua_observe::Pattern;
    use serde_json::{Value, json};
    use std::sync::Arc;

    fn element(node: i64) -> Element {
        Element { frame: None, node }
    }

    fn node(id: i64, parent: i64, role: &str, name: &str, children: &[i64]) -> Value {
        let mut node = json!({
            "nodeId": id.to_string(), "role": { "type": "role", "value": role }, "name": { "type": "computedString", "value": name },
            "childIds": children.iter().map(ToString::to_string).collect::<Vec<_>>(), "backendDOMNodeId": id, "ignored": false,
        });
        if parent != 0 {
            node["parentId"] = parent.to_string().into();
        }
        if role == "button" {
            node["properties"] = json!([{ "name": "focusable", "value": { "type": "booleanOrUndefined", "value": true } }]);
        }
        node
    }

    fn tree(nodes: &[Value]) -> Tree {
        Tree::new(serde_json::from_value(json!({ "nodes": nodes })).unwrap())
    }

    /// A page with a dialog, a list of two cards, and a `<div>` without a role that can be clicked.
    fn page() -> Tree {
        tree(&[
            node(1, 0, "RootWebArea", "Shop", &[2, 5, 14]),
            node(2, 1, "dialog", "Cookies", &[3, 4]),
            node(3, 2, "StaticText", "We use cookies", &[30]),
            node(30, 3, "InlineTextBox", "We use cookies", &[]),
            node(4, 2, "button", "Accept", &[]),
            node(5, 1, "list", "", &[6, 10]),
            node(6, 5, "listitem", "", &[7, 8, 9]),
            node(7, 6, "StaticText", "Red shoes", &[]),
            node(8, 6, "StaticText", "   ", &[]),
            node(9, 6, "button", "Buy", &[]),
            node(10, 5, "listitem", "", &[11, 12]),
            node(11, 10, "StaticText", "Blue hat", &[]),
            node(12, 10, "button", "Buy", &[]),
            node(14, 1, "generic", "", &[15]),
            node(15, 14, "StaticText", "Open cart", &[]),
        ])
    }

    fn text(tree: &Tree, look: Look<'_>) -> String {
        render(tree, &mut Elements::default(), look).text()
    }

    #[test]
    fn the_whole_page() {
        assert_eq!(
            text(&page(), Look::default()),
            r#"[1] RootWebArea "Shop"
  [2] dialog "Cookies"
    [3] text "We use cookies"
    [4] button "Accept"
  [5] list
    [6] listitem
      [7] text "Red shoes"
      [8] button "Buy"
    [9] listitem
      [10] text "Blue hat"
      [11] button "Buy"
  [12] text "Open cart""#
        );
    }

    #[test]
    fn a_part_of_the_page_has_the_same_numbers() {
        let (tree, mut elements) = (page(), Elements::default());
        render(&tree, &mut elements, Look::default());
        let part = render(&tree, &mut elements, Look { root: tree.find(&element(10)), ..Look::default() });
        assert_eq!(part.text(), "[9] listitem\n  [10] text \"Blue hat\"\n  [11] button \"Buy\"");
        assert_eq!(elements.get(11), Some(&element(12)));
        assert!(tree.find(&element(999)).is_none() && tree.is_inside(11, 9) && !tree.is_inside(11, 1));
    }

    #[test]
    fn controls_are_shown_under_their_landmarks() {
        let layout = Layout { clickable: [element(14)].into(), ..Layout::default() };
        assert_eq!(
            text(&page(), Look { is_interactive: true, layout: Some(&layout), ..Look::default() }),
            r#"[1] dialog "Cookies"
  [2] button "Accept"
[3] listitem: Red shoes
  [4] button "Buy"
[5] listitem: Blue hat
  [6] button "Buy"
[7] clickable: Open cart"#
        );
    }

    #[test]
    fn only_what_is_on_screen_is_shown() {
        let mut layout = Layout::default();
        for (nodes, position) in
            [(&[2, 3, 4][..], Position::Above), (&[6, 7, 9], Position::Inside), (&[10, 11, 12, 14, 15], Position::Below)]
        {
            layout.positions.extend(nodes.iter().map(|&node| (element(node), position)));
        }
        let look = Look { is_viewport: true, layout: Some(&layout), ..Look::default() };
        let rendered = render(&page(), &mut Elements::default(), look);
        assert_eq!(
            rendered.text(),
            "[1] RootWebArea \"Shop\"\n  [2] list\n    [3] listitem\n      [4] text \"Red shoes\"\n      [5] button \"Buy\""
        );
        assert_eq!((rendered.above, rendered.below), (2, 2), "texts and wrappers do not count");
    }

    #[test]
    fn a_long_state_ends_without_gaps() {
        let all = render(&page(), &mut Elements::default(), Look::default());
        let some = render(&page(), &mut Elements::default(), Look { max_chars: 80, ..Look::default() });
        assert!(some.text().len() <= 80 && all.text().starts_with(&some.text()));
        assert_eq!(some.lines.len() + some.left_out, all.lines.len());
    }

    #[test]
    fn states_values_and_links() {
        let mut nodes = [
            node(1, 0, "RootWebArea", "", &[2, 3, 4]),
            node(2, 1, "checkbox", "Terms", &[]),
            node(3, 1, "textbox", "Key", &[]),
            node(4, 1, "link", "Issues (3)", &[5, 6]),
            node(5, 4, "StaticText", "Issues", &[]),
            node(6, 4, "StaticText", "( 3 )", &[]),
        ];
        let property = |name: &str, value: Value| json!({ "name": name, "value": { "type": "x", "value": value } });
        nodes[1]["properties"] =
            json!([property("checked", "false".into()), property("required", true.into()), property("invalid", "false".into())]);
        nodes[2]["value"] = json!({ "type": "string", "value": "f3A9".repeat(10) });
        nodes[3]["properties"] = json!([property("url", "https://example.com/issues".into())]);
        let tree = tree(&nodes);
        assert_eq!(
            text(&tree, Look::default()),
            r#"[1] RootWebArea
  [2] checkbox "Terms" unchecked required
  [3] textbox "Key" value="‹secret hidden: 40 characters; read it with locator.inputValue()›"
  [4] link "Issues (3)" → example.com/issues"#
        );
        assert!(text(&tree, Look { shows_secrets: true, ..Look::default() }).contains("f3A9f3A9"));
    }

    #[test]
    fn a_frame_is_shown_under_its_element() {
        let session: Arc<str> = "S1".into();
        let mut tree =
            tree(&[node(1, 0, "RootWebArea", "", &[5, 6]), node(5, 1, "Iframe", "Card", &[]), node(6, 1, "Iframe", "Empty", &[])]);
        let frame = [node(2, 0, "RootWebArea", "Inner", &[5]), node(5, 2, "button", "Pay", &[])];
        tree.attach(&element(5), serde_json::from_value(json!({ "nodes": frame })).unwrap(), Some(&session));
        let mut elements = Elements::default();
        assert_eq!(
            render(&tree, &mut elements, Look::default()).text(),
            "[1] RootWebArea\n  [2] Iframe \"Card\"\n    [3] button \"Pay\"\n  [4] Iframe \"Empty\" (frame content not shown)"
        );
        assert_eq!(elements.get(3), Some(&Element { frame: Some(session), node: 5 }));
    }

    #[test]
    fn a_search_names_the_landmarks_of_its_matches() {
        let lines = render(&page(), &mut Elements::default(), Look::default()).lines;
        let find = |wanted: &str, roles: Option<&[&str]>| search(&lines, Some(&Pattern::Text(wanted.to_owned())), roles).unwrap();
        let buttons = find("buy", None);
        assert_eq!(
            buttons.iter().map(|found| (found.index, found.path.join(">"))).collect::<Vec<_>>(),
            [(Some(8), "listitem".to_owned()), (Some(11), "listitem".to_owned())]
        );
        assert_eq!(find("accept", None)[0].path, ["dialog \"Cookies\""]);
        // The text in the dialog says the same as its name.
        assert_eq!(find("cookies", None).len(), 1);
        assert_eq!(search(&lines, None, Some(&["button"])).unwrap().len(), 3);
        assert_eq!(find("cookies", Some(&["button"])), []);
    }
}
