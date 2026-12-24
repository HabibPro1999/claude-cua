//! Reads a window's elements over the accessibility bus.
//!
//! Apps answer one question about one element at a time, and a browser window takes
//! thousands of questions. Many are therefore on their way at once.

use crate::element::{Element, Rect, States, Tree};
use futures_util::{StreamExt as _, stream::FuturesUnordered};
use std::time::Duration;
use zbus::{
    Connection, OwnedObjectPath, OwnedVariant,
    export::serde::Serialize,
    zvariant::{DynamicDeserialize, DynamicType},
};

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const ACTION: &str = "org.a11y.atspi.Action";
const COMPONENT: &str = "org.a11y.atspi.Component";
const TEXT: &str = "org.a11y.atspi.Text";
const VALUE: &str = "org.a11y.atspi.Value";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// Elements that are asked about at the same time. More does not make Chromium any faster.
const AT_ONCE: usize = 32;
/// An endless list stops here.
const MAX_ELEMENTS: usize = 20_000;
/// The text of an editor is cut here.
const MAX_TEXT: i32 = 500;
/// Coordinates relative to the window.
const IN_WINDOW: u32 = 1;

/// Why a window could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The desktop has no accessibility service, or it does not answer.
    #[error("the accessibility service cannot be reached: {0}")]
    Bus(#[from] zbus::Error),
    /// The app does not offer its windows for accessibility.
    #[error("the app with process id {0} has no accessibility tree")]
    NoApp(u32),
    /// The app has no window that the caller accepts.
    #[error("no window of the app matches; it has {0:?}")]
    NoWindow(Vec<String>),
    /// The app stopped answering.
    #[error("the app did not answer within {} ms", .0.as_millis())]
    Timeout(Duration),
}

/// An element as the bus names it: the app's connection and the path of the object.
type Address = (String, OwnedObjectPath);

/// A connection to the accessibility bus.
#[derive(Clone, Debug)]
pub struct Reader {
    bus: Connection,
}

impl Reader {
    /// Connect to the accessibility bus of the user's session.
    ///
    /// # Errors
    /// When the session has no accessibility service.
    pub async fn connect() -> Result<Self, ReadError> {
        let session = Connection::session().await?;
        let reply = session.call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &()).await?;
        let address: String = reply.body().deserialize()?;
        Ok(Self { bus: zbus::connection::Builder::address(address.as_str()).build().await? })
    }

    /// Read the first window of a process whose title `accepts` takes.
    ///
    /// # Errors
    /// When the app has no such window, or does not answer within `limit`.
    pub async fn read(&self, pid: u32, accepts: impl Fn(&str) -> bool, limit: Duration) -> Result<Tree, ReadError> {
        let read = async {
            let window = self.window(pid, accepts).await?;
            Ok(self.tree(window).await)
        };
        tokio::time::timeout(limit, read).await.map_err(|_| ReadError::Timeout(limit))?
    }

    async fn window(&self, pid: u32, accepts: impl Fn(&str) -> bool) -> Result<Address, ReadError> {
        let root = OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root")?;
        let registry = ("org.a11y.atspi.Registry".to_owned(), root);
        let apps: Vec<Address> = self.call(&registry, ACCESSIBLE, "GetChildren", &()).await?;
        let mut titles = Vec::new();
        let mut found = false;
        for app in apps {
            if self.pid(&app.0).await.ok() != Some(pid) {
                continue;
            }
            found = true;
            let windows: Vec<Address> = self.call(&app, ACCESSIBLE, "GetChildren", &()).await?;
            for window in windows {
                let title = self.name(&window).await;
                if accepts(&title) {
                    return Ok(window);
                }
                titles.push(title);
            }
        }
        Err(if found { ReadError::NoWindow(titles) } else { ReadError::NoApp(pid) })
    }

    async fn pid(&self, app: &str) -> zbus::Result<u32> {
        let bus = Some("org.freedesktop.DBus");
        let reply = self.bus.call_method(bus, "/org/freedesktop/DBus", bus, "GetConnectionUnixProcessID", &app).await?;
        reply.body().deserialize()
    }

    /// Everything below a window. An element that disappears while it is read is left empty.
    async fn tree(&self, window: Address) -> Tree {
        let mut arrived: Vec<Element> = vec![Element::default()];
        let mut waiting = vec![(0, window)];
        let mut asked = FuturesUnordered::new();
        loop {
            while asked.len() < AT_ONCE
                && let Some((slot, address)) = waiting.pop()
            {
                asked.push(async move { (slot, self.element(&address).await) });
            }
            let Some((slot, (element, children))) = asked.next().await else { break };
            let room = MAX_ELEMENTS.saturating_sub(arrived.len());
            let first = arrived.len();
            let parent = arrived[slot].parent;
            arrived[slot] = Element { parent, ..element };
            for (at, child) in children.into_iter().take(room).enumerate() {
                arrived.push(Element { parent: Some(slot), ..Element::default() });
                arrived[slot].children.push(first + at);
                waiting.push((first + at, child));
            }
        }
        in_reading_order(arrived)
    }

    async fn element(&self, address: &Address) -> (Element, Vec<Address>) {
        let (name, role, states, interfaces, children) = tokio::join!(
            self.name(address),
            self.call::<_, String>(address, ACCESSIBLE, "GetRoleName", &()),
            self.call::<_, Vec<u32>>(address, ACCESSIBLE, "GetState", &()),
            self.call::<_, Vec<String>>(address, ACCESSIBLE, "GetInterfaces", &()),
            self.call::<_, Vec<Address>>(address, ACCESSIBLE, "GetChildren", &()),
        );
        let role = role.unwrap_or_else(|_| "unknown".to_owned());
        let interfaces = interfaces.unwrap_or_default();
        let has = |interface: &str| interfaces.iter().any(|name| name == interface);
        let (frame, actions, value) = tokio::join!(
            async { if has(COMPONENT) { self.frame(address).await } else { None } },
            async { if has(ACTION) { self.actions(address).await } else { Vec::new() } },
            async {
                if has(VALUE) {
                    self.number(address).await
                } else if has(TEXT) && matches!(role.as_str(), "entry" | "text" | "combo box" | "terminal") {
                    self.text(address).await
                } else {
                    None
                }
            },
        );
        let value = value.filter(|value| !value.is_empty() && *value != name);
        let states = States::from_words(&states.unwrap_or_default());
        let element = Element { role, name, value, states, actions, frame, parent: None, children: Vec::new() };
        (element, children.unwrap_or_default())
    }

    async fn name(&self, address: &Address) -> String {
        let name = self.property(address, ACCESSIBLE, "Name").await;
        // U+FFFC stands for an embedded object.
        name.and_then(|name| String::try_from(name).ok()).unwrap_or_default().replace('\u{FFFC}', "").trim().to_owned()
    }

    async fn frame(&self, address: &Address) -> Option<Rect> {
        let extents = self.call::<_, ((i32, i32, i32, i32),)>(address, COMPONENT, "GetExtents", &IN_WINDOW).await;
        let ((x, y, width, height),) = extents.ok()?;
        Some(Rect { x: x.into(), y: y.into(), width: width.into(), height: height.into() })
    }

    async fn actions(&self, address: &Address) -> Vec<String> {
        let actions = self.call::<_, Vec<(String, String, String)>>(address, ACTION, "GetActions", &()).await;
        actions.unwrap_or_default().into_iter().map(|(name, ..)| name).filter(|name| !name.is_empty()).collect()
    }

    async fn number(&self, address: &Address) -> Option<String> {
        let value = self.property(address, VALUE, "CurrentValue").await?;
        f64::try_from(value).ok().map(|number| number.to_string())
    }

    async fn text(&self, address: &Address) -> Option<String> {
        self.call::<_, String>(address, TEXT, "GetText", &(0, MAX_TEXT)).await.ok().map(|text| text.trim().to_owned())
    }

    async fn property(&self, address: &Address, interface: &str, name: &str) -> Option<OwnedVariant> {
        self.call(address, PROPERTIES, "Get", &(interface, name)).await.ok()
    }

    async fn call<B, R>(&self, (app, path): &Address, interface: &str, method: &str, body: &B) -> zbus::Result<R>
    where
        B: Serialize + DynamicType + Sync,
        R: for<'d> DynamicDeserialize<'d>,
    {
        self.bus.call_method(Some(app.as_str()), path, Some(interface), method, body).await?.body().deserialize()
    }
}

/// Answers arrive in any order. Number the elements the way they are read: each one, then
/// everything in it.
fn in_reading_order(mut arrived: Vec<Element>) -> Tree {
    let mut order = Vec::with_capacity(arrived.len());
    let mut open = vec![0];
    while let Some(slot) = open.pop() {
        order.push(slot);
        open.extend(arrived[slot].children.iter().rev());
    }
    let mut index = vec![0; arrived.len()];
    for (at, &slot) in order.iter().enumerate() {
        index[slot] = at;
    }
    let elements = order.iter().map(|&slot| {
        let element = std::mem::take(&mut arrived[slot]);
        Element {
            parent: element.parent.map(|parent| index[parent]),
            children: element.children.iter().map(|&child| index[child]).collect(),
            ..element
        }
    });
    Tree::new(elements.collect())
}

#[cfg(test)]
mod tests {
    use super::in_reading_order;
    use crate::element::Element;

    #[test]
    fn elements_are_numbered_in_reading_order() {
        let element =
            |name: &str, parent, children: &[usize]| Element { name: name.into(), parent, children: children.into(), ..Element::default() };
        // The second child answered first.
        let arrived = vec![
            element("window", None, &[1, 2]),
            element("bar", Some(0), &[4]),
            element("page", Some(0), &[3]),
            element("link", Some(2), &[]),
            element("button", Some(1), &[]),
        ];
        let tree = in_reading_order(arrived);
        let names: Vec<_> = tree.elements().iter().map(|element| element.name.as_str()).collect();
        assert_eq!(names, ["window", "bar", "button", "page", "link"]);
        assert_eq!(tree.elements()[0].children, [1, 3]);
        assert_eq!(tree.elements()[4].parent, Some(3));
    }
}
