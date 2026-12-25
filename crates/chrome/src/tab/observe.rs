//! The state of a page, and searching in it.

use super::{
    Tab, Target,
    state::{Purpose, Read},
};
use crate::{
    error::{ChromeError, Result},
    page,
    render::{Layout, Look, Match, Position, render, search},
    tree::{Element, Nodes, Tree},
};
use cua_observe::Pattern;
use futures_util::future::join_all;
use serde::Deserialize;
use serde_json::json;
use std::{fmt::Write as _, sync::Arc, time::Duration};
use tokio::time::Instant;

/// One state stays well below what Claude Code takes from a tool (about 25,000 tokens).
const MAX_STATE: usize = 32_000;
/// A few changes, such as a value that a script sets, leave no trace that the page can report.
const FRESH: Duration = Duration::from_secs(3);
/// The same with frames, whose changes the page does not report.
const FRESH_WITH_FRAMES: Duration = Duration::from_secs(1);
/// A page with more frames has mostly advertisements in them.
const MAX_FRAMES: usize = 30;
const MAX_MATCHES: usize = 25;

/// How to show a page.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct View {
    /// Only this element and what is in it.
    root: Option<Target>,
    /// Only what is on screen.
    viewport: bool,
    /// Only what can be operated.
    interactive: bool,
    secrets: bool,
    max_chars: Option<usize>,
    max_nodes: Option<usize>,
    text_limit: Option<usize>,
}

impl View {
    /// Whether it leaves something out, so that a change cannot be relative to it.
    #[must_use]
    pub fn is_narrow(&self) -> bool {
        self.root.is_some() || self.viewport || self.interactive
    }
}

/// What to look for on a page.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Search {
    text: Option<Pattern>,
    role: Option<String>,
    root: Option<Target>,
    limit: Option<usize>,
    #[serde(default)]
    secrets: bool,
}

/// The elements that match.
#[derive(Debug)]
pub struct Found {
    /// The first of them.
    pub matches: Vec<Match>,
    total: usize,
    what: String,
}

impl Found {
    /// The result as the model reads it.
    #[must_use]
    pub fn render(&self, tab: &Tab) -> String {
        let Self { matches, total, what } = self;
        let tab = tab.id();
        if *total == 0 {
            return format!("No element matches {what} in tab {tab}. Try another word, tab.getText(), or a screenshot.");
        }
        let plural = if *total == 1 { "match" } else { "matches" };
        let mut out = format!("{total} {plural} for {what} in tab {tab}");
        // Writing to a String cannot fail.
        if *total > matches.len() {
            let _ = write!(out, " (first {} shown; narrow the text or pass {{ role }} or {{ limit }})", matches.len());
        }
        out.push(':');
        for Match { index, line, path, .. } in matches {
            out.push('\n');
            if let Some(index) = index {
                let _ = write!(out, "[{index}] ");
            }
            out.push_str(line);
            if !path.is_empty() {
                let _ = write!(out, "   (in {})", path.join(" > "));
            }
        }
        out
    }
}

/// The names that Chrome gives to a role of ARIA.
pub(super) fn roles(role: &str) -> Vec<&str> {
    match role {
        "img" | "image" => vec!["image", "img"],
        "option" => vec!["option", "MenuListOption", "ListBoxOption"],
        "textbox" => vec!["textbox", "searchbox", "TextField"],
        "text" => vec!["StaticText"],
        role => vec![role],
    }
}

/// An answer to `Page.getLayoutMetrics`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Metrics {
    #[serde(rename = "cssVisualViewport")]
    pub viewport: Viewport,
    #[serde(rename = "cssContentSize")]
    pub content: Size,
}

/// The part of the page that is on screen, in CSS pixels.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Viewport {
    pub page_x: f64,
    pub page_y: f64,
    pub client_width: f64,
    pub client_height: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub(super) struct Size {
    pub width: f64,
    pub height: f64,
}

/// An answer to `DOMSnapshot.captureSnapshot` with the style "cursor".
#[derive(Debug, Deserialize)]
struct Snapshot {
    documents: Vec<Document>,
    strings: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    content_width: Option<f64>,
    nodes: DocumentNodes,
    layout: Boxes,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DocumentNodes {
    parent_index: Vec<i64>,
    node_type: Vec<i64>,
    backend_node_id: Vec<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Boxes {
    node_index: Vec<usize>,
    bounds: Vec<Vec<f64>>,
    styles: Vec<Vec<i64>>,
}

impl Document {
    /// The elements at which a pointer cursor starts. What is in them only inherits it.
    fn clickable(&self, pointer: Option<i64>) -> impl Iterator<Item = Element> {
        const ELEMENT: i64 = 1;
        let mut has_pointer = vec![false; self.nodes.backend_node_id.len()];
        for (&node, style) in self.layout.node_index.iter().zip(&self.layout.styles) {
            if let Some(flag) = has_pointer.get_mut(node) {
                *flag = pointer.is_some() && style.first().copied() == pointer;
            }
        }
        let inherits = |node: usize| {
            let parent = self.nodes.parent_index.get(node).and_then(|&parent| usize::try_from(parent).ok());
            parent.is_some_and(|parent| has_pointer[parent])
        };
        let starts = (0..has_pointer.len()).filter(|&node| has_pointer[node] && self.nodes.node_type[node] == ELEMENT && !inherits(node));
        starts.map(|node| Element { frame: None, node: self.nodes.backend_node_id[node] }).collect::<Vec<_>>().into_iter()
    }
}

impl Snapshot {
    fn layout(&self, metrics: &Metrics) -> Layout {
        let pointer = self.strings.iter().position(|style| style == "pointer").and_then(|at| i64::try_from(at).ok());
        let mut layout = Layout::default();
        for document in &self.documents {
            layout.clickable.extend(document.clickable(pointer));
        }
        // The boxes in a frame are relative to the frame, so what is in it is where it is.
        let Some(page) = self.documents.first() else { return layout };
        let scale = page.content_width.filter(|_| metrics.content.width > 0.0).map_or(1.0, |width| width / metrics.content.width);
        let scale = if scale > 0.0 { scale } else { 1.0 };
        for (&node, bounds) in page.layout.node_index.iter().zip(&page.layout.bounds) {
            if let (Some(&node), &[x, y, width, height]) = (page.nodes.backend_node_id.get(node), &**bounds) {
                let position = metrics.viewport.position([x / scale, y / scale], [width / scale, height / scale]);
                layout.positions.insert(Element { frame: None, node }, position);
            }
        }
        layout
    }
}

impl Viewport {
    /// Where a box in the page is.
    fn position(&self, [x, y]: [f64; 2], [width, height]: [f64; 2]) -> Position {
        if width <= 0.0 || height <= 0.0 {
            Position::Elsewhere
        } else if y >= self.page_y + self.client_height {
            Position::Below
        } else if y + height <= self.page_y {
            Position::Above
        } else if x >= self.page_x + self.client_width || x + width <= self.page_x {
            Position::Elsewhere
        } else {
            Position::Inside
        }
    }
}

/// A state of the page as text.
#[derive(Debug)]
pub struct Observation {
    /// All of it, with the header.
    pub text: String,
    /// The number of the document, so that a change is never relative to another one.
    pub document: u64,
}

impl Tab {
    /// The accessibility tree. It is read again when the page has changed since the last time.
    pub(super) async fn tree(&self) -> Result<Arc<Tree>> {
        // Without a stamp nothing is known about changes. It is taken before the tree is read,
        // so a change in that time makes the next one read again.
        let stamp = self.evaluate::<Option<String>>(page::CHANGE_STAMP).await.ok().flatten();
        let actions = self.read(|state| state.activity.count);
        let known = self.read(|state| {
            let read = state.read.as_ref()?;
            let is_same = stamp.as_ref() == Some(&read.stamp) && read.actions == actions && Instant::now() < read.expires;
            is_same.then(|| read.tree.clone())
        });
        if let Some(tree) = known {
            return Ok(tree);
        }
        let page = self.cdp::<Nodes>("Accessibility.getFullAXTree", json!({}));
        let (page, own, foreign) = tokio::join!(page, self.own_frames(), self.foreign_trees());
        let mut tree = Tree::new(page?);
        let fresh = if own.is_empty() && foreign.is_empty() { FRESH } else { FRESH_WITH_FRAMES };
        for (owner, nodes, session) in own.into_iter().chain(foreign) {
            tree.attach(&owner, nodes, session.as_ref());
        }
        let tree = Arc::new(tree);
        let read = stamp.map(|stamp| Read { tree: tree.clone(), stamp, actions, expires: Instant::now() + fresh });
        self.update(|state| state.read = read);
        Ok(tree)
    }

    /// The trees of the frames that run in the process of the page, outer ones first.
    async fn own_frames(&self) -> Vec<(Element, Nodes, Option<Arc<str>>)> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Frames {
            frame_tree: Branch,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Branch {
            frame: Named,
            #[serde(default)]
            child_frames: Vec<Branch>,
        }
        #[derive(Deserialize)]
        struct Named {
            id: String,
        }
        fn collect(branch: Branch, ids: &mut Vec<String>) {
            for child in branch.child_frames {
                ids.push(child.frame.id.clone());
                collect(child, ids);
            }
        }
        let Ok(Frames { frame_tree }) = self.cdp("Page.getFrameTree", json!({})).await else { return Vec::new() };
        let mut ids = Vec::new();
        collect(frame_tree, &mut ids);
        ids.truncate(MAX_FRAMES);
        let trees = ids.into_iter().map(async |id| {
            let nodes = self.cdp("Accessibility.getFullAXTree", json!({ "frameId": id }));
            let (owner, nodes) = tokio::try_join!(self.owner_of(&id), nodes).ok()?;
            Some((owner, nodes, None))
        });
        join_all(trees).await.into_iter().flatten().collect()
    }

    async fn foreign_trees(&self) -> Vec<(Element, Nodes, Option<Arc<str>>)> {
        let frames = self.foreign_frames().await.into_iter().map(async |frame| {
            let nodes = self.cdp_in(Some(&frame.session), "Accessibility.getFullAXTree", json!({})).await.ok()?;
            Some((frame.owner, nodes, Some(frame.session)))
        });
        join_all(frames).await.into_iter().flatten().collect()
    }

    pub(super) async fn metrics(&self) -> Result<Metrics> {
        self.cdp("Page.getLayoutMetrics", json!({})).await
    }

    async fn layout(&self) -> Result<Layout> {
        let metrics = self.metrics().await?;
        let snapshot: Snapshot = self.cdp("DOMSnapshot.captureSnapshot", json!({ "computedStyles": ["cursor"] })).await?;
        Ok(snapshot.layout(&metrics))
    }

    /// The first lines of a state: what tab it is, and what its dialogs said.
    async fn header(&self) -> String {
        let (reported, url, dialog) = self.read(|state| (state.answers.reported, state.url.clone(), state.dialog.clone()));
        let about = format!(
            "[document.title, location.href, document.visibilityState === 'hidden', (window.__claudeCuaDialogs?.log ?? []).filter(dialog => dialog.time > {reported})]"
        );
        let (title, url, is_hidden, answered) =
            self.evaluate::<(String, String, bool, Vec<super::Answered>)>(&about).await.unwrap_or((String::new(), url, false, Vec::new()));
        let mut out = format!("{self} {title:?} {url}");
        if is_hidden {
            out.push_str(" (background tab)");
        }
        // Writing to a String cannot fail.
        if let Some(profile) = &self.profile {
            let _ = write!(out, " [profile: {profile}]");
        }
        if let Some(last) = answered.iter().map(|dialog| dialog.time).max() {
            self.update(|state| state.answers.reported = last);
        }
        for super::Answered { kind, message, is_accepted, .. } in &answered {
            let answer = if *is_accepted { "accepted" } else { "dismissed" };
            let _ = write!(out, "\nDialog: {kind} {message:?} → {answer}");
            if !is_accepted {
                out.push_str(" (to accept, call tab.handleNextDialog({ accept: true }) and repeat the action)");
            }
        }
        if let Some(super::Dialog { kind, message, .. }) = dialog {
            let _ = write!(out, "\n⚠ JavaScript {kind} dialog is open: {message:?}. Use tab.acceptDialog() or tab.dismissDialog().");
        }
        out
    }

    /// The state of the page.
    ///
    /// # Errors
    /// When the tab cannot be reached, or the element to show is not on the page.
    pub async fn observe(&self, view: &View) -> Result<Observation> {
        self.ready().await?;
        self.settle(Purpose::Read).await;
        let root = match &view.root {
            Some(target) => Some(self.element_to_read(target, true).await?),
            None => None,
        };
        let layout = async { if view.viewport || view.interactive { self.layout().await.map(Some) } else { Ok(None) } };
        let (tree, layout) = tokio::try_join!(self.tree(), layout)?;
        let place = root.as_ref().map(|root| tree.find(root).ok_or(ChromeError::NotInTree)).transpose()?;
        let look = Look {
            root: place,
            is_interactive: view.interactive,
            is_viewport: view.viewport,
            layout: layout.as_ref(),
            max_lines: view.max_nodes.unwrap_or(Look::default().max_lines),
            max_chars: view.max_chars.unwrap_or(MAX_STATE),
            max_text: view.text_limit.unwrap_or(Look::default().max_text),
            shows_secrets: view.secrets,
        };
        let shown = self.update(|state| render(&tree, &mut state.elements, look));

        let mut lines = vec![self.header().await];
        if let Some(root) = &root {
            let element = self.describe(root).await;
            lines.push(format!("(only the subtree of {element})"));
        }
        if view.interactive {
            lines.push("(only elements you can operate, under their headings and landmarks; text is left out)".to_owned());
        }
        if !shown.lines.is_empty() {
            lines.push(shown.text());
        } else if view.is_narrow() {
            lines.push("(nothing to show in this view)".to_owned());
        }
        if view.viewport {
            lines.push(format!(
                "(only the viewport; not shown: {} above, {} below. Scroll, or search the whole page with tab.find(text).)",
                shown.above, shown.below
            ));
        }
        if shown.left_out > 0 {
            lines.push(format!(
                "… {} more lines not shown. Narrow the view with getAXState({{ viewport: true }}), {{ interactive: true }} or {{ root: locator }}, search with tab.find(text), or raise {{ maxChars, maxNodes }}.",
                shown.left_out
            ));
        }
        Ok(Observation { text: lines.join("\n"), document: self.read(|state| state.documents) })
    }

    /// Search the whole page, or an element of it.
    ///
    /// # Errors
    /// When the tab cannot be reached, or nothing says what to look for.
    pub async fn find(&self, wanted: &Search) -> Result<Found> {
        let what = match (&wanted.text, &wanted.role) {
            (Some(text), Some(role)) => format!("{text} {{ role: {role:?} }}"),
            (Some(text), None) => text.to_string(),
            (None, Some(role)) => format!("{{ role: {role:?} }}"),
            (None, None) => return Err(ChromeError::NothingToFind),
        };
        self.ready().await?;
        self.settle(Purpose::Read).await;
        let root = match &wanted.root {
            Some(target) => Some(self.element_to_read(target, true).await?),
            None => None,
        };
        let tree = self.tree().await?;
        let root = root.map(|root| tree.find(&root).ok_or(ChromeError::NotInTree)).transpose()?;
        let look = Look { root, max_lines: usize::MAX, max_text: 200, shows_secrets: wanted.secrets, ..Look::default() };
        let lines = self.update(|state| render(&tree, &mut state.elements, look)).lines;
        let roles = wanted.role.as_deref().map(roles);
        let mut matches = search(&lines, wanted.text.as_ref(), roles.as_deref())?;
        let total = matches.len();
        matches.truncate(wanted.limit.unwrap_or(MAX_MATCHES));
        Ok(Found { matches, total, what })
    }
}

#[cfg(test)]
mod tests {
    use super::{Metrics, Snapshot};
    use crate::{render::Position, tree::Element};
    use serde_json::json;

    #[test]
    fn a_snapshot_says_where_elements_are_and_what_can_be_clicked() {
        let snapshot: Snapshot = serde_json::from_value(json!({
            "strings": ["auto", "pointer"],
            "documents": [{
                "contentWidth": 2000,
                "nodes": { "backendNodeId": [1, 2, 3, 4], "parentIndex": [-1, 0, 1, 2], "nodeType": [9, 1, 1, 3] },
                "layout": {
                    "nodeIndex": [0, 1, 2, 3], "styles": [[0], [1], [1], [1]],
                    "bounds": [[0, 0, 2000, 4000], [0, 1300, 400, 200], [0, 100, 400, 40], [10, 110, 80, 0]],
                },
            }],
        }))
        .unwrap();
        let metrics: Metrics = serde_json::from_value(json!({
            "cssVisualViewport": { "pageX": 0, "pageY": 100, "clientWidth": 1000, "clientHeight": 500 },
            "cssContentSize": { "width": 1000, "height": 2000 },
        }))
        .unwrap();
        let layout = snapshot.layout(&metrics);
        let at = |node| layout.positions[&Element { frame: None, node }];
        // The snapshot has two pixels for one CSS pixel.
        assert_eq!([at(1), at(2), at(3), at(4)], [Position::Inside, Position::Below, Position::Above, Position::Elsewhere]);
        assert_eq!(layout.clickable.into_iter().map(|element| element.node).collect::<Vec<_>>(), [2]);
    }
}
