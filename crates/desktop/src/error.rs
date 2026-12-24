//! What can go wrong. The messages are read by the model, so each one says what works instead.

use crate::reader::ReadError;
use std::io;

/// Why an operation on the desktop did not happen, or not completely.
#[derive(Debug, thiserror::Error)]
pub enum DesktopError {
    /// Hyprland does not answer.
    #[error("Hyprland cannot be reached ({0}). Run claude-cua doctor.")]
    Unreachable(#[source] io::Error),
    /// Hyprland answered something this version does not understand.
    #[error("Hyprland gave an unexpected answer: {0}")]
    Answer(#[from] serde_json::Error),
    /// Hyprland refused an instruction.
    #[error("Hyprland dispatch failed: {0}")]
    Dispatch(String),
    /// Hyprland took a part of the keys.
    #[error("Hyprland did not take all the keys: {0}. A part may have been typed: read the state.")]
    Keys(String),
    /// A desktop tool is missing or failed.
    #[error("{program} failed: {message}. Run claude-cua doctor.")]
    Tool {
        /// Its name.
        program: &'static str,
        /// What it said.
        message: String,
    },
    /// No window has this class.
    #[error("No running Hyprland window for {0:?}. Launch the app first and use its class from cua.listApps().")]
    NoApp(String),
    /// A title fits no window or several.
    #[error("{matches} windows match {title:?}. Use a unique title from app.windows().")]
    Title {
        /// What was asked for.
        title: String,
        /// How many windows fit.
        matches: usize,
    },
    /// The window that was read has closed, or none was read.
    #[error("The observed window is gone. Call app.getAXState() again.")]
    Gone,
    /// The operation belongs to the user as long as another window has the focus.
    #[error(
        "Target window is not focused. {0}, so this needs the focus: call app.focusWindow(title), then observe again. Without the focus, app.click(index), app.setValue(index, value), app.scroll(index, direction), app.typeText(text), app.pressKey(key) and app.getScreenshot() work."
    )]
    NotFocused(&'static str),
    /// A coordinate is not in the window.
    #[error("Point outside the window. Use [x, y] from a fresh app.getScreenshot().")]
    Outside,
    /// More clicks than a triple click.
    #[error("Use 1 to 3 clicks.")]
    Clicks,
    /// The window has no tree, so it has no indices.
    #[error("No matching AT-SPI indices. Read app.getAXState() or use a screenshot and coordinates.")]
    NoTree,
    /// A field that takes text only through the pointer or as a value.
    #[error(
        "This field cannot be clicked in a window without focus. app.setValue(index, text) fills it where it is; app.focusWindow(title) allows a click."
    )]
    FieldClick,
    /// The app does not say where the element is.
    #[error(
        "This needs the pointer, and the app does not tell where the element is on screen, or it is scrolled out of view. Scroll to it, or use [x, y] from app.getScreenshot()."
    )]
    NoPlace,
    /// Nothing scrolls in that direction.
    #[error("Nothing there scrolls sideways through accessibility. Use app.pressKey() with the arrow keys.")]
    NoSidewaysScroll,
    /// X11 has one keyboard for all its windows.
    #[error("Hyprland cannot send keys to an X11 window while another X11 window has the focus. Call app.focusWindow(title) first.")]
    X11Focus,
    /// The clipboard could not be put back.
    #[error("Clipboard has multiple formats. Use app.typeText() to leave it intact.")]
    RichClipboard,
    /// A key or a character that cannot be sent.
    #[error(transparent)]
    Key(#[from] KeyError),
    /// The accessibility tree could not be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// An element did not take an action or a value.
    #[error(transparent)]
    Write(#[from] WriteError),
}

/// Why a key cannot be sent. Nothing was sent.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    /// Nothing between or after the plus signs.
    #[error("Expected a key name, for example ctrl+a or Return.")]
    Empty,
    /// Not a modifier.
    #[error("Unknown modifier {0}. Use ctrl, shift, alt or super.")]
    Modifier(String),
    /// Neither a character nor a key this crate knows.
    #[error("Unknown key {name:?}. Use a character or one of: {known}.")]
    Unknown {
        /// What was asked for.
        name: String,
        /// What there is.
        known: String,
    },
    /// The layout cannot type these characters.
    #[error(
        "The keyboard layout has no key for {0}, so it cannot be typed into a window without focus. Use app.setValue(index, text), or app.focusWindow(title) first. Nothing was typed."
    )]
    NotOnLayout(String),
    /// Hyprland reports no keyboard.
    #[error("Hyprland reports no keyboard.")]
    NoKeyboard,
}

/// Why an element was not operated.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// The index is not in the tree that was read.
    #[error("No element {0} in the last state. Call app.getAXState() again.")]
    NoElement(usize),
    /// The element has no such action.
    #[error("{action} is not an action of element {index} (it has: {known}).")]
    NoAction {
        /// The element.
        index: usize,
        /// What was asked for.
        action: String,
        /// What it offers.
        known: String,
    },
    /// The app declined, and nothing happened.
    #[error("The app declined to {0} (nothing happened).")]
    Declined(&'static str),
    /// The app did not answer. It may still act.
    #[error("The app did not answer when asked to {0}. It may still happen: read the state before trying again.")]
    Unanswered(&'static str),
    /// The app answered with an error, for example because the element is gone.
    #[error("The app could not {what} ({source}). Read the state again.")]
    Refused {
        /// What was asked.
        what: &'static str,
        /// What the app said.
        #[source]
        source: zbus::Error,
    },
    /// The element shows its value only.
    #[error("Element {0} is read-only or does not take a value (nothing was written).")]
    ReadOnly(usize),
    /// The element cannot be used now.
    #[error("Element {0} is disabled: the app does not take a value there now (nothing was written).")]
    Disabled(usize),
    /// The element takes numbers only.
    #[error("{0:?} is not a number, which this control needs.")]
    NotANumber(String),
    /// The element holds something else than what was written.
    #[error(
        "The control did not keep the value: it reads {reads:?} now. It may clamp, round or reformat. Read the state before trying again."
    )]
    ReadsBack {
        /// What it holds now.
        reads: String,
    },
}
