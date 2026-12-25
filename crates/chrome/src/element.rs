//! The numbers that a state gives to elements.

use crate::tree::Element;
use std::collections::HashMap;

/// An element keeps its number until the page shows another document.
#[derive(Debug, Default)]
pub(crate) struct Elements {
    known: Vec<Element>,
    numbers: HashMap<Element, u32>,
}

impl Elements {
    /// The number of an element, a new one if it has none.
    pub(crate) fn number(&mut self, element: &Element) -> u32 {
        if let Some(&number) = self.numbers.get(element) {
            return number;
        }
        self.known.push(element.clone());
        // No page has billions of elements.
        let number = u32::try_from(self.known.len()).unwrap_or(u32::MAX);
        self.numbers.insert(element.clone(), number);
        number
    }

    pub(crate) fn get(&self, number: u32) -> Option<&Element> {
        self.known.get(usize::try_from(number).ok()?.checked_sub(1)?)
    }
}
