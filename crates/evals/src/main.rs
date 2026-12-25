//! Evals: a real Claude Code does small tasks on the test pages, and on macOS in Calculator.
//!
//! Each task is graded from the answer, and measured from the call log of the server. This
//! needs Chrome with the Open Browser Use extension, and spends model tokens: about one short
//! conversation for each task.
//!
//! ```sh
//! cargo build --release && cargo run --release -p cua-evals -- --only read-table --show
//! ```

mod run;
mod task;

use clap::Parser;
use cua_testsite::Site;
use run::{Setting, Totals};
use serde_json::json;
use std::{env, error::Error, fs, path::PathBuf, process::ExitCode, slice};
use task::TASKS;

const RESULTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/results");

/// Let Claude Code do small tasks with claude-cua, and measure how it did them.
#[derive(Debug, Parser)]
struct Arguments {
    /// Only these tasks
    #[arg(long, value_delimiter = ',', value_parser = TASKS.map(|task| task.id))]
    only: Vec<String>,
    /// The model, instead of the default of Claude Code
    #[arg(long)]
    model: Option<String>,
    /// Print the answer and the calls of every task, and not only of those that failed
    #[arg(long)]
    show: bool,
    /// The claude-cua to measure, instead of the one that was built with this program
    #[arg(long)]
    program: Option<PathBuf>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<ExitCode, Box<dyn Error>> {
    let Arguments { only, model, show, program } = Arguments::parse();
    let program = program.map_or_else(|| env::current_exe().map(|own| own.with_file_name("claude-cua")), Ok)?;
    let program = fs::canonicalize(&program).map_err(|error| format!("{}: {error}. Run cargo build first", program.display()))?;
    let (site, sessions) = (Site::start().await?, tempfile::tempdir()?);
    let address = site.url();
    let setting = Setting { program: &program, model: model.as_deref(), site: &address, sessions: sessions.path() };

    let mut outcomes = Vec::new();
    for task in TASKS.iter().filter(|task| task.runs_here() && (only.is_empty() || only.iter().any(|id| id == task.id))) {
        let outcome = setting.run(task).await?;
        println!("{} {}: {}", if outcome.passed { "✔" } else { "✘" }, task.id, Totals::of(slice::from_ref(&outcome)));
        if show || !outcome.passed {
            println!("{outcome}");
        }
        outcomes.push(outcome);
    }
    setting.clean_up().await?;

    let passed = outcomes.iter().filter(|outcome| outcome.passed).count();
    println!("\n{passed} of {} passed: {}", outcomes.len(), Totals::of(&outcomes));
    fs::create_dir_all(RESULTS)?;
    let now = jiff::Timestamp::now();
    let file = PathBuf::from(RESULTS).join(format!("{now:.0}.json").replace(':', "-"));
    fs::write(&file, serde_json::to_string_pretty(&json!({ "date": now, "model": model, "results": outcomes }))?)?;
    println!("Results: {}", file.display());
    Ok(if passed == outcomes.len() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
