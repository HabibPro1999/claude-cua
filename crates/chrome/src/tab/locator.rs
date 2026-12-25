//! Finding elements: by their number in a state, by a point of a screenshot, or by steps such
//! as `getByRole("dialog").getByText("OK")`, which are looked up anew every time.

use super::{Evaluated, Group, Tab, observe::roles, state::Purpose};
use crate::{
    error::{ChromeError, Result},
    page::{self, Function},
    tree::{Element, Node, Tree},
};
use cua_observe::Pattern;
use futures_util::future::{join_all, try_join_all};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};
use tokio::time::{Instant, sleep};

/// How long an element may take to appear.
const PATIENCE: Duration = Duration::from_secs(5);
/// The same when that is what is waited for.
const LONG_PATIENCE: Duration = Duration::from_secs(10);
const MAX_ELEMENTS: usize = 500;
/// How many elements are asked for at a time.
const BATCH: usize = 50;
/// How many elements a message describes.
const DESCRIBED: usize = 5;

/// What an action is about.
#[derive(Clone, Debug, Deserialize)]
#[serde(
    untagged,
    expecting = "expected an element index from this tab's latest getAXState(), a locator, or [x, y] in the pixels of the latest screenshot"
)]
pub enum Target {
    /// The number of an element in a state.
    Index(u32),
    /// A point in the latest screenshot.
    Point([f64; 2]),
    /// Steps to an element.
    Locator(Locator),
}

/// Steps to elements of the page.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Locator {
    steps: Vec<Step>,
    /// The code that made it, for messages.
    name: String,
    timeout_ms: Option<u64>,
    /// Whether the element has to be visible, when that is not up to the action.
    visible: Option<bool>,
}

/// One step, from the elements before it to others.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "by", rename_all = "camelCase")]
pub enum Step {
    /// Elements that a CSS selector matches.
    Css {
        /// The selector.
        css: String,
    },
    /// Elements with a role in the accessibility tree.
    Role(Role),
    /// The smallest elements with a text.
    Text {
        /// The text.
        text: Pattern,
        /// Whether it is all of the text.
        #[serde(default)]
        exact: bool,
    },
    /// Form controls with a label.
    Label {
        /// The label.
        text: Pattern,
        /// Whether it is all of the label.
        #[serde(default)]
        exact: bool,
    },
    /// Fields with a placeholder.
    Placeholder {
        /// The placeholder.
        text: Pattern,
        /// Whether it is all of the placeholder.
        #[serde(default)]
        exact: bool,
    },
    /// Elements with this `data-testid`.
    TestId {
        /// The id.
        id: String,
    },
    /// One of the elements so far, counted from the end when it is negative.
    Nth {
        /// Its place, from 0.
        index: i64,
    },
    /// Those of the elements so far that have a text, or do not.
    #[serde(rename_all = "camelCase")]
    Filter {
        /// What is in the text.
        has_text: Option<Pattern>,
        /// What is not in the text.
        has_not_text: Option<Pattern>,
    },
}

/// Elements with a role, and more about them.
#[derive(Clone, Debug, Deserialize)]
pub struct Role {
    #[serde(rename = "role")]
    kind: String,
    name: Option<Pattern>,
    #[serde(default)]
    exact: bool,
    checked: Option<bool>,
    level: Option<u32>,
    expanded: Option<bool>,
    disabled: Option<bool>,
}

impl Role {
    fn fits(&self, node: &Node) -> bool {
        !node.is_ignored
            && node.element.is_some()
            && roles(&self.kind).contains(&&*node.role)
            && self.checked.is_none_or(|checked| node.is("checked") == checked)
            && self.expanded.is_none_or(|expanded| node.is("expanded") == expanded)
            && self.disabled.is_none_or(|disabled| node.is("disabled") == disabled)
            && self.level.is_none_or(|level| node.property("level").and_then(Value::as_u64) == Some(level.into()))
    }

    /// The nodes of a page with this role.
    fn find(&self, tree: &Tree) -> Result<Vec<usize>> {
        let nodes: Vec<usize> = (0..tree.nodes.len()).filter(|&node| self.fits(&tree.nodes[node])).collect();
        let name = |&node: &usize| crate::text::flat(&tree.nodes[node].name);
        Ok(match &self.name {
            None => nodes,
            Some(Pattern::Text(wanted)) if self.exact => nodes.into_iter().filter(|node| name(node) == *wanted).collect(),
            Some(wanted) => wanted.which(nodes.iter().map(name))?.into_iter().map(|at| nodes[at]).collect(),
        })
    }
}

/// Where an element is, in CSS pixels.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Rectangle {
    /// The left edge.
    pub x: f64,
    /// The upper edge.
    pub y: f64,
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

/// What an element is like.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_excessive_bools, reason = "each one is an answer of the page")]
pub struct Info {
    /// Whether it has a size and is not hidden.
    pub visible: bool,
    /// Whether it can be used.
    pub enabled: bool,
    /// Whether it is checked.
    pub checked: bool,
    /// The value of a form field.
    pub value: Option<Value>,
    /// The text that is shown.
    pub text: String,
    #[serde(rename = "box")]
    pub(super) rectangle: Rectangle,
    pub(super) is_file_input: bool,
}

/// What to wait for.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Presence {
    /// The first element is visible.
    #[default]
    Visible,
    /// It is not, or there is none.
    Hidden,
    /// There is an element.
    Attached,
    /// There is none.
    Detached,
}

impl Step {
    /// The function of the page that takes this step, with its arguments.
    fn query(&self) -> Option<(Function, Vec<Value>)> {
        let of_text = |text: &Pattern, exact: bool| text.for_page(exact).map(|part| Value::from(part.into_owned())).to_vec();
        let of_attribute = |name: &str, wanted: Vec<Value>| [vec![name.into()], wanted].concat();
        Some(match self {
            Self::Css { css } => (page::QUERY_CSS, vec![css.as_str().into()]),
            Self::Text { text, exact } => (page::FIND_TEXT, of_text(text, *exact)),
            Self::Label { text, exact } => (page::FIND_LABEL, of_text(text, *exact)),
            Self::Placeholder { text, exact } => (page::QUERY_ATTRIBUTE, of_attribute("placeholder", of_text(text, *exact))),
            Self::TestId { id } => {
                (page::QUERY_ATTRIBUTE, of_attribute("data-testid", vec![id.as_str().into(), "exact".into(), "".into()]))
            }
            Self::Role(_) | Self::Nth { .. } | Self::Filter { .. } => return None,
        })
    }
}

/// The element at a place, counted from the end when it is negative.
fn nth(mut elements: Vec<Element>, index: i64) -> Vec<Element> {
    let at = usize::try_from(index.unsigned_abs()).ok();
    let at = if index < 0 { at.and_then(|back| elements.len().checked_sub(back)) } else { at };
    at.filter(|&at| at < elements.len()).map(|at| elements.swap_remove(at)).into_iter().collect()
}

impl Tab {
    /// The element of an action. It is waited for until it is there and visible.
    pub(super) async fn element(&self, target: &Target) -> Result<Element> {
        self.element_for(target, Purpose::Act, true).await
    }

    /// The element of something that only looks.
    pub(super) async fn element_to_read(&self, target: &Target, needs_visible: bool) -> Result<Element> {
        self.element_for(target, Purpose::Read, needs_visible).await
    }

    async fn element_for(&self, target: &Target, purpose: Purpose, needs_visible: bool) -> Result<Element> {
        self.ready().await?;
        match target {
            &Target::Index(index) => self.read(|state| state.element(index)).ok_or(ChromeError::NoElement { index, tab: self.id }),
            Target::Point(_) => Err(ChromeError::NotAPoint),
            Target::Locator(locator) => self.one(locator, purpose, locator.visible.unwrap_or(needs_visible)).await,
        }
    }

    /// Exactly one element, as soon as it is there.
    async fn one(&self, locator: &Locator, purpose: Purpose, needs_visible: bool) -> Result<Element> {
        let limit = locator.timeout_ms.map_or(PATIENCE, Duration::from_millis);
        let deadline = Instant::now() + limit;
        let mut may_skip = purpose == Purpose::Act && self.has_only_filled().await;
        let mut pause = Duration::from_millis(50);
        loop {
            if !std::mem::take(&mut may_skip) {
                self.settle(purpose).await;
            }
            let problem = match self.all(&locator.steps).await {
                Ok(found) if found.len() > 1 => {
                    let elements = join_all(found.iter().take(DESCRIBED).map(|element| self.describe(element))).await.join(", ");
                    let more = if found.len() > DESCRIBED { ", …" } else { "" };
                    return Err(ChromeError::Ambiguous { locator: locator.name.clone(), count: found.len(), elements: elements + more });
                }
                Ok(mut found) => match found.pop() {
                    Some(element) if !needs_visible || self.info(&element).await?.visible => return Ok(element),
                    Some(_) => "matched an element that is not visible".to_owned(),
                    None => "matched no elements".to_owned(),
                },
                // The document has just made room for the next one.
                Err(error) if error.is_of_navigation() => error.to_string(),
                Err(error) => return Err(error),
            };
            if Instant::now() >= deadline {
                return Err(ChromeError::NotFound { locator: locator.name.clone(), problem, limit });
            }
            sleep(pause).await;
            pause = (pause * 2).min(Duration::from_millis(400));
        }
    }

    /// All elements that the steps lead to now.
    async fn all(&self, steps: &[Step]) -> Result<Vec<Element>> {
        self.ready().await?;
        self.no_dialog()?;
        let Some((first, rest)) = steps.split_first() else { return Ok(Vec::new()) };
        let mut elements = self.step(first, None).await?;
        for step in rest {
            elements = match step {
                Step::Nth { index } => nth(elements, *index),
                Step::Filter { has_text, has_not_text } => {
                    let elements = self.filter(elements, has_text.as_ref(), true).await?;
                    self.filter(elements, has_not_text.as_ref(), false).await?
                }
                step => {
                    let mut known = HashSet::new();
                    let mut next = Vec::new();
                    for scope in &elements {
                        next.extend(self.step(step, Some(scope)).await?.into_iter().filter(|element| known.insert(element.clone())));
                    }
                    next
                }
            };
        }
        Ok(elements)
    }

    async fn filter(&self, elements: Vec<Element>, wanted: Option<&Pattern>, has_it: bool) -> Result<Vec<Element>> {
        let Some(wanted) = wanted else { return Ok(elements) };
        let mut arguments = wanted.for_page(false).map(Value::from).to_vec();
        arguments.push(has_it.into());
        let keeps = try_join_all(elements.iter().map(|element| self.call::<bool>(element, page::FILTER_TEXT, &arguments))).await?;
        Ok(elements.into_iter().zip(keeps).filter(|(_, is_kept)| *is_kept).map(|(element, _)| element).collect())
    }

    async fn step(&self, step: &Step, scope: Option<&Element>) -> Result<Vec<Element>> {
        if let Step::Role(role) = step {
            return self.with_role(role, scope).await;
        }
        let Some((function, arguments)) = step.query() else { return Ok(Vec::new()) };
        // The functions reach shadow roots and the frames that the page may read. A frame of
        // another site is asked by itself: each one for a query on the whole page, and the one
        // in the scope when that is the element that holds it.
        let Some(scope) = scope else {
            let frames = self.foreign_frames().await;
            let in_frames = join_all(frames.iter().map(|frame| self.query(Some(&frame.session), None, function, &arguments)));
            let (page, frames) = tokio::join!(self.query(None, None, function, &arguments), in_frames);
            return Ok([page?, frames.into_iter().flatten().flatten().collect()].concat());
        };
        match self.frame_in(scope).await {
            Some(frame) => self.query(Some(&frame), None, function, &arguments).await,
            None => self.query(scope.frame.as_ref(), Some(scope), function, &arguments).await,
        }
    }

    /// Elements that a function finds in one document, or in an element of it.
    async fn query(
        &self,
        frame: Option<&std::sync::Arc<str>>,
        scope: Option<&Element>,
        function: Function,
        arguments: &[Value],
    ) -> Result<Vec<Element>> {
        #[derive(Deserialize)]
        struct Properties {
            result: Vec<Property>,
        }
        #[derive(Deserialize)]
        struct Property {
            name: String,
            value: Option<super::RemoteObject>,
        }
        #[derive(Deserialize)]
        struct Described {
            node: Id,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Id {
            backend_node_id: i64,
        }
        let session = frame.map(|frame| &**frame);
        let group = Group::new(self, frame.cloned());
        let start = if let Some(scope) = scope {
            Some(self.resolve(scope, &group).await?)
        } else {
            let document = json!({ "expression": "document", "objectGroup": group.name });
            self.cdp_in::<Evaluated>(session, "Runtime.evaluate", document).await?.object()?.object_id
        };
        let arguments: Vec<_> = arguments.iter().map(|value| json!({ "value": value })).collect();
        let call = json!({
            "functionDeclaration": function.declaration(), "objectId": start, "arguments": arguments, "objectGroup": group.name,
        });
        let list = self.cdp_in::<Evaluated>(session, "Runtime.callFunctionOn", call).await?.object()?.object_id;
        let Some(list) = list else { return Ok(Vec::new()) };
        let list = json!({ "objectId": list, "ownProperties": true });
        let Properties { result } = self.cdp_in(session, "Runtime.getProperties", list).await?;
        let objects = result.into_iter().filter(|property| property.name.parse::<u32>().is_ok());
        let objects: Vec<String> = objects.filter_map(|property| property.value?.object_id).take(MAX_ELEMENTS).collect();
        let mut elements = Vec::with_capacity(objects.len());
        for batch in objects.chunks(BATCH) {
            let nodes = batch.iter().map(|object| self.cdp_in::<Described>(session, "DOM.describeNode", json!({ "objectId": object })));
            let nodes = try_join_all(nodes).await?.into_iter();
            elements.extend(nodes.map(|described| Element { frame: frame.cloned(), node: described.node.backend_node_id }));
        }
        Ok(elements)
    }

    /// Roles are looked up in the whole tree: `Accessibility.queryAXTree` waits for a frame to
    /// be drawn, which never happens in a tab in the background.
    async fn with_role(&self, role: &Role, scope: Option<&Element>) -> Result<Vec<Element>> {
        let tree = self.tree().await?;
        let nodes = role.find(&tree)?;
        let element = |node: usize| tree.nodes[node].element.clone();
        let Some(scope) = scope else { return Ok(nodes.into_iter().filter_map(element).collect()) };
        if let Some(outer) = tree.find(scope) {
            return Ok(nodes.into_iter().filter(|&node| tree.is_inside(node, outer)).filter_map(element).collect());
        }
        // An element that is not in the tree can still have others in it that are.
        let same_document = nodes.into_iter().filter_map(element).filter(|element| element.frame == scope.frame);
        let inside = same_document.map(async |element| {
            let is_inside = self.contains(scope, &element).await?;
            Ok::<_, ChromeError>(is_inside.then_some(element))
        });
        Ok(try_join_all(inside).await?.into_iter().flatten().collect())
    }

    async fn contains(&self, outer: &Element, inner: &Element) -> Result<bool> {
        let group = Group::new(self, outer.frame.clone());
        let (outer_object, inner_object) = tokio::try_join!(self.resolve(outer, &group), self.resolve(inner, &group))?;
        let call = json!({
            "functionDeclaration": page::CONTAINS.declaration(), "objectId": outer_object, "arguments": [{ "objectId": inner_object }],
            "returnByValue": true, "objectGroup": group.name,
        });
        self.cdp_in::<Evaluated>(outer.frame.as_deref(), "Runtime.callFunctionOn", call).await?.answer()
    }

    pub(super) async fn info(&self, element: &Element) -> Result<Info> {
        self.call(element, page::ELEMENT_INFO, &[(); 0]).await
    }

    /// An element in a few words.
    pub(super) async fn describe(&self, element: &Element) -> String {
        self.call(element, page::DESCRIBE, &[(); 0]).await.unwrap_or_else(|_| "<detached>".to_owned())
    }

    /// The number of elements that a locator matches now.
    ///
    /// # Errors
    /// When the tab cannot be reached, or a selector is wrong.
    pub async fn count(&self, locator: &Locator) -> Result<usize> {
        let Some((last, before)) = locator.steps.split_last() else { return Ok(0) };
        let Some((function, arguments)) = last.query() else { return Ok(self.all(&locator.steps).await?.len()) };
        // The page counts them itself: no element is sent, and there can be any number.
        self.ready().await?;
        let declaration = function.count();
        if before.is_empty() {
            let arguments = serde_json::to_string(&arguments).map_err(ChromeError::Request)?;
            let count = format!("({declaration}).apply(document, {arguments})");
            let frames = self.foreign_frames().await;
            let in_frames = join_all(frames.iter().map(|frame| self.evaluate_in::<usize>(Some(&frame.session), &count)));
            let (page, frames) = tokio::join!(self.evaluate::<usize>(&count), in_frames);
            return Ok(page? + frames.into_iter().flatten().sum::<usize>());
        }
        let scopes = self.all(before).await?;
        let counts = scopes.iter().map(async |scope| self.call_function(scope, &declaration, &arguments).await?.answer::<usize>());
        Ok(try_join_all(counts).await?.into_iter().sum())
    }

    /// The elements that a locator matches now, in a few words each.
    ///
    /// # Errors
    /// When the tab cannot be reached, or a selector is wrong.
    pub async fn describe_all(&self, locator: &Locator) -> Result<Vec<String>> {
        let elements = self.all(&locator.steps).await?;
        Ok(join_all(elements.iter().map(|element| self.describe(element))).await)
    }

    /// The number that states give to an element.
    ///
    /// # Errors
    /// When there is no such element.
    pub async fn index_of(&self, target: &Target) -> Result<u32> {
        let element = self.element(target).await?;
        Ok(self.update(|state| state.elements.number(&element)))
    }

    /// What an element is like, whether it is visible or not.
    ///
    /// # Errors
    /// When there is no such element.
    pub async fn inspect(&self, target: &Target) -> Result<Info> {
        self.info(&self.element_to_read(target, false).await?).await
    }

    /// Whether the first element that a locator matches is there and visible now.
    ///
    /// # Errors
    /// When the tab cannot be reached, or a selector is wrong.
    pub async fn is_visible(&self, locator: &Locator) -> Result<bool> {
        match self.all(&locator.steps).await?.first() {
            Some(element) => Ok(self.info(element).await?.visible),
            None => Ok(false),
        }
    }

    /// All text in an element, also what is not shown.
    ///
    /// # Errors
    /// When there is no such element.
    pub async fn text_content(&self, target: &Target) -> Result<Option<String>> {
        self.call(&self.element_to_read(target, false).await?, page::TEXT_CONTENT, &[(); 0]).await
    }

    /// An attribute of an element.
    ///
    /// # Errors
    /// When there is no such element.
    pub async fn attribute(&self, target: &Target, name: &str) -> Result<Option<String>> {
        self.call(&self.element_to_read(target, false).await?, page::ATTRIBUTE, &[name]).await
    }

    /// Where an element is in the viewport.
    ///
    /// # Errors
    /// When there is no such element.
    pub async fn bounding_box(&self, target: &Target) -> Result<Rectangle> {
        self.rectangle(&self.element_to_read(target, false).await?).await
    }

    pub(super) async fn rectangle(&self, element: &Element) -> Result<Rectangle> {
        // The boxes of Chrome are right for an element in a frame, too.
        match self.quads(element).await {
            Ok(quads) if !quads.is_empty() => Ok(around(&quads)),
            _ => Ok(self.info(element).await?.rectangle),
        }
    }

    /// Wait until an element is there, or is not.
    ///
    /// # Errors
    /// When that does not happen in time.
    pub async fn wait_for(&self, locator: &Locator, wanted: Presence) -> Result<()> {
        let check = || async {
            self.settle(Purpose::Read).await;
            let found = self.all(&locator.steps).await?;
            let is_visible = match found.first() {
                Some(element) => self.info(element).await.is_ok_and(|info| info.visible),
                None => false,
            };
            let is_so = match wanted {
                Presence::Visible => is_visible,
                Presence::Hidden => !is_visible,
                Presence::Attached => !found.is_empty(),
                Presence::Detached => found.is_empty(),
            };
            Ok(is_so.then_some(()))
        };
        let limit = locator.timeout_ms.map_or(LONG_PATIENCE, Duration::from_millis);
        let what = || format!("{} did not become {}", locator.name, format!("{wanted:?}").to_lowercase());
        self.poll(check, limit, Duration::from_millis(150), what).await
    }
}

/// The smallest rectangle around the corners of all boxes.
fn around(quads: &[[f64; 8]]) -> Rectangle {
    let edges = |axis: usize| {
        let values = quads.iter().flat_map(|quad| quad.iter().skip(axis).step_by(2)).copied();
        values.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| (low.min(value), high.max(value)))
    };
    let ((left, right), (top, bottom)) = (edges(0), edges(1));
    Rectangle { x: left, y: top, width: right - left, height: bottom - top }
}

#[cfg(test)]
mod tests {
    use super::{Step, Target, around, nth};
    use crate::tree::Element;
    use serde_json::json;

    #[test]
    fn targets_are_read_from_json() {
        assert!(matches!(serde_json::from_value(json!(12)).unwrap(), Target::Index(12)));
        assert!(matches!(serde_json::from_value(json!([1, 2.5])).unwrap(), Target::Point([_, 2.5])));
        let steps = json!([
            { "by": "role", "role": "button", "name": { "regex": "^Sa", "flags": "" } },
            { "by": "filter", "hasText": "x" },
            { "by": "nth", "index": -1 },
        ]);
        let locator = json!({ "steps": steps, "name": "tab", "timeoutMs": 5 });
        let Target::Locator(locator) = serde_json::from_value(locator).unwrap() else { panic!("no locator") };
        assert!(matches!(&locator.steps[1], Step::Filter { has_text: Some(_), has_not_text: None }));
        assert!(serde_json::from_value::<Target>(json!("Save")).unwrap_err().to_string().starts_with("expected an element index"));
    }

    #[test]
    fn places_are_counted_from_both_ends() {
        let elements: Vec<_> = (1..=3).map(|node| Element { frame: None, node }).collect();
        let at = |index| nth(elements.clone(), index).first().map(|element| element.node);
        assert_eq!([at(0), at(2), at(3), at(-1), at(-3), at(-4)], [Some(1), Some(3), None, Some(3), Some(1), None]);
    }

    #[test]
    fn a_rectangle_around_two_lines_of_a_link() {
        let line = |x: f64, y: f64| [x, y, x + 10.0, y, x + 10.0, y + 5.0, x, y + 5.0];
        let all = around(&[line(100.0, 0.0), line(0.0, 5.0)]);
        assert_eq!([all.x, all.y, all.width, all.height], [0.0, 0.0, 110.0, 10.0]);
    }
}
