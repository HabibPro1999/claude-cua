//! What an observation prints into the conversation: only the lines that changed, with
//! keys and tokens masked.

mod diff;
mod secrets;

pub use diff::tree_diff;
pub use secrets::{looks_like_token, mask_field_value, mask_secrets};
