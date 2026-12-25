//! The elements of a window, and what can be told from them without asking the app again.

use crate::role::Role;
use serde::{Deserialize, Serialize};

/// A position in window pixels. It is written as `[x, y]`.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(from = "[f64; 2]")]
pub struct Point {
    /// Distance from the left edge.
    pub x: f64,
    /// Distance from the top edge.
    pub y: f64,
}

impl From<[f64; 2]> for Point {
    fn from([x, y]: [f64; 2]) -> Self {
        Self { x, y }
    }
}

/// A rectangle in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl Rect {
    fn intersection(self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        Self { x, y, width: right - x, height: bottom - y }
    }

    /// Whether a click near the middle of `outer` lands on this rectangle.
    fn fills(self, outer: Self) -> bool {
        let (x, y) = (outer.x + outer.width / 2.0, outer.y + outer.height / 2.0);
        let holds_middle = (self.x..=self.x + self.width).contains(&x) && (self.y..=self.y + self.height).contains(&y);
        holds_middle && self.width * self.height >= outer.width * outer.height / 2.0
    }

    fn divided_by(self, scale: f64) -> Self {
        Self { x: self.x / scale, y: self.y / scale, width: self.width / scale, height: self.height / scale }
    }
}

macro_rules! states {
    ($($(#[$doc:meta])* $name:ident = $bit:literal => $label:expr,)*) => {
        /// A state of an element that the model or this crate uses. The value is its AT-SPI bit.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum State { $($(#[$doc])* $name = $bit,)* }

        impl State {
            const ALL: &[Self] = &[$(Self::$name,)*];

            /// How the state is printed, or `None` when it is the normal case.
            const fn label(self) -> Option<&'static str> {
                match self { $(Self::$name => $label,)* }
            }
        }
    };
}

states! {
    /// Works on something and cannot be used yet.
    Busy = 3 => Some("busy"),
    /// A check box or radio button that is on.
    Checked = 4 => Some("checked"),
    /// Its content is folded away.
    Collapsed = 5 => Some("collapsed"),
    /// Takes text.
    Editable = 7 => None,
    /// Reacts to the user. Toolkits set this or [`State::Sensitive`].
    Enabled = 8 => None,
    /// Its content is shown.
    Expanded = 10 => Some("expanded"),
    /// Has the keyboard focus.
    Focused = 12 => Some("focused"),
    /// A toggle that is on.
    Pressed = 20 => Some("pressed"),
    /// The current choice.
    Selected = 23 => Some("selected"),
    /// Can be used. Its absence is what is printed.
    Sensitive = 24 => None,
    /// Neither on nor off.
    Mixed = 32 => Some("mixed"),
    /// Has to be filled in.
    Required = 33 => Some("required"),
    /// Its value is refused.
    Invalid = 36 => Some("invalid"),
    /// Shows a value that cannot be changed.
    ReadOnly = 43 => Some("read-only"),
}

/// The set of states of an element, as AT-SPI sends it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct States(u64);

impl States {
    /// From the two halves that `GetState` returns, the low one first.
    #[must_use]
    pub fn from_words(words: &[u32]) -> Self {
        let word = |at: usize| u64::from(words.get(at).copied().unwrap_or(0));
        Self(word(0) | word(1) << 32)
    }

    /// Whether the element is in this state.
    #[must_use]
    pub const fn has(self, state: State) -> bool {
        self.0 >> state as u64 & 1 == 1
    }

    /// Whether the element can be used now.
    #[must_use]
    pub const fn is_enabled(self) -> bool {
        self.has(State::Enabled) || self.has(State::Sensitive)
    }

    pub(crate) fn labels(self) -> impl Iterator<Item = &'static str> {
        State::ALL.iter().filter(move |state| self.has(**state)).filter_map(|state| state.label())
    }
}

impl FromIterator<State> for States {
    fn from_iter<I: IntoIterator<Item = State>>(states: I) -> Self {
        Self(states.into_iter().fold(0, |bits, state| bits | 1 << state as u64))
    }
}

/// What an element is good for in a view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The user operates it.
    Control,
    /// Structure that says where a control is.
    Context,
    /// A container that says nothing by itself.
    Wrapper,
    /// Anything else.
    Content,
}

/// One element of a window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Element {
    /// What it is.
    pub role: Role,
    /// Its accessible name.
    pub name: String,
    /// Its text or number, when that is not its name.
    pub value: Option<String>,
    /// Its states.
    pub states: States,
    /// The names of the actions it offers, in the app's order. A name can be empty.
    pub actions: Vec<String>,
    /// Where it is, when the app tells.
    pub frame: Option<Rect>,
    /// The element it is in.
    pub parent: Option<usize>,
    /// The elements in it.
    pub children: Vec<usize>,
}

/// What a click does already.
const PRESSES: &[&str] = &["activate", "check", "click", "jump", "open", "press", "toggle", "uncheck"];
/// The actions that a click stands for. "clickAncestor" is Chromium's: something around the
/// element handles the click.
const CLICKS: &[&str] =
    &["click", "press", "activate", "default.activate", "invoke", "select", "toggle", "open", "jump", "check", "clickancestor"];
/// What Chromium lists on every element.
const IMPLIED: &[&str] = &[
    "clickAncestor",
    "doDefault",
    "showContextMenu",
    "scrollBackward",
    "scrollDown",
    "scrollForward",
    "scrollLeft",
    "scrollRight",
    "scrollUp",
];

impl Element {
    /// What the element is good for, by its role.
    #[must_use]
    pub fn kind(&self) -> Kind {
        match self.role {
            Role::CheckBox
            | Role::CheckMenuItem
            | Role::ComboBox
            | Role::Entry
            | Role::Link
            | Role::MenuItem
            | Role::PageTab
            | Role::PasswordText
            | Role::Button
            | Role::PushButtonMenu
            | Role::RadioButton
            | Role::RadioMenuItem
            | Role::Slider
            | Role::SpinButton
            | Role::Switch
            | Role::Terminal
            | Role::Text
            | Role::ToggleButton
            | Role::TreeItem => Kind::Control,
            Role::Alert
            | Role::Article
            | Role::Dialog
            | Role::DocumentFrame
            | Role::DocumentWeb
            | Role::FileChooser
            | Role::Form
            | Role::InternalFrame
            | Role::Landmark
            | Role::ListBox
            | Role::ListItem
            | Role::Menu
            | Role::MenuBar
            | Role::Notification
            | Role::PageTabList
            | Role::PopupMenu
            | Role::StatusBar
            | Role::Table
            | Role::TableRow
            | Role::ToolBar
            | Role::Tree
            | Role::Window => Kind::Context,
            Role::Filler
            | Role::Grouping
            | Role::LayeredPane
            | Role::Panel
            | Role::RootPane
            | Role::ScrollPane
            | Role::Section
            | Role::SplitPane
            | Role::Static
            | Role::Unknown
            | Role::Invalid
            | Role::Viewport => Kind::Wrapper,
            _ => Kind::Content,
        }
    }

    /// Whether a click without a pointer does something here.
    #[must_use]
    pub fn is_pressable(&self) -> bool {
        self.actions.iter().any(|action| PRESSES.contains(&action.as_str()))
    }

    /// The actions worth printing: not a plain click, and not what every element offers.
    pub(crate) fn notable_actions(&self) -> impl Iterator<Item = &str> {
        self.actions
            .iter()
            .map(String::as_str)
            .filter(|action| !action.is_empty() && !PRESSES.contains(action) && !IMPLIED.contains(action))
    }

    fn offers(&self, action: &str) -> bool {
        self.actions.iter().any(|name| name == action)
    }

    /// The place of the action that a click runs.
    ///
    /// In a text field "activate" is not a click: it submits the field in GTK 3, and does
    /// nothing in GTK 4.
    fn click_action(&self) -> Option<usize> {
        let is_text = self.is_field() && self.role != Role::ComboBox || self.role == Role::SpinButton;
        let names =
            || self.actions.iter().map(|name| name.to_lowercase()).enumerate().filter(|(_, name)| !(is_text && name.contains("activate")));
        let exact = names().find(|(_, name)| CLICKS.contains(&name.as_str()));
        exact.or_else(|| names().find(|(_, name)| ["activate", "click", "press"].iter().any(|word| name.contains(word)))).map(|(at, _)| at)
    }

    fn is_field(&self) -> bool {
        matches!(self.role, Role::Entry | Role::PasswordText | Role::Text | Role::ComboBox)
    }
}

/// How to put text in a field of a window without focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldAccess {
    /// Chromium and Electron: an action puts the focus in the field, then it is typed into.
    Focus,
    /// GTK: the field takes a value. Its action of the same name presses Enter.
    Value,
}

/// A direction to scroll in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scroll {
    /// Towards the start.
    Up,
    /// Towards the end.
    Down,
    /// Towards the left edge.
    Left,
    /// Towards the right edge.
    Right,
}

impl Scroll {
    const fn action(self) -> &'static str {
        match self {
            Self::Up => "scrollUp",
            Self::Down => "scrollDown",
            Self::Left => "scrollLeft",
            Self::Right => "scrollRight",
        }
    }
}

/// How to scroll at an element without a pointer.
#[derive(Clone, Debug, PartialEq)]
pub enum ScrollWith {
    /// The element at `index` offers a scroll action (Chromium).
    Action {
        /// The element that offers it.
        index: usize,
        /// Its name.
        action: &'static str,
    },
    /// The scroll bar at `index` takes a value (GTK, Qt).
    Bar {
        /// The scroll bar.
        index: usize,
        /// Where it is now.
        value: f64,
        /// How much of the content shows at once.
        page: f64,
    },
}

/// A window's elements in reading order. An element's index is its place in the list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tree {
    pub(crate) elements: Vec<Element>,
}

impl Tree {
    /// A tree from elements in reading order, each after its parent.
    #[must_use]
    pub fn new(elements: Vec<Element>) -> Self {
        Self { elements }
    }

    /// All elements, by index.
    #[must_use]
    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    /// The element at an index of this tree.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&Element> {
        self.elements.get(index)
    }

    /// The index of an element and of everything it is in, from the inside out.
    fn ancestry(&self, index: usize) -> impl Iterator<Item = (usize, &Element)> {
        std::iter::successors(self.get(index).map(|element| (index, element)), |(_, element)| {
            element.parent.and_then(|parent| Some((parent, self.get(parent)?)))
        })
    }

    /// The element and the place of its action that a click on `index` runs, or `None` when
    /// only a pointer can click there.
    ///
    /// A wrapper around one element that fills it gives way to that element: a press on it
    /// runs its own handlers but not those of what is inside, where a real click lands.
    #[must_use]
    pub fn click_target(&self, index: usize) -> Option<(usize, usize)> {
        let element = self.get(index)?;
        let own = element.click_action();
        if let [child] = element.children[..]
            && let Some(inside) = self.get(child)
            && let Some(action) = inside.click_action()
        {
            let handles_it = !inside.actions[action].eq_ignore_ascii_case("clickAncestor");
            let fills = inside.frame.zip(element.frame).is_some_and(|(inner, outer)| inner.fills(outer));
            if own.is_none() || handles_it && fills {
                return Some((child, action));
            }
        }
        own.map(|action| (index, action))
    }

    /// How to fill a text field, or `None` when the element is not one.
    #[must_use]
    pub fn field_access(&self, index: usize) -> Option<FieldAccess> {
        let element = self.get(index).filter(|element| element.is_field())?;
        let chromium = self.elements.first()?.offers("showContextMenu");
        match (chromium, element.role) {
            (true, _) => element.offers("activate").then_some(FieldAccess::Focus),
            (false, Role::ComboBox) => None,
            (false, _) => Some(FieldAccess::Value),
        }
    }

    /// The middle of the part of an element that shows, or `None` when nothing of it does.
    ///
    /// Chromium gives the frames of web content in screen pixels: `scale` is the monitor's.
    #[must_use]
    pub fn visible_center(&self, index: usize, scale: f64) -> Option<Point> {
        let window = self.elements.first()?.frame?;
        self.get(index)?.frame?;
        let shown = self.ancestry(index).fold(window, |area, (at, element)| {
            // Only what scrolls clips; a menu can lie outside the element that opened it.
            let clips = at == index || matches!(element.role, Role::ScrollPane | Role::Viewport | Role::DocumentWeb);
            match element.frame {
                Some(frame) if clips && self.is_web(at) => area.intersection(frame.divided_by(scale)),
                Some(frame) if clips => area.intersection(frame),
                _ => area,
            }
        });
        (shown.width >= 1.0 && shown.height >= 1.0)
            .then_some(Point { x: shown.x + shown.width / 2.0 - window.x, y: shown.y + shown.height / 2.0 - window.y })
    }

    fn is_web(&self, index: usize) -> bool {
        self.ancestry(index).any(|(_, element)| element.role == Role::DocumentWeb)
    }

    /// What scrolls at an element: an action that it or something around it offers, or the
    /// scroll bar of the pane it is in.
    #[must_use]
    pub fn scroll_with(&self, index: usize, direction: Scroll) -> Option<ScrollWith> {
        let vertical = matches!(direction, Scroll::Up | Scroll::Down);
        self.ancestry(index).find_map(|(at, element)| {
            if element.offers(direction.action()) {
                return Some(ScrollWith::Action { index: at, action: direction.action() });
            }
            std::iter::once(at).chain(element.children.iter().copied()).find_map(|bar| {
                let element = self.get(bar).filter(|element| element.role == Role::ScrollBar)?;
                let frame = element.frame.filter(|frame| (frame.height >= frame.width) == vertical)?;
                let value = element.value.as_deref()?.parse().ok()?;
                Some(ScrollWith::Bar { index: bar, value, page: if vertical { frame.height } else { frame.width } })
            })
        })
    }
}
