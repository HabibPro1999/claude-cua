//! Reads and operates tabs of the user's own Chrome.
//!
//! The Open Browser Use extension passes commands of the `DevTools` protocol on to the tabs of
//! every profile that it is turned on in. [`Chrome`] finds the profiles and their tabs, and a
//! [`Tab`] is one of them: its state as text with a number for each element, input, and
//! waiting for the page. The user can go on working in the same browser.

mod chrome;
mod element;
mod error;
mod host;
mod keys;
mod page;
mod profiles;
mod render;
mod sessions;
mod tab;
mod text;
mod tree;
mod wire;

pub use {
    chrome::{Chrome, Keep, Options, ProfileInfo, TabId, TabInfo},
    error::ChromeError,
    host::Sockets,
    profiles::{Browser, Profile},
    render::Match,
    tab::*,
    text::site,
};
