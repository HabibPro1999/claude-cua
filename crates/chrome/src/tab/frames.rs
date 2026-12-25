//! Frames of other sites. Chrome runs them in processes of their own, and each one has a
//! session with node numbers of its own.

use super::Tab;
use crate::{
    error::{ChromeError, Result},
    tree::Element,
};
use futures_util::future::join_all;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

/// A frame of another site, and the element of the page that holds it.
#[derive(Debug)]
pub(super) struct ForeignFrame {
    pub session: Arc<str>,
    pub owner: Element,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Owner {
    backend_node_id: i64,
}

impl Tab {
    /// The element that holds a frame.
    pub(super) async fn owner_of(&self, frame: &str) -> Result<Element> {
        let Owner { backend_node_id: node } = self.cdp("DOM.getFrameOwner", json!({ "frameId": frame })).await?;
        Ok(Element { frame: None, node })
    }

    pub(super) async fn foreign_frames(&self) -> Vec<ForeignFrame> {
        let frames = self.read(|state| state.frames.clone());
        let frames = frames.into_iter().map(async |(target, session)| {
            // The id of its target is the id of the frame. One inside another is not reached.
            self.owner_of(&target).await.ok().map(|owner| ForeignFrame { session, owner })
        });
        join_all(frames).await.into_iter().flatten().collect()
    }

    /// The session of the frame that an element holds, when it is of another site.
    pub(super) async fn frame_in(&self, element: &Element) -> Option<Arc<str>> {
        if element.frame.is_some() {
            return None;
        }
        self.foreign_frames().await.into_iter().find(|frame| frame.owner == *element).map(|frame| frame.session)
    }

    /// Where the frame of an element starts in the viewport of the page, in CSS pixels.
    pub(super) async fn frame_origin(&self, element: &Element) -> Result<[f64; 2]> {
        #[derive(Deserialize)]
        struct Measured {
            model: Model,
        }
        #[derive(Deserialize)]
        struct Model {
            content: [f64; 8],
        }
        let Some(session) = &element.frame else { return Ok([0.0; 2]) };
        let frames = self.foreign_frames().await;
        let frame = frames.iter().find(|frame| frame.session == *session).ok_or(ChromeError::FrameGone)?;
        let Measured { model: Model { content: [x, y, ..] } } = self.about(&frame.owner, "DOM.getBoxModel", json!({})).await?;
        Ok([x, y])
    }
}
