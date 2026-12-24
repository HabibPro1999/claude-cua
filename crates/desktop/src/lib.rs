//! Linux app windows on Hyprland, read and operated while the user keeps the focus.
//!
//! [`Session::find`] finds the user's desktop and [`Desktop`] works in it. An observation
//! holds a [`Tree`] of typed elements that prints itself for the model.

mod clipboard;
mod compositor;
mod desktop;
mod element;
mod error;
mod focus;
mod keymap;
mod keys;
mod live;
mod pointer;
mod reader;
mod role;
mod session;
mod tools;
mod view;

pub use clipboard::PasteFormat;
pub use compositor::{Window, Workspace};
pub use desktop::{Desktop, Observation};
pub use element::{Element, FieldAccess, Kind, Point, Rect, Scroll, ScrollWith, State, States, Tree};
pub use error::{DesktopError, KeyError, WriteError};
pub use live::{LiveWindow, Pressed};
pub use pointer::{Button, Click};
pub use reader::{ReadError, Reader};
pub use role::Role;
pub use session::Session;
pub use view::View;
