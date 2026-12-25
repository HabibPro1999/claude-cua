//! Pictures of a page.

use super::{
    Tab, Target,
    observe::{Metrics, Size, Viewport},
    state::{Picture, Purpose},
};
use crate::{
    error::{ChromeError, Result},
    page,
};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::sleep;

/// The longest edge, in pixels.
const MAX_EDGE: f64 = 1440.0;
/// The most of a long page, in CSS pixels.
const MAX_HEIGHT: f64 = 12_000.0;
const PADDING: f64 = 8.0;
const QUALITY: u8 = 75;
/// A picture that takes longer than this waits for a page that does not draw anything.
const SLOW: Duration = Duration::from_millis(300);

/// How a picture is stored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    /// Small.
    #[default]
    Jpeg,
    /// Exact.
    Png,
}

/// What to take a picture of.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shot {
    /// Only this element.
    target: Option<Target>,
    full_page: bool,
    /// What is shown around an element, in CSS pixels.
    padding: Option<f64>,
    format: ImageFormat,
    quality: Option<u8>,
    max_edge: Option<f64>,
}

/// A part of the document, in CSS pixels.
#[derive(Clone, Copy, Debug)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
struct Captured {
    data: String,
}

/// The size of a PNG or a JPEG.
fn size_of(image: &[u8]) -> Option<Size> {
    let number = |at: usize| Some(f64::from(u16::from_be_bytes([*image.get(at)?, *image.get(at + 1)?])));
    if image.starts_with(b"\x89PNG") {
        // No edge has 65,536 pixels, so the lower half of the numbers is enough.
        return Some(Size { width: number(18)?, height: number(22)? });
    }
    let mut at = image.starts_with(&[0xff, 0xd8]).then_some(2)?;
    loop {
        // Each segment has a marker and a length. The ones that start a frame hold its size.
        match (*image.get(at)?, *image.get(at + 1)?) {
            (0xff, 0xc4 | 0xc8 | 0xcc) => {}
            (0xff, 0xc0..=0xcf) => return Some(Size { width: number(at + 7)?, height: number(at + 5)? }),
            (0xff, _) => {}
            _ => return None,
        }
        at += 2 + usize::from(u16::from_be_bytes([*image.get(at + 2)?, *image.get(at + 3)?]));
    }
}

impl Tab {
    /// Chrome takes a picture when the next frame of the page is on the screen, and a tab in
    /// the background may never have a next one. Asking for a second picture would help too,
    /// but then the page stays as the first one has set it up.
    async fn keep_drawing<T>(&self) -> T {
        loop {
            sleep(SLOW).await;
            // The page can be busy, and then it draws anyway.
            let _ = self.evaluate::<Value>(&page::REPAINT.call(&[(); 0])).await;
        }
    }

    /// A picture of what is on screen, of the whole page, or of an element. Points of actions
    /// are pixels of the latest one, whatever it shows.
    ///
    /// # Errors
    /// When there is no such element, or it has no size.
    pub async fn screenshot(&self, shot: &Shot) -> Result<Vec<u8>> {
        self.ready().await?;
        self.settle(Purpose::Read).await;
        let element = match &shot.target {
            Some(target) => Some(self.element_to_read(target, true).await?),
            None => None,
        };
        if let Some(element) = &element {
            // It can be outside of the viewport all the same.
            let _ = self.scroll_into_view(element).await;
        }
        let Metrics { viewport: Viewport { page_x, page_y, client_width, client_height }, content } = self.metrics().await?;
        let is_full = shot.full_page && element.is_none();
        let area = match &element {
            Some(element) => {
                let shown = self.rectangle(element).await?;
                if shown.width <= 0.0 || shown.height <= 0.0 {
                    return Err(ChromeError::NoBox);
                }
                let padding = shot.padding.unwrap_or(PADDING);
                let (x, y) = ((page_x + shown.x - padding).max(0.0), (page_y + shown.y - padding).max(0.0));
                let width = (shown.width + 2.0 * padding).min(content.width - x);
                Area { x, y, width, height: (shown.height + 2.0 * padding).min(MAX_HEIGHT) }
            }
            None if is_full => Area { x: 0.0, y: 0.0, width: content.width, height: content.height.min(MAX_HEIGHT) },
            None => Area { x: page_x, y: page_y, width: client_width, height: client_height },
        };
        // A full page can be as long as it is, or nothing on it could be read.
        let edge = if is_full { area.width } else { area.width.max(area.height) };
        let ratio = (shot.max_edge.unwrap_or(MAX_EDGE) / edge).min(1.0);
        let density = self.evaluate::<f64>("devicePixelRatio").await.ok().filter(|density| *density > 0.0).unwrap_or(1.0);
        let mut params = json!({
            "format": shot.format, "captureBeyondViewport": is_full || element.is_some(),
            "clip": { "x": area.x, "y": area.y, "width": area.width, "height": area.height, "scale": ratio / density },
        });
        if shot.format == ImageFormat::Jpeg {
            params["quality"] = shot.quality.unwrap_or(QUALITY).into();
        }
        let Captured { data } = tokio::select! {
            captured = self.cdp("Page.captureScreenshot", params) => captured?,
            never = self.keep_drawing() => never,
        };
        let image = BASE64_STANDARD.decode(data).map_err(ChromeError::Image)?;
        // Chrome rounds the size, so the picture itself says what its pixels are.
        let ratio = size_of(&image).map_or(ratio, |size| size.width / area.width);
        self.update(|state| state.picture = Picture { ratio, origin: [area.x - page_x, area.y - page_y] });
        Ok(image)
    }
}

#[cfg(test)]
mod tests {
    use super::size_of;

    fn size(image: &[u8]) -> Option<(f64, f64)> {
        size_of(image).map(|size| (size.width, size.height))
    }

    #[test]
    fn a_picture_says_how_large_it_is() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 5, 0, 0, 0, 2, 208]);
        assert_eq!(size(&png), Some((1280.0, 720.0)));
        // Start, a segment of four bytes, and a frame.
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc0, 0, 17, 8, 2, 208, 5, 0];
        assert_eq!(size(&jpeg), Some((1280.0, 720.0)));
        assert_eq!((size(&jpeg[..12]), size(b"GIF89a")), (None, None));
    }
}
