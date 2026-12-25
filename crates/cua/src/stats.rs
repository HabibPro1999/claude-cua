//! A summary of the log: whether calls got faster, print less and fail less often.

use jiff::{SignedDuration, Timestamp};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    path::Path,
};

/// How many sites and errors are named.
const NAMED: usize = 8;
const MAX_ERROR: usize = 90;

/// What is read of a line. The counts are missing in old lines.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Entry {
    ts: Timestamp,
    session: String,
    ms: u64,
    out_chars: usize,
    images: usize,
    error: Option<String>,
    stopped: bool,
    sleeps: usize,
    sleep_ms: u64,
    evaluates: usize,
    coord_clicks: usize,
    waits: usize,
    hosts: Vec<String>,
    apps: Vec<String>,
}

/// The numbers of many calls. The names are those of the earlier JavaScript version.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Summary {
    calls: usize,
    sessions: usize,
    seconds: u64,
    median_ms: u64,
    p90_ms: u64,
    out_chars: usize,
    median_out_chars: usize,
    p90_out_chars: usize,
    images: usize,
    errors: usize,
    stopped: usize,
    calls_with_sleep: usize,
    sleep_seconds: u64,
    calls_with_evaluate: usize,
    coord_clicks: usize,
    waits: usize,
    top_errors: Vec<(String, usize)>,
    top_hosts: Vec<(String, usize)>,
    top_apps: Vec<(String, usize)>,
}

/// The calls in a log and in the one before it, of the last days or all of them.
fn read(file: &Path, days: Option<u32>) -> Vec<Entry> {
    let since = days.map(|days| Timestamp::now() - SignedDuration::from_hours(i64::from(days) * 24));
    let logs = [file.with_added_extension("1"), file.to_owned()].map(|file| fs::read_to_string(file).unwrap_or_default());
    // A line that is no entry was not written to its end.
    let entries = logs.iter().flat_map(|log| log.lines()).filter_map(|line| serde_json::from_str::<Entry>(line).ok());
    entries.filter(|entry| since.is_none_or(|since| entry.ts >= since)).collect()
}

/// The value below which this many percent of the others are.
fn percentile<T: Copy + Default + Ord>(values: impl Iterator<Item = T>, percent: usize) -> T {
    let mut values: Vec<_> = values.collect();
    values.sort_unstable();
    values.get(values.len() * percent / 100).copied().unwrap_or_default()
}

/// The most frequent ones first.
fn most_frequent(names: impl Iterator<Item = String>) -> Vec<(String, usize)> {
    let mut counts = BTreeMap::new();
    for name in names {
        *counts.entry(name).or_default() += 1;
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by_key(|(_, count)| Reverse(*count));
    counts.truncate(NAMED);
    counts
}

/// The same for errors that differ only in their numbers.
fn without_numbers(error: &str) -> String {
    let error = Regex::new(r"\d+").map_or_else(|_| error.into(), |number| number.replace_all(error, "N"));
    error.chars().take(MAX_ERROR).collect()
}

impl Summary {
    pub(crate) fn of(file: &Path, days: Option<u32>) -> Self {
        Self::new(&read(file, days))
    }

    fn new(entries: &[Entry]) -> Self {
        let sum = |value: fn(&Entry) -> usize| entries.iter().map(value).sum::<usize>();
        let sum_ms = |value: fn(&Entry) -> u64| entries.iter().map(value).sum::<u64>();
        let count = |is_so: fn(&Entry) -> bool| entries.iter().filter(|entry| is_so(entry)).count();
        Self {
            calls: entries.len(),
            sessions: entries.iter().map(|entry| &entry.session).collect::<BTreeSet<_>>().len(),
            seconds: sum_ms(|entry| entry.ms) / 1000,
            median_ms: percentile(entries.iter().map(|entry| entry.ms), 50),
            p90_ms: percentile(entries.iter().map(|entry| entry.ms), 90),
            out_chars: sum(|entry| entry.out_chars),
            median_out_chars: percentile(entries.iter().map(|entry| entry.out_chars), 50),
            p90_out_chars: percentile(entries.iter().map(|entry| entry.out_chars), 90),
            images: sum(|entry| entry.images),
            errors: count(|entry| entry.error.is_some()),
            stopped: count(|entry| entry.stopped),
            calls_with_sleep: count(|entry| entry.sleeps > 0),
            sleep_seconds: sum_ms(|entry| entry.sleep_ms) / 1000,
            calls_with_evaluate: count(|entry| entry.evaluates > 0),
            coord_clicks: sum(|entry| entry.coord_clicks),
            waits: sum(|entry| entry.waits),
            top_errors: most_frequent(entries.iter().filter_map(|entry| entry.error.as_deref()).map(without_numbers)),
            top_hosts: most_frequent(entries.iter().flat_map(|entry| entry.hosts.clone())),
            top_apps: most_frequent(entries.iter().flat_map(|entry| entry.apps.clone())),
        }
    }

    fn percent(&self, calls: usize) -> usize {
        (calls * 100 + self.calls / 2).checked_div(self.calls).unwrap_or_default()
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.calls == 0 {
            return f.write_str("No calls");
        }
        let names =
            |names: &[(String, usize)]| names.iter().map(|(name, count)| format!("{name} ({count})")).collect::<Vec<_>>().join(", ");
        writeln!(f, "{} js calls in {} sessions", self.calls, self.sessions)?;
        writeln!(f, "Time: {} s in all; per call median {} ms, 90% under {} ms", self.seconds, self.median_ms, self.p90_ms)?;
        writeln!(
            f,
            "Output: {} characters in all (about {} tokens); per call median {}, 90% under {}; {} images",
            self.out_chars,
            self.out_chars / 4,
            self.median_out_chars,
            self.p90_out_chars,
            self.images
        )?;
        let errors = self.percent(self.errors);
        writeln!(f, "Errors: {} calls ({errors}%); stopped at the timeout or by the user: {}", self.errors, self.stopped)?;
        let sleeping = self.percent(self.calls_with_sleep);
        writeln!(f, "Sleeping: {} calls ({sleeping}%) use cua.sleep, {} s in all", self.calls_with_sleep, self.sleep_seconds)?;
        write!(
            f,
            "Reading around the API: {} calls ({}%) use evaluate; {} coordinate clicks; {} waits",
            self.calls_with_evaluate,
            self.percent(self.calls_with_evaluate),
            self.coord_clicks,
            self.waits
        )?;
        if !self.top_hosts.is_empty() {
            write!(f, "\nSites: {}", names(&self.top_hosts))?;
        }
        if !self.top_apps.is_empty() {
            write!(f, "\nApps: {}", names(&self.top_apps))?;
        }
        if !self.top_errors.is_empty() {
            f.write_str("\nMost frequent errors:")?;
        }
        self.top_errors.iter().try_for_each(|(error, count)| write!(f, "\n  {count}×  {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::Summary;
    use serde_json::json;
    use std::fs;

    #[test]
    fn calls_are_summed_up() {
        let file = std::env::temp_dir().join(format!("claude-cua-stats-{}.jsonl", std::process::id()));
        assert_eq!(Summary::of(&file, None).to_string(), "No calls");
        let old = json!({ "ts": "2020-01-01T00:00:00.000Z", "session": "a", "ms": 100, "outChars": 40, "error": "Error: No tab 12" });
        let new = json!({
            "ts": jiff::Timestamp::now().to_string(), "session": "b", "ms": 3000, "outChars": 4000, "error": "Error: No tab 7", "stopped": true,
            "sleeps": 1, "sleepMs": 2000, "evaluates": 2, "coordClicks": 1, "waits": 3, "images": 1, "hosts": ["b.example"], "apps": ["editor"],
        });
        fs::write(file.with_added_extension("1"), format!("{old}\n")).unwrap();
        fs::write(&file, format!("{new}\n{{\"ts\": \"cut of")).unwrap();
        let (all, recent) = (Summary::of(&file, None), Summary::of(&file, Some(1)));
        fs::remove_file(&file).unwrap();
        fs::remove_file(file.with_added_extension("1")).unwrap();

        assert_eq!((all.calls, all.sessions, all.seconds, all.errors, all.p90_ms), (2, 2, 3, 2, 3000));
        assert_eq!((recent.calls, recent.median_ms, recent.sleep_seconds), (1, 3000, 2));
        let text = all.to_string();
        assert!(text.starts_with("2 js calls in 2 sessions\nTime: 3 s in all"), "{text}");
        assert!(text.contains("Sleeping: 1 calls (50%)") && text.contains("Sites: b.example (1)\nApps: editor (1)\n"), "{text}");
        assert!(text.ends_with("\n  2×  Error: No tab N"), "errors that differ in a number are the same: {text}");
        assert_eq!(serde_json::to_value(&all).unwrap()["topErrors"], json!([["Error: No tab N", 2]]));
    }
}
