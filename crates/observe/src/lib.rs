//! What a model looks for in a state, and what a state prints into the conversation: only the
//! lines that changed, with keys and tokens masked.

mod diff;
mod pattern;
mod secrets;

pub use diff::tree_diff;
pub use pattern::{Pattern, TooSlow};
pub use secrets::{looks_like_token, mask_field_value, mask_secrets};
