//! Tests of the program as it is started by an MCP client.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a step that fails is a failed test")]

mod browser;
mod calls;
mod client;
mod live;
mod live_mac;
mod step;
mod user;
