//! Clicking, dragging and scrolling. A tab in the background draws no frames, and Chrome then
//! delivers no mouse input to it: there the page gets the events from a script.

use super::{Tab, Target};
use crate::{
    error::{ChromeError, Result},
    keys, page,
    tree::Element,
};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::sleep;

const DRAG_STEPS: u32 = 12;
/// How much of the screen one page of scrolling moves.
const PAGE: f64 = 0.85;
/// How often a page that scrolls is looked at, and how many times.
const SCROLL_CHECK: (Duration, u32) = (Duration::from_millis(50), 20);

/// A button of the mouse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    /// The main one.
    #[default]
    #[serde(alias = "l")]
    Left,
    /// The one for menus.
    #[serde(alias = "r")]
    Right,
    /// The wheel.
    #[serde(alias = "m")]
    Middle,
}

impl Button {
    /// The bit for it among the pressed buttons.
    fn bit(self) -> u8 {
        match self {
            Self::Left => 1,
            Self::Right => 2,
            Self::Middle => 4,
        }
    }
}

/// How to click.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Click {
    mouse_button: Button,
    #[serde(rename = "clickCount")]
    count: Option<u8>,
    /// Modifiers that are held, such as "shift".
    key: Option<String>,
    duration_ms: u64,
}

impl Click {
    pub(super) fn with(mouse_button: Button, clicks: u8) -> Self {
        Self { mouse_button, count: Some(clicks), ..Self::default() }
    }

    fn count(&self) -> u8 {
        self.count.unwrap_or(1)
    }

    fn modifiers(&self) -> Result<u8> {
        self.key.as_deref().map_or(Ok(0), keys::modifiers)
    }
}

/// Where to scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// Towards the start of the page.
    #[serde(alias = "u")]
    Up,
    /// Towards the end of the page.
    #[serde(alias = "d")]
    Down,
    /// To the left.
    #[serde(alias = "l")]
    Left,
    /// To the right.
    #[serde(alias = "r")]
    Right,
}

/// How far to scroll.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged, expecting = "expected a number of pages, or { pixels }")]
pub enum Distance {
    /// Parts of what is on screen.
    Pages(f64),
    /// CSS pixels.
    Pixels {
        /// Their number.
        pixels: f64,
    },
}

/// Where a pointer goes: a point in the viewport, and the element that is meant, if known.
#[derive(Debug)]
struct Place {
    point: [f64; 2],
    element: Option<Element>,
    /// No pointer can reach it: an option of a closed list, or something that is hidden.
    has_box: bool,
}

/// An answer to `DOM.getContentQuads`: the corners of the boxes of an element.
#[derive(Deserialize)]
struct Quads {
    quads: Vec<[f64; 8]>,
}

/// Do something to its end, also when the call is stopped in between, so that no button and no
/// key stays down.
pub(super) async fn complete(input: impl Future<Output = Result<()>> + Send + 'static) -> Result<()> {
    tokio::spawn(input).await.map_err(|_| ChromeError::Closed)?
}

impl Tab {
    /// The boxes of an element in the viewport of the page.
    pub(super) async fn quads(&self, element: &Element) -> Result<Vec<[f64; 8]>> {
        let Quads { mut quads } = self.about(element, "DOM.getContentQuads", json!({})).await?;
        let [left, top] = self.frame_origin(element).await?;
        for [x, y] in quads.iter_mut().flat_map(|quad| quad.as_chunks_mut().0) {
            *x += left;
            *y += top;
        }
        Ok(quads)
    }

    /// The point in the viewport that a point of the latest screenshot shows.
    fn on_screen(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let picture = self.read(|state| state.picture);
        [picture.origin[0] + x / picture.ratio, picture.origin[1] + y / picture.ratio]
    }

    pub(super) async fn scroll_into_view(&self, element: &Element) -> Result<()> {
        self.about::<IgnoredAny>(element, "DOM.scrollIntoViewIfNeeded", json!({})).await.map(drop)
    }

    /// The middle of the first box of an element that is on screen.
    async fn middle(&self, element: &Element) -> Result<Option<[f64; 2]>> {
        let quads = match self.quads(element).await {
            Ok(quads) => quads,
            // An element without a layout has no boxes that could be computed.
            Err(ChromeError::Refused(why)) if why.contains("content quads") => return Ok(None),
            Err(error) => return Err(error),
        };
        let screen = self.metrics().await?.viewport;
        let average = |quad: &[f64; 8], axis| quad.iter().skip(axis).step_by(2).sum::<f64>() / 4.0;
        let middles: Vec<_> = quads.iter().map(|quad| [average(quad, 0), average(quad, 1)]).collect();
        let is_inside = |[x, y]: &&[f64; 2]| (0.0..=screen.client_width).contains(x) && (0.0..=screen.client_height).contains(y);
        let middle = middles.iter().find(is_inside).or(middles.first());
        Ok(middle.map(|[x, y]| [x.min(screen.client_width - 1.0).max(1.0), y.min(screen.client_height - 1.0).max(1.0)]))
    }

    async fn place(&self, target: &Target) -> Result<Place> {
        if let Target::Point(point) = target {
            return Ok(Place { point: self.on_screen(*point), element: None, has_box: true });
        }
        self.place_of(self.element(target).await?).await
    }

    async fn place_of(&self, element: Element) -> Result<Place> {
        // What cannot be scrolled has no box either, or is where it is.
        let _ = self.scroll_into_view(&element).await;
        let middle = self.middle(&element).await?;
        Ok(Place { point: middle.unwrap_or_default(), element: Some(element), has_box: middle.is_some() })
    }

    async fn is_hidden(&self) -> bool {
        self.evaluate::<bool>("document.visibilityState === 'hidden'").await.unwrap_or(false)
    }

    /// The element of a place, or the one that is shown at its point.
    async fn element_at(&self, place: Place) -> Result<Element> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Hit {
            backend_node_id: i64,
        }
        if let Some(element) = place.element {
            return Ok(element);
        }
        let [x, y] = place.point.map(f64::round);
        #[expect(clippy::cast_possible_truncation, reason = "a point on screen")]
        let point = json!({ "x": x as i64, "y": y as i64, "ignorePointerEventsNone": true });
        let Hit { backend_node_id: node } =
            self.cdp("DOM.getNodeForLocation", point).await.map_err(|_| ChromeError::NothingThere([x, y]))?;
        Ok(Element { frame: None, node })
    }

    /// Wait for input to arrive. A dialog that it opens blocks the page, and the answer would
    /// only come when the dialog is closed.
    pub(super) async fn unless_dialog(&self, input: impl Future<Output = Result<()>>) -> Result<()> {
        tokio::select! {
            biased;
            done = input => done,
            () = self.until(|state| state.dialog.is_some()) => Ok(()),
        }
    }

    async fn mouse(&self, kind: &str, [x, y]: [f64; 2], mut extra: Value) -> Result<()> {
        (extra["type"], extra["x"], extra["y"]) = (kind.into(), x.into(), y.into());
        self.unless_dialog(self.tell("Input.dispatchMouseEvent", extra)).await
    }

    /// Click an element or a point.
    ///
    /// # Errors
    /// When there is no such element, or an option is wrong.
    pub async fn click(&self, target: &Target, click: &Click) -> Result<()> {
        self.ready().await?;
        self.no_dialog()?;
        let place = self.place(target).await?;
        self.click_place(place, click).await
    }

    pub(super) async fn click_element(&self, element: Element, click: &Click) -> Result<()> {
        let place = self.place_of(element).await?;
        self.click_place(place, click).await
    }

    async fn click_place(&self, place: Place, click: &Click) -> Result<()> {
        let modifiers = click.modifiers()?;
        if place.has_box && !self.is_hidden().await {
            self.press(place.point, click, modifiers).await?;
        } else {
            let (point, has_box) = (place.point, place.has_box);
            let element = self.element_at(place).await?;
            let is_chosen =
                !has_box && click.mouse_button == Button::Left && self.call::<bool>(&element, page::CHOOSE_OPTION, &[(); 0]).await?;
            if !is_chosen {
                let arguments = json!(["click", point[0], point[1], click.mouse_button, click.count(), modifiers]);
                self.unless_dialog(async { self.call::<Value>(&element, page::POINTER, &arguments).await.map(drop) }).await?;
            }
        }
        self.acted();
        Ok(())
    }

    /// Press and release the button at a point.
    async fn press(&self, point: [f64; 2], click: &Click, modifiers: u8) -> Result<()> {
        let (tab, click) = (self.clone(), click.clone());
        complete(async move {
            let [x, y] = point;
            // The cursor that the user sees is of no importance for the click.
            let shown = json!({ "tabId": tab.id, "x": x, "y": y, "waitForArrival": false });
            let _ = tab.chrome.call::<IgnoredAny>(tab.id, "moveMouse", &shown, Duration::from_secs(5)).await;
            // Chrome answers a move with the next frame, which takes half a second in a covered
            // window. The button comes after the move in any case.
            let mover = tab.clone();
            tokio::spawn(async move { mover.mouse("mouseMoved", point, json!({ "modifiers": modifiers })).await });
            tokio::task::yield_now().await;
            for count in 1..=click.count() {
                let event =
                    |buttons| json!({ "button": click.mouse_button, "buttons": buttons, "clickCount": count, "modifiers": modifiers });
                tab.mouse("mousePressed", point, event(click.mouse_button.bit())).await?;
                sleep(Duration::from_millis(click.duration_ms)).await;
                tab.mouse("mouseReleased", point, event(0)).await?;
            }
            Ok(())
        })
        .await
    }

    /// Move the pointer over an element or a point.
    ///
    /// # Errors
    /// When there is no such element.
    pub async fn hover(&self, target: &Target) -> Result<()> {
        self.ready().await?;
        self.no_dialog()?;
        let place = self.place(target).await?;
        self.hover_place(place).await
    }

    pub(super) async fn hover_element(&self, element: Element) -> Result<()> {
        let place = self.place_of(element).await?;
        self.hover_place(place).await
    }

    async fn hover_place(&self, place: Place) -> Result<()> {
        let point = place.point;
        if place.has_box && !self.is_hidden().await {
            self.mouse("mouseMoved", point, json!({})).await?;
        } else {
            let element = self.element_at(place).await?;
            self.call::<Value>(&element, page::POINTER, &json!(["hover", point[0], point[1], "left", 0, 0])).await?;
        }
        self.acted();
        Ok(())
    }

    /// Drag from one place to another. Only a tab that is shown gets this input.
    ///
    /// # Errors
    /// When the tab is in the background, or there is no such element.
    pub async fn drag(&self, from: &Target, to: &Target, steps: Option<u32>) -> Result<()> {
        self.ready().await?;
        self.no_dialog()?;
        if self.is_hidden().await {
            return Err(ChromeError::DragInBackground);
        }
        let start = self.place(from).await?;
        // Scrolling to the end would move the start.
        let end = match to {
            Target::Point(point) => Some(self.on_screen(*point)),
            target => self.middle(&self.element(target).await?).await?,
        };
        let (Some(end), true) = (end, start.has_box) else { return Err(ChromeError::NoBox) };
        let (tab, start, steps) = (self.clone(), start.point, steps.unwrap_or(DRAG_STEPS).max(1));
        complete(async move {
            tab.mouse("mouseMoved", start, json!({})).await?;
            tab.mouse("mousePressed", start, json!({ "button": "left", "buttons": 1, "clickCount": 1 })).await?;
            for step in 1..=steps {
                let part = f64::from(step) / f64::from(steps);
                let point = [start[0] + (end[0] - start[0]) * part, start[1] + (end[1] - start[1]) * part];
                tab.mouse("mouseMoved", point, json!({ "buttons": 1 })).await?;
            }
            tab.mouse("mouseReleased", end, json!({ "button": "left", "buttons": 0, "clickCount": 1 })).await
        })
        .await?;
        self.acted();
        Ok(())
    }

    /// Scroll the page, or what is at an element or a point.
    ///
    /// # Errors
    /// When there is no such element.
    pub async fn scroll(&self, target: Option<&Target>, direction: Direction, distance: Distance) -> Result<()> {
        self.ready().await?;
        self.no_dialog()?;
        let screen = self.metrics().await?.viewport;
        let (point, element) = match target {
            None => ([screen.client_width / 2.0, screen.client_height / 2.0], None),
            Some(Target::Point(point)) => (self.on_screen(*point), None),
            Some(target) => {
                let element = self.element(target).await?;
                (self.middle(&element).await?.ok_or(ChromeError::NoBox)?, Some(element))
            }
        };
        let is_vertical = matches!(direction, Direction::Up | Direction::Down);
        let length = match distance {
            Distance::Pixels { pixels } => pixels,
            Distance::Pages(pages) => pages * PAGE * if is_vertical { screen.client_height } else { screen.client_width },
        };
        let length = if matches!(direction, Direction::Up | Direction::Left) { -length } else { length };
        let [right, down] = if is_vertical { [0.0, length] } else { [length, 0.0] };
        if self.is_hidden().await {
            let arguments = [right, down, point[0], point[1]];
            match element {
                Some(element) => self.call::<Value>(&element, page::SCROLL, &arguments).await?,
                None => self.evaluate(&page::SCROLL.call(&arguments)).await?,
            };
        } else {
            let position = async || self.evaluate::<String>(&page::SCROLL_POSITION.call(&point)).await.ok();
            let start = position().await;
            self.mouse("mouseWheel", point, json!({ "deltaX": right, "deltaY": down })).await?;
            // Chrome scrolls with an animation.
            let mut last = start.clone();
            for _ in 0..SCROLL_CHECK.1 {
                sleep(SCROLL_CHECK.0).await;
                let now = position().await;
                if now != start && now == last {
                    break;
                }
                last = now;
            }
        }
        self.acted();
        Ok(())
    }

    /// Scroll until an element is on screen.
    ///
    /// # Errors
    /// When there is no such element.
    pub async fn bring_into_view(&self, target: &Target) -> Result<()> {
        self.scroll_into_view(&self.element(target).await?).await?;
        self.acted();
        Ok(())
    }
}
