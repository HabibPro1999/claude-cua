//! Mac apps, read and operated while the user keeps the focus.
//!
//! The notarized Open Computer Use runtime reads windows and sends input; it is an MCP server
//! that this crate starts for itself. What the runtime lacks, the items of menus and the
//! choice of a window, goes through System Events with `AppleScript`.
//!
//! Nothing here is specific to the system that it is built on, so everything but the scripts
//! themselves is checked and tested on Linux too.

mod apps;
mod error;
mod keys;
mod mac;
mod pasteboard;
mod runtime;
mod script;
mod system_events;

pub use {
    apps::App,
    error::MacError,
    mac::{ClickMethod, KeyMethod, Limits, Mac, Placement, TextLimit},
    runtime::{installed, permissions},
};
