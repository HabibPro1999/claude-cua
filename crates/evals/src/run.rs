//! One task, done by a Claude Code of its own.

use crate::task::Task;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    error::Error,
    fmt, fs,
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{process::Command, time::timeout};

const PATIENCE: Duration = Duration::from_mins(7);

/// A line of the server's call log.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Call {
    ms: u64,
    out_chars: usize,
    images: usize,
    sleeps: usize,
    evaluates: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    code: String,
}

/// What `claude --output-format json` prints.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Answer {
    result: String,
    is_error: bool,
    num_turns: usize,
    #[serde(rename = "total_cost_usd")]
    cost: f64,
}

/// How a task went.
#[derive(Debug, Serialize)]
pub(crate) struct Outcome {
    pub task: &'static str,
    pub passed: bool,
    seconds: u64,
    budget: usize,
    answer: Answer,
    pub calls: Vec<Call>,
}

/// What the runs have in common.
#[derive(Debug)]
pub(crate) struct Setting<'a> {
    /// The claude-cua that is measured.
    pub program: &'a Path,
    pub model: Option<&'a str>,
    /// The address of the test pages.
    pub site: &'a str,
    /// Where the sessions are recorded. Claude Code can end a server before it closes its tabs,
    /// and then the next run does that.
    pub sessions: &'a Path,
}

impl Setting<'_> {
    pub(crate) async fn run(&self, task: &Task) -> Result<Outcome, Box<dyn Error>> {
        let work = tempfile::tempdir()?;
        let config = work.path().join("mcp.json");
        let environment = json!({
            "CLAUDE_CUA_LOG_DIR": work.path(), "CLAUDE_CUA_LOG_CODE": "1",
            "CLAUDE_CUA_NOTES_DIR": work.path().join("notes"), "CLAUDE_CUA_STATE_DIR": self.sessions,
        });
        let server = json!({ "command": self.program, "args": ["mcp"], "env": environment });
        fs::write(&config, json!({ "mcpServers": { "cua": server } }).to_string())?;
        let directory = work.path().join("empty");
        fs::create_dir(&directory)?;

        let mut claude = Command::new("claude");
        claude.arg("-p").arg(task.prompt.replace("{site}", self.site)).args(["--output-format", "json", "--strict-mcp-config"]);
        claude.arg("--mcp-config").arg(&config);
        claude.args(self.model.iter().flat_map(|model| ["--model", model]));
        claude.args(["--allowedTools", "mcp__cua__js", "mcp__cua__js_reset", "Skill", "Read", "Glob", "Grep"]);
        claude.current_dir(directory).stdin(Stdio::null()).kill_on_drop(true);

        let started = Instant::now();
        let output = timeout(PATIENCE, claude.output()).await??;
        let seconds = started.elapsed().as_secs();
        let answer: Answer = serde_json::from_slice(&output.stdout).map_err(|error| {
            format!("claude: {error}: {}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
        })?;
        // There is no log when Claude has made no call.
        let log = fs::read_to_string(work.path().join("calls.jsonl")).unwrap_or_default();
        let calls = log.lines().map(serde_json::from_str).collect::<Result<_, _>>()?;
        let passed = !answer.is_error && task.accepts(&answer.result);
        Ok(Outcome { task: task.id, passed, seconds, budget: task.budget, answer, calls })
    }

    /// Clean up after the last run, as every session does after others.
    pub(crate) async fn clean_up(&self) -> Result<(), Box<dyn Error>> {
        let code =
            "var last = await cua.createBrowserTab('chrome', 'about:blank', { emit: false }); await cua.sleep(3000); await last.close()";
        let mut program = Command::new(self.program);
        program.args(["js", code]).env("CLAUDE_CUA_STATE_DIR", self.sessions).env("CLAUDE_CUA_LOG", "0").env("CLAUDE_CUA_NOTES", "0");
        program.stdout(Stdio::null()).kill_on_drop(true);
        timeout(Duration::from_mins(1), program.status()).await??;
        Ok(())
    }
}

/// The sums of several runs, or the numbers of one.
#[derive(Debug)]
pub(crate) struct Totals {
    calls: usize,
    budget: usize,
    out_chars: usize,
    images: usize,
    errors: usize,
    sleeps: usize,
    evaluates: usize,
    turns: usize,
    seconds: u64,
    cost: f64,
}

impl Totals {
    pub(crate) fn of(outcomes: &[Outcome]) -> Self {
        let calls = || outcomes.iter().flat_map(|outcome| &outcome.calls);
        Self {
            calls: calls().count(),
            budget: outcomes.iter().map(|outcome| outcome.budget).sum(),
            out_chars: calls().map(|call| call.out_chars).sum(),
            images: calls().map(|call| call.images).sum(),
            errors: calls().filter(|call| call.error.is_some()).count(),
            sleeps: calls().map(|call| call.sleeps).sum(),
            evaluates: calls().map(|call| call.evaluates).sum(),
            turns: outcomes.iter().map(|outcome| outcome.answer.num_turns).sum(),
            seconds: outcomes.iter().map(|outcome| outcome.seconds).sum(),
            cost: outcomes.iter().map(|outcome| outcome.answer.cost).sum(),
        }
    }
}

impl fmt::Display for Totals {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { calls, budget, out_chars, images, errors, sleeps, evaluates, turns, seconds, cost } = self;
        write!(f, "{seconds} s, {turns} turns, {calls} js calls (budget {budget}), {out_chars} characters and {images} images printed, ")?;
        write!(f, "{errors} errors, {sleeps} sleeps, {evaluates} evaluates, ${cost:.2}")
    }
}

/// The answer and the calls, for a look at what happened.
impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "  answer: {}", self.answer.result)?;
        for Call { ms, out_chars, error, code, .. } in &self.calls {
            write!(
                f,
                "\n  js ({ms} ms, {out_chars} characters{}{}): {code}",
                if error.is_some() { ", " } else { "" },
                error.as_deref().unwrap_or_default()
            )?;
        }
        Ok(())
    }
}
