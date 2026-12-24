//! Linux app windows through their accessibility tree (AT-SPI).
//!
//! [`Reader`] reads a window into a [`Tree`] of typed elements. The tree prints itself for
//! the model, whole or only its controls, and says where an element is and what scrolls it.

mod element;
mod reader;
mod view;

pub use element::{Element, FieldAccess, Kind, Point, Rect, Scroll, ScrollWith, State, States, Tree};
pub use reader::{ReadError, Reader};
pub use view::View;
