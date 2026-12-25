//! claude-cua: computer use for Claude Code.
//!
//! One MCP server with one tool, a JavaScript session with a `cua` global. The code runs in
//! [`cua_repl`], and what it asks for happens in [`cua_desktop`] and [`cua_chrome`].

mod action;
mod api;
mod apps;
mod call_log;
mod host;
mod search;
mod server;
mod tabs;

use clap::{Parser, Subcommand};
use cua_repl::{Item, Session};
use host::Host;
use std::{error::Error, io, process::ExitCode, time::Duration};
use tokio_util::sync::CancellationToken;

/// Computer use for Claude Code: desktop apps and the user's own Chrome.
#[derive(Debug, Parser)]
#[command(name = "claude-cua", version, after_help = "Add it to Claude Code:\n  claude mcp add --scope user cua -- claude-cua")]
struct Arguments {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Serve MCP on standard input and output (the default)
    Mcp,
    /// Run JavaScript once with the cua API and print the result
    Js {
        /// The code, or "-" to read it from standard input
        code: String,
        /// How long it may run
        #[arg(long, default_value_t = server::DEFAULT_TIMEOUT_MS)]
        timeout_ms: u64,
    },
    /// Print the version
    Version,
}

// One thread keeps the calls in the order in which they arrive.
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<ExitCode, Box<dyn Error>> {
    match Arguments::parse().command.unwrap_or(Command::Mcp) {
        Command::Mcp => server::serve().await.map(|()| ExitCode::SUCCESS),
        Command::Js { code, timeout_ms } => {
            let code = if code == "-" { io::read_to_string(io::stdin())? } else { code };
            run_once(&code, Duration::from_millis(timeout_ms)).await
        }
        Command::Version => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            Ok(ExitCode::SUCCESS)
        }
    }
}

async fn run_once(code: &str, limit: Duration) -> Result<ExitCode, Box<dyn Error>> {
    let host = Host::new(&host::session_id());
    let output = Session::start(host.clone()).await?.run(code, limit, CancellationToken::new()).await;
    host.close().await;
    let output = output?;
    for item in &output.items {
        match item {
            Item::Text(text) => println!("{text}"),
            Item::Image { data, media_type } => {
                println!("[{media_type}, {} KB. getScreenshot({{ path }}) saves it]", data.len() / 4 * 3 / 1024);
            }
        }
    }
    Ok(if output.is_error { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}
