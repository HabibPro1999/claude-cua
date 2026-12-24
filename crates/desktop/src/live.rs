//! A window that was read, and operating its elements without the focus.

use crate::{
    element::{Element, State, Tree},
    error::WriteError,
    reader::{ACTION, Bus, COMPONENT, Object, PROPERTIES, VALUE},
    role::Role,
};
use std::time::Duration;
use zbus::Variant;

const EDITABLE_TEXT: &str = "org.a11y.atspi.EditableText";
/// A press answers within milliseconds. One that opens a dialog can answer only when the
/// dialog closes, so waiting longer tells nothing.
const ACTION_ANSWER: Duration = Duration::from_millis(1500);
/// How long a control may take to show what was written.
const READ_BACK: Duration = Duration::from_millis(400);
const READ_BACK_POLL: Duration = Duration::from_millis(20);

/// A window's elements, connected to the app they came from.
#[derive(Clone, Debug)]
pub struct LiveWindow {
    bus: Bus,
    objects: Vec<Object>,
    tree: Tree,
}

/// Whether a click could be done without a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// The app did it.
    Done,
    /// The element has no action for it, or the app declined. Nothing happened.
    NeedsPointer,
}

impl LiveWindow {
    pub(crate) const fn new(bus: Bus, objects: Vec<Object>, tree: Tree) -> Self {
        Self { bus, objects, tree }
    }

    /// The elements as they were when the window was read.
    #[must_use]
    pub const fn tree(&self) -> &Tree {
        &self.tree
    }

    fn at(&self, index: usize) -> Result<(&Element, &Object), WriteError> {
        self.tree.get(index).zip(self.objects.get(index)).ok_or(WriteError::NoElement(index))
    }

    /// Click an element.
    ///
    /// # Errors
    /// When the app does not answer. The click may still happen then.
    pub async fn press(&self, index: usize) -> Result<Pressed, WriteError> {
        self.at(index)?;
        let Some((target, action)) = self.tree.click_target(index) else { return Ok(Pressed::NeedsPointer) };
        let done = self.act(target, action).await?;
        Ok(if done { Pressed::Done } else { Pressed::NeedsPointer })
    }

    /// Run one of the actions that an element lists, by its name.
    ///
    /// # Errors
    /// When the element has no such action, or the app declines it or does not answer.
    pub async fn perform(&self, index: usize, action: &str) -> Result<(), WriteError> {
        let (element, _) = self.at(index)?;
        let Some(place) = element.actions.iter().position(|name| name.eq_ignore_ascii_case(action.trim())) else {
            let known: Vec<_> = element.actions.iter().map(String::as_str).filter(|name| !name.is_empty()).collect();
            let known = if known.is_empty() { "none".to_owned() } else { known.join(", ") };
            return Err(WriteError::NoAction { index, action: action.to_owned(), known });
        };
        if self.act(index, place).await? { Ok(()) } else { Err(WriteError::Declined("perform the action")) }
    }

    async fn act(&self, index: usize, action: usize) -> Result<bool, WriteError> {
        let (_, object) = self.at(index)?;
        let place = i32::try_from(action).map_err(|_| WriteError::NoElement(index))?;
        let answer = self.bus.call(object, ACTION, "DoAction", &place);
        match tokio::time::timeout(ACTION_ANSWER, answer).await {
            Ok(answer) => answer.map_err(|source| WriteError::Refused { what: "perform the action", source }),
            Err(_) => Err(WriteError::Unanswered("perform the action")),
        }
    }

    /// Replace the text or the number that an element holds.
    ///
    /// # Errors
    /// When the element takes no value, or holds something else afterwards.
    pub async fn set_value(&self, index: usize, value: &str) -> Result<(), WriteError> {
        let (element, object) = self.at(index)?;
        if !element.states.is_enabled() {
            return Err(WriteError::Disabled(index));
        }
        let is_number = matches!(element.role, Role::Slider | Role::SpinButton | Role::ScrollBar | Role::ProgressBar | Role::LevelBar);
        if is_number {
            let number = value.trim().parse().ok().filter(|number: &f64| number.is_finite());
            let number = number.ok_or_else(|| WriteError::NotANumber(value.to_owned()))?;
            let reads = self.set_number(index, number).await?;
            let is_kept = (reads - number).abs() < 1e-9;
            return if is_kept { Ok(()) } else { Err(WriteError::ReadsBack { reads: reads.to_string() }) };
        }
        // GTK 3 takes a write to an entry that cannot be edited, and does not show it.
        if element.states.has(State::ReadOnly) || !element.states.has(State::Editable) {
            return Err(WriteError::ReadOnly(index));
        }
        self.set_text(index, object, value).await
    }

    async fn set_text(&self, index: usize, object: &Object, text: &str) -> Result<(), WriteError> {
        // Many fields commit their text when they lose the focus inside the window, so the
        // field gets it for the write. Where the toolkit cannot do that, it is just written.
        let holder = self.tree.elements().iter().position(|element| element.states.has(State::Focused)).filter(|&holder| holder != index);
        let holder = holder.and_then(|holder| self.objects.get(holder));
        let took_focus = holder.is_some() && self.grab_focus(object).await;
        let written = self.bus.call(object, EDITABLE_TEXT, "SetTextContents", &text).await;
        if let (Some(holder), true) = (holder, took_focus) {
            self.grab_focus(holder).await;
        }
        match written {
            Ok(true) => {}
            Ok(false) => return Err(WriteError::Declined("set the text")),
            Err(source) => return Err(WriteError::Refused { what: "set the text", source }),
        }
        let started = tokio::time::Instant::now();
        loop {
            match self.bus.text(object, -1).await {
                Some(reads) if reads != text => {
                    if started.elapsed() > READ_BACK {
                        return Err(WriteError::ReadsBack { reads });
                    }
                }
                // A password field does not tell: the app's yes stands.
                _ => return Ok(()),
            }
            tokio::time::sleep(READ_BACK_POLL).await;
        }
    }

    async fn grab_focus(&self, object: &Object) -> bool {
        self.bus.call(object, COMPONENT, "GrabFocus", &()).await.unwrap_or(false)
    }

    /// The number that an element holds now.
    pub(crate) async fn number(&self, index: usize) -> Option<f64> {
        self.bus.number(self.at(index).ok()?.1).await
    }

    /// Write a number and return what the element holds afterwards: controls keep to their
    /// range and their steps without saying so.
    pub(crate) async fn set_number(&self, index: usize, number: f64) -> Result<f64, WriteError> {
        let (_, object) = self.at(index)?;
        let before = self.number(index).await;
        self.bus
            .call::<_, ()>(object, PROPERTIES, "Set", &(VALUE, "CurrentValue", Variant::from(number)))
            .await
            .map_err(|source| WriteError::Refused { what: "set the value", source })?;
        let started = tokio::time::Instant::now();
        loop {
            let now = self.number(index).await;
            let is_there = now.is_some_and(|now| (now - number).abs() < 1e-9);
            let has_moved = now != before;
            if is_there || started.elapsed() > READ_BACK || has_moved && started.elapsed() > READ_BACK / 4 {
                return Ok(now.unwrap_or(number));
            }
            tokio::time::sleep(READ_BACK_POLL).await;
        }
    }
}
