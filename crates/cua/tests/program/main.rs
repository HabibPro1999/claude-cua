//! Tests of the program as it is started by an MCP client.

#![expect(clippy::unwrap_used, reason = "a step that fails is a failed test")]

mod calls;
mod client;
mod live;
