//! The accessibility tree of a page, with the trees of its frames in it.

use serde::Deserialize;
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};

/// An element of the page: its node in the process that the frame runs in.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Element {
    /// The session of a frame of another site, or nothing for the page itself.
    pub frame: Option<Arc<str>>,
    pub node: i64,
}

/// An answer to `Accessibility.getFullAXTree`.
#[derive(Debug, Deserialize)]
pub(crate) struct Nodes {
    nodes: Vec<AxNode>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AxNode {
    node_id: String,
    parent_id: Option<String>,
    #[serde(default)]
    child_ids: Vec<String>,
    #[serde(rename = "backendDOMNodeId")]
    backend_node: Option<i64>,
    #[serde(default)]
    ignored: bool,
    #[serde(default)]
    role: AxValue,
    #[serde(default)]
    name: AxValue,
    #[serde(default)]
    value: AxValue,
    #[serde(default)]
    description: AxValue,
    #[serde(default)]
    properties: Vec<AxProperty>,
}

#[derive(Debug, Default, Deserialize)]
struct AxValue {
    #[serde(default)]
    value: Value,
}

#[derive(Debug, Deserialize)]
struct AxProperty {
    name: String,
    value: AxValue,
}

impl AxValue {
    fn text(self) -> String {
        match self.value {
            Value::Null => String::new(),
            Value::String(text) => text,
            value => value.to_string(),
        }
    }
}

/// One node: an element, a text, or something that is only there for the layout.
#[derive(Debug)]
pub(crate) struct Node {
    pub element: Option<Element>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub role: String,
    pub name: String,
    pub value: String,
    pub description: String,
    /// Assistive technology does not get to see it.
    pub is_ignored: bool,
    /// The document of a frame, whose own line stands for it.
    pub is_frame_root: bool,
    properties: Vec<(String, Value)>,
}

impl Node {
    pub(crate) fn property(&self, name: &str) -> Option<&Value> {
        self.properties.iter().find(|(property, _)| property == name).map(|(_, value)| value)
    }

    /// Whether a property is true, which Chrome says in two ways.
    pub(crate) fn is(&self, name: &str) -> bool {
        self.property(name).is_some_and(|value| value == true || value == "true")
    }
}

/// The nodes of a page. The first one is the page.
#[derive(Debug, Default)]
pub(crate) struct Tree {
    pub nodes: Vec<Node>,
    by_element: HashMap<Element, usize>,
}

impl Tree {
    pub(crate) fn new(nodes: Nodes) -> Self {
        let mut tree = Self::default();
        tree.add(nodes, None);
        tree
    }

    pub(crate) fn find(&self, element: &Element) -> Option<usize> {
        self.by_element.get(element).copied()
    }

    /// Hang the tree of a frame under the element that holds it. That of a frame that is not
    /// shown is left out. `session` is that of a frame of another site.
    pub(crate) fn attach(&mut self, owner: &Element, nodes: Nodes, session: Option<&Arc<str>>) {
        let Some(owner) = self.find(owner).filter(|&owner| !self.nodes[owner].is_ignored) else { return };
        if let Some(root) = self.add(nodes, session) {
            self.nodes[owner].children = vec![root];
            self.nodes[root].parent = Some(owner);
            self.nodes[root].is_frame_root = true;
        }
    }

    /// Add the nodes of a document, and return the place of its root.
    fn add(&mut self, Nodes { mut nodes }: Nodes, session: Option<&Arc<str>>) -> Option<usize> {
        // The boxes of a text on its lines say nothing new, and are a third of all nodes.
        nodes.retain(|node| node.role.value != "InlineTextBox");
        let start = self.nodes.len();
        let places: HashMap<String, usize> = nodes.iter().enumerate().map(|(at, node)| (node.node_id.clone(), start + at)).collect();
        let mut root = None;
        for (place, node) in (start..).zip(nodes) {
            let element = node.backend_node.map(|node| Element { frame: session.cloned(), node });
            if let Some(element) = &element {
                self.by_element.insert(element.clone(), place);
            }
            if node.parent_id.is_none() {
                root.get_or_insert(place);
            }
            self.nodes.push(Node {
                element,
                parent: node.parent_id.and_then(|parent| places.get(&parent).copied()),
                children: node.child_ids.iter().filter_map(|child| places.get(child).copied()).collect(),
                role: node.role.text(),
                name: node.name.text(),
                value: node.value.text(),
                description: node.description.text(),
                is_ignored: node.ignored,
                is_frame_root: false,
                properties: node.properties.into_iter().map(|property| (property.name, property.value.value)).collect(),
            });
        }
        root
    }

    /// Whether a node is inside another one.
    pub(crate) fn is_inside(&self, node: usize, outer: usize) -> bool {
        std::iter::successors(self.nodes[node].parent, |&parent| self.nodes[parent].parent).any(|parent| parent == outer)
    }
}
