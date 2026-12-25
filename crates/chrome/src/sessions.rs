//! Sessions that hold tabs leave a small file, so that a later session can close the tabs of
//! one whose server was killed.

use crate::{Keep, TabId};
use rustix::{
    io::Errno,
    process::{Pid, test_kill_process},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

/// A file whose tabs were never found is of no use after this time.
const STALE: Duration = Duration::from_hours(7 * 24);

/// The tabs of a session that stay open when it ends.
pub(crate) type Kept = BTreeMap<TabId, Keep>;

#[derive(Debug, Default, Deserialize, Serialize)]
struct Record {
    keep: Kept,
}

/// A session that ended without closing its tabs.
#[derive(Debug)]
pub(crate) struct Ended {
    pub session: String,
    pub keep: Kept,
    file: PathBuf,
}

/// Whether the server of a session is gone. The id of a session ends with the process id of
/// its server; a session of another tool is taken to be running.
pub(crate) fn is_over(session: &str) -> bool {
    let Some((time, process)) = session.strip_prefix("claude-cua-").and_then(|rest| rest.split_once('-')) else { return false };
    if time.len() != 14 || !time.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    let process = process.parse().ok().and_then(Pid::from_raw);
    process.is_some_and(|process| test_kill_process(process) == Err(Errno::SRCH))
}

fn file_of(directory: &Path, session: &str) -> PathBuf {
    directory.join(format!("{session}.json"))
}

pub(crate) fn save(directory: &Path, session: &str, keep: &Kept) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    fs::write(file_of(directory, session), serde_json::to_vec(&Record { keep: keep.clone() })?)
}

pub(crate) fn forget(directory: &Path, session: &str) -> io::Result<()> {
    fs::remove_file(file_of(directory, session))
}

/// The recorded sessions that are over.
pub(crate) fn ended(directory: &Path) -> Vec<Ended> {
    let files = fs::read_dir(directory).into_iter().flatten().flatten().map(|entry| entry.path());
    let ended = files.filter_map(|file| {
        let session = file.file_name()?.to_str()?.strip_suffix(".json")?.to_owned();
        let record: Record = fs::read(&file).ok().and_then(|content| serde_json::from_slice(&content).ok()).unwrap_or_default();
        is_over(&session).then_some(Ended { session, keep: record.keep, file })
    });
    ended.collect()
}

impl Ended {
    /// Forget the session when its tabs are dealt with. Its tabs can also be in a profile that
    /// is not connected now: then a later session looks again, for some days.
    pub(crate) fn settle(self, is_done: bool) {
        let age = fs::metadata(&self.file).and_then(|file| file.modified()).ok().and_then(|time| time.elapsed().ok());
        if is_done || age.is_some_and(|age| age > STALE) {
            // Another session may have been faster.
            let _ = fs::remove_file(self.file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_over;

    #[test]
    fn a_session_is_over_when_its_process_is_gone() {
        // Process ids are far smaller.
        assert!(is_over("claude-cua-20260101000000-2000000000"));
        assert!(!is_over(&format!("claude-cua-20260101000000-{}", std::process::id())));
        assert!(!is_over("the-session-of-another-tool"));
        assert!(!is_over("claude-cua-tests-2000000000"));
    }
}
