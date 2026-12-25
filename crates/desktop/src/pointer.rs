//! The user's own pointer. It is used only on the window that has the focus.

use crate::{
    compositor::{Compositor, Window},
    element::Point,
    error::DesktopError,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::time::sleep;

/// A mouse button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    /// The main button.
    #[default]
    Left,
    /// Opens context menus.
    Right,
    /// The wheel.
    Middle,
}

impl Button {
    /// The number that Linux gives it.
    const fn code(self) -> u16 {
        match self {
            Self::Left => 272,
            Self::Right => 273,
            Self::Middle => 274,
        }
    }
}

/// How to click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Click {
    /// The button.
    pub button: Button,
    /// 2 for a double click.
    pub count: u8,
}

impl Default for Click {
    fn default() -> Self {
        Self { button: Button::Left, count: 1 }
    }
}

const STEPS: i32 = 12;

/// Where a point of the window is in layout coordinates.
pub(crate) fn in_layout(window: &Window, point: Point) -> Result<[i32; 2], DesktopError> {
    let [width, height] = window.size.map(f64::from);
    if !(0.0..width).contains(&point.x) || !(0.0..height).contains(&point.y) {
        return Err(DesktopError::Outside);
    }
    #[expect(clippy::cast_possible_truncation, reason = "the point is inside the window, whose size fits")]
    let pixels = [point.x.floor() as i32, point.y.floor() as i32];
    Ok([window.at[0] + pixels[0], window.at[1] + pixels[1]])
}

/// The points of a drag after its start.
fn path(start: [i32; 2], end: [i32; 2]) -> impl Iterator<Item = [i32; 2]> {
    let along = move |axis: usize, step| start[axis] + (end[axis] - start[axis]) * step / STEPS;
    (1..=STEPS).map(move |step| [along(0, step), along(1, step)])
}

#[derive(Clone, Debug)]
pub(crate) struct Pointer {
    pub compositor: Compositor,
    pub window: Window,
}

impl Pointer {
    /// Click, or press at `start` and release at `end`.
    ///
    /// It runs to its end even when the caller gives up: a button must not stay down.
    pub(crate) async fn click(self, start: [i32; 2], end: Option<[i32; 2]>, click: Click) -> Result<(), DesktopError> {
        if !(1..=3).contains(&click.count) {
            return Err(DesktopError::Clicks);
        }
        let work = tokio::spawn(async move {
            self.move_to(start).await?;
            sleep(Duration::from_millis(40)).await;
            for _ in 0..click.count {
                self.press_once(start, end, click.button).await?;
            }
            Ok(())
        });
        work.await.unwrap_or_else(|error| Err(DesktopError::Dispatch(error.to_string())))
    }

    async fn press_once(&self, start: [i32; 2], end: Option<[i32; 2]>, button: Button) -> Result<(), DesktopError> {
        let has_focus = self.compositor.focused().await?.is_some_and(|window| window.address == self.window.address);
        if !has_focus {
            return Err(DesktopError::NotFocused("Another window took the focus during the click"));
        }
        self.button(button, "down").await?;
        let held = self.hold(start, end).await;
        let released = self.button(button, "up").await;
        // Hyprland sends the button without the end-of-event mark that apps wait for, so the
        // release would arrive with the next pointer event, whenever that is: send one.
        let [x, y] = end.unwrap_or(start);
        let aside = if x > self.window.at[0] { x - 1 } else { x + 1 };
        let moved = async {
            self.move_to([aside, y]).await?;
            self.move_to([x, y]).await
        };
        moved.await.and(released).and(held)
    }

    async fn hold(&self, start: [i32; 2], end: Option<[i32; 2]>) -> Result<(), DesktopError> {
        let Some(end) = end else {
            sleep(Duration::from_millis(35)).await;
            return Ok(());
        };
        for point in path(start, end) {
            self.move_to(point).await?;
            sleep(Duration::from_millis(12)).await;
        }
        Ok(())
    }

    async fn move_to(&self, [x, y]: [i32; 2]) -> Result<(), DesktopError> {
        self.compositor.dispatch(&format!("hl.dsp.cursor.move({{ x = {x}, y = {y} }})")).await
    }

    async fn button(&self, button: Button, state: &str) -> Result<(), DesktopError> {
        let (code, address) = (button.code(), &self.window.address);
        let press =
            format!(r#"hl.dsp.send_key_state({{ mods = "", key = "mouse:{code}", state = "{state}", window = "address:{address}" }})"#);
        self.compositor.dispatch(&press).await
    }
}

#[cfg(test)]
mod tests {
    use super::{in_layout, path};
    use crate::{compositor::Window, element::Point};

    #[test]
    fn a_point_is_relative_to_the_window_also_on_a_monitor_to_the_left() {
        let window = Window { at: [-600, 50], size: [500, 400], ..Window::default() };
        assert_eq!(in_layout(&window, Point { x: 30.7, y: 20.0 }).unwrap(), [-570, 70]);
        for (x, y) in [(500.0, 30.0), (-1.0, 0.0), (f64::NAN, 0.0)] {
            assert!(in_layout(&window, Point { x, y }).is_err());
        }
    }

    #[test]
    fn a_drag_ends_where_it_should() {
        assert_eq!(path([0, 100], [120, -20]).last(), Some([120, -20]));
        assert_eq!(path([0, 0], [120, 0]).next(), Some([10, 0]));
    }
}
