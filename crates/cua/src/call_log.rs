//! One line per js call in a local file, so that speed can be measured: how long calls take,
//! how much they print, how often they fail, and how much of the time is sleeping.
//!
//! A line holds numbers and names, and no code and no page content, unless
//! `CLAUDE_CUA_LOG_CODE=1` asks for the code.

use cua_repl::{Item, Output};
use jiff::Timestamp;
use regex::Regex;
use serde::Serialize;
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};

const MAX_BYTES: u64 = 5 * 1024 * 1024;
const MAX_ERROR: usize = 160;

#[expect(clippy::expect_used, reason = "the patterns are constants that a test compiles")]
fn pattern(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

struct Patterns {
    sleep: Regex,
    slept: Regex,
    evaluate: Regex,
    at_point: Regex,
    wait: Regex,
    state: Regex,
    screenshot: Regex,
    error: Regex,
    stopped: Regex,
    host: Regex,
    app: Regex,
}

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| Patterns {
    sleep: pattern(r"cua\.sleep\("),
    slept: pattern(r"cua\.sleep\(\s*(\d[\d_]*)\s*\)"),
    evaluate: pattern(r"\.evaluate\("),
    at_point: pattern(r"\.(?:click|hover|drag)\(\s*\["),
    wait: pattern(r"\.waitFor\w*\("),
    state: pattern(r"\.getAXState\("),
    screenshot: pattern(r"\.getScreenshot\("),
    error: pattern(r"(?m)^\w*Error.*"),
    stopped: pattern(r"This js call was stopped|timed out after|js call cancelled"),
    host: pattern(r#"(?m)^Tab \d+ ".*?" https?://([^\s/]+)"#),
    app: pattern(r"(?m)^Window: .*, App: (.+)\.$"),
});

/// One call. The names are those of the earlier JavaScript version, whose files go on.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Call<'a> {
    ts: String,
    session: &'a str,
    ms: u128,
    timeout_ms: u128,
    code_chars: usize,
    out_chars: usize,
    images: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    stopped: bool,
    sleeps: usize,
    sleep_ms: u64,
    evaluates: usize,
    coord_clicks: usize,
    waits: usize,
    states: usize,
    screenshots: usize,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    hosts: BTreeSet<&'a str>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    apps: BTreeSet<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'a str>,
}

/// The first line that reads like an error, else the last one.
fn error_of(text: &str) -> String {
    let line = PATTERNS.error.find(text).map_or_else(|| text.lines().last().unwrap_or_default(), |error| error.as_str());
    line.chars().take(MAX_ERROR).collect()
}

fn names<'a>(pattern: &Regex, text: &'a str) -> BTreeSet<&'a str> {
    pattern.captures_iter(text).filter_map(|found| found.get(1)).map(|name| name.as_str()).collect()
}

/// Where calls are written to.
#[derive(Debug)]
pub(crate) struct CallLog {
    file: PathBuf,
    with_code: bool,
    session: String,
}

impl CallLog {
    /// The log that the environment asks for: none with `CLAUDE_CUA_LOG=0`.
    pub(crate) fn from_environment() -> Option<Self> {
        let variable = |name| env::var_os(name).filter(|value| !value.is_empty());
        if variable("CLAUDE_CUA_LOG").is_some_and(|value| value == "0") {
            return None;
        }
        let directory = variable("CLAUDE_CUA_LOG_DIR").map(PathBuf::from).or_else(|| {
            let config = variable("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(env::home_dir()?.join(".config")))?;
            Some(config.join("claude-cua/log"))
        })?;
        Some(Self {
            file: directory.join("calls.jsonl"),
            with_code: variable("CLAUDE_CUA_LOG_CODE").is_some_and(|value| value == "1"),
            session: format!("claude-cua-{}-{}", Timestamp::now().strftime("%Y%m%d%H%M%S"), std::process::id()),
        })
    }

    /// Write one line about a call. A log that cannot be written does not fail the call.
    pub(crate) fn record(&self, code: &str, output: &Output, took: Duration, limit: Duration) {
        let text = output.text();
        let call = self.describe(code, output, &text, took, limit);
        let _ = serde_json::to_vec(&call).map_err(io::Error::from).and_then(|line| append(&self.file, line));
    }

    fn describe<'a>(&'a self, code: &'a str, output: &Output, text: &'a str, took: Duration, limit: Duration) -> Call<'a> {
        let used = |pattern: &Regex| pattern.find_iter(code).count();
        let slept = PATTERNS.slept.captures_iter(code).filter_map(|found| found[1].replace('_', "").parse::<u64>().ok());
        Call {
            ts: format!("{:.3}", Timestamp::now()),
            session: &self.session,
            ms: took.as_millis(),
            timeout_ms: limit.as_millis(),
            code_chars: code.chars().count(),
            out_chars: text.chars().count(),
            images: output.items.iter().filter(|item| matches!(item, Item::Image { .. })).count(),
            error: output.is_error.then(|| error_of(text)),
            stopped: PATTERNS.stopped.is_match(text),
            sleeps: used(&PATTERNS.sleep),
            sleep_ms: slept.sum(),
            evaluates: used(&PATTERNS.evaluate),
            coord_clicks: used(&PATTERNS.at_point),
            waits: used(&PATTERNS.wait),
            states: used(&PATTERNS.state),
            screenshots: used(&PATTERNS.screenshot),
            hosts: names(&PATTERNS.host, text),
            apps: names(&PATTERNS.app, text),
            code: self.with_code.then_some(code),
        }
    }
}

fn append(file: &Path, mut line: Vec<u8>) -> io::Result<()> {
    if let Some(directory) = file.parent() {
        fs::create_dir_all(directory)?;
    }
    if fs::metadata(file).is_ok_and(|file| file.len() > MAX_BYTES) {
        fs::rename(file, file.with_added_extension("1"))?;
    }
    line.push(b'\n');
    // One write, because several sessions share the file.
    fs::OpenOptions::new().create(true).append(true).open(file)?.write_all(&line)
}

#[cfg(test)]
mod tests {
    use super::CallLog;
    use cua_repl::{Item, Output};
    use serde_json::{Value, json};
    use std::{path::PathBuf, time::Duration};

    fn described(code: &str, text: &str, is_error: bool, with_code: bool) -> Value {
        let log = CallLog { file: PathBuf::new(), with_code, session: "test".into() };
        let output = Output { items: vec![Item::Text(text.into())], is_error };
        let call = log.describe(code, &output, text, Duration::from_millis(12), Duration::from_mins(1));
        serde_json::to_value(call).unwrap()
    }

    #[test]
    fn a_line_holds_numbers_and_names() {
        let code = "await cua.sleep(1_500); await cua.sleep(ms); await app.click([1, 2]); await app.getAXState()";
        let text = "Hyprland editor [focused]\nWindow: \"private\", App: editor.\n0 frame";
        let mut call = described(code, text, false, false);
        assert!(!call.to_string().contains("private"));
        let ts = call.as_object_mut().unwrap().remove("ts").unwrap();
        assert_eq!(ts.as_str().map(str::len), Some("2026-01-01T00:00:00.000Z".len()));
        let expected = json!({
            "session": "test", "ms": 12, "timeoutMs": 60000, "codeChars": code.len(), "outChars": text.len(), "images": 0, "sleeps": 2,
            "sleepMs": 1500, "evaluates": 0, "coordClicks": 1, "waits": 0, "states": 1, "screenshots": 0, "apps": ["editor"]
        });
        assert_eq!(call, expected);
    }

    #[test]
    fn an_error_is_kept_short_and_code_is_kept_on_request() {
        let text = format!("printed\nTypeError: {}\nmore", "x".repeat(300));
        let call = described("1", &text, true, true);
        assert_eq!(call["error"].as_str().map(str::len), Some(160));
        assert!(call["error"].as_str().unwrap().starts_with("TypeError: x") && call["code"] == "1");
        assert_eq!(described("1", "Error: js execution timed out after 5 ms.", true, false)["stopped"], true);
    }
}
