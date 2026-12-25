//! The crate against scripted native hosts: which profile is meant, whose tab it is, and what
//! happens when a tab, a debugger or a whole session is lost.

#![expect(clippy::unwrap_used, reason = "a step that fails is a failed test")]

mod host;
mod profiles;
mod recovery;
