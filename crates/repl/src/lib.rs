//! A JavaScript session for code that a model writes.
//!
//! Top-level bindings stay from one call to the next, `await` works at the top level, and a
//! call that takes too long is stopped without losing the session. What the code can do to
//! the outside world is up to the [`Host`].

mod engine;
mod files;
mod inspect;
mod output;
mod rewrite;
mod session;
mod url;

pub use output::{Item, Output};
pub use session::{Host, HostFuture, Reply, Session, SessionError};
