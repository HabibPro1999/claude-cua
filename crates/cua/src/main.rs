//! claude-cua: computer use for Claude Code.
//!
//! One MCP server with one tool, a JavaScript session with a `cua` global. The code runs in
//! [`cua_repl`], and what it asks for happens in [`cua_desktop`], [`cua_mac`] and [`cua_chrome`].

mod action;
mod api;
mod apps;
mod call_log;
mod desktop;
mod doctor;
mod host;
mod notes;
mod places;
mod search;
mod server;
mod skill;
mod stats;
mod tabs;

use clap::{Parser, Subcommand};
use cua_repl::{Item, Session};
use host::Host;
use notes::Notes;
use stats::Summary;
use std::{
    error::Error,
    fmt::Display,
    io::{self, Write as _},
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};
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
    /// Check the desktop and the connection to Chrome
    Doctor,
    /// Tell Claude Code when and how to use this: copy the cua skill
    InstallSkill {
        /// Where to, instead of ~/.claude/skills/cua
        directory: Option<PathBuf>,
    },
    /// List the notes about sites and apps, and where learned ones are kept
    Notes,
    /// Sum up the logged js calls: time, output, errors, sleeping
    Stats {
        /// Only the last days
        #[arg(long)]
        days: Option<u32>,
        /// As JSON
        #[arg(long)]
        json: bool,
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
        Command::Doctor => {
            let host = Host::new(&host::session_id());
            let report = host.examine().await;
            host.close().await;
            print(&report)?;
            Ok(if report.is_good() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
        }
        Command::InstallSkill { directory } => {
            print(&skill::install(directory)?)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Notes => {
            print(&list_of_notes())?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Stats { days, json } => {
            let file = call_log::file().ok_or("there is no home directory; set CLAUDE_CUA_LOG_DIR")?;
            let summary = Summary::of(&file, days);
            if json {
                print(&serde_json::to_string_pretty(&summary)?)?;
            } else {
                let calls = days.map_or_else(|| "All calls".to_owned(), |days| format!("The last {days} days"));
                print(&format!("{calls} ({})\n{summary}", file.display()))?;
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Version => {
            print(&env!("CARGO_PKG_VERSION"))?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Print a line. A reader that has seen enough, such as `head`, is no problem.
fn print(text: &dyn Display) -> io::Result<()> {
    match writeln!(io::stdout(), "{text}") {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        written => written,
    }
}

fn list_of_notes() -> String {
    let notes = Notes::from_environment();
    let mut lines: Vec<_> = notes.list().iter().map(ToString::to_string).collect();
    lines.push(match notes.directory() {
        Some(directory) => format!("Learned notes are kept in {}", directory.display()),
        None => "Notes are turned off (CLAUDE_CUA_NOTES=0).".to_owned(),
    });
    lines.join("\n")
}

async fn run_once(code: &str, limit: Duration) -> Result<ExitCode, Box<dyn Error>> {
    let host = Host::new(&host::session_id());
    let output = Session::start(host.clone()).await?.run(code, limit, CancellationToken::new()).await;
    host.close().await;
    let output = output?;
    for item in &output.items {
        match item {
            Item::Text(text) => print(text)?,
            Item::Image { data, media_type } => {
                print(&format!("[{media_type}, {} KB. getScreenshot({{ path }}) saves it]", data.len() / 4 * 3 / 1024))?;
            }
        }
    }
    Ok(if output.is_error { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}
