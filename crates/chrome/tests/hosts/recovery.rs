//! A lost debugger, a tab that left the session, and tabs of other sessions.

use crate::host::{Directory, Host, SESSION};
use serde_json::{Value, json};
use std::{fs, time::Duration};

const TAB: i64 = 7;
/// No process has this id.
const OVER: &str = "claude-cua-20260101000000-2000000000";
const CLAIMS: [&str; 3] = ["claimUserTab", "getTabs", "finalizeTabs"];

fn running() -> String {
    format!("claude-cua-20260101000000-{}", std::process::id())
}

fn start(directory: &Directory) -> Host {
    Host::start(directory, "host.sock", "none", &[json!({ "id": TAB, "title": "Inbox", "url": "https://mail.example/" })], 8)
}

/// Wait until something is so that happens in the background.
async fn eventually(is_so: impl Fn() -> bool) {
    for _ in 0..200 {
        if is_so() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(is_so(), "it did not happen in time");
}

#[tokio::test]
async fn a_debugger_that_went_away_is_attached_again() {
    let directory = Directory::new("debugger");
    let host = start(&directory);
    let tab = directory.chrome(vec![], None).bind(TAB, None);
    let command = async || tab.raw(None, "Test.command", json!({ "some": 1 })).await;
    command().await.unwrap();
    host.fail_next("Test.command", "Debugger unattached");
    assert_eq!(command().await.unwrap(), json!({ "ok": true }));
    let expected = ["attach", "Test.command", "Test.command", "attach", "Test.command"];
    assert_eq!(host.methods(&["attach", "Test.command"]), expected);
    let last = &host.calls(&["Test.command"])[2].params;
    assert_eq!((&last["target"], &last["commandParams"]), (&json!({ "tabId": TAB }), &json!({ "some": 1 })));
    // What was turned on is off after that, and is turned on again.
    command().await.unwrap();
    assert_eq!(host.methods(&["Page.enable"]).len(), 2);
}

#[tokio::test]
async fn a_tab_that_left_the_session_is_claimed_again() {
    let directory = Directory::new("left");
    let host = start(&directory);
    let tab = directory.chrome(vec![], None).bind(TAB, None);
    host.fail_next("attach", &format!("Tab {TAB} is not part of browser session {SESSION}"));
    tab.raw(None, "Test.command", json!({})).await.unwrap();
    assert_eq!(host.methods(&["attach", "claimUserTab", "Test.command"]), ["attach", "claimUserTab", "attach", "Test.command"]);
}

#[tokio::test]
async fn a_tab_of_a_session_that_is_over_is_taken_and_nothing_is_closed() {
    let directory = Directory::new("over");
    let host = start(&directory);
    host.give(TAB, OVER);
    directory.chrome(vec![], None).claim_tab(TAB, false).await.unwrap();
    assert_eq!(host.owner(TAB).as_deref(), Some(SESSION));
    let calls = host.calls(&CLAIMS);
    let calls: Vec<_> = calls.iter().filter(|call| call.method != "getTabs" || call.params["session_id"] == OVER).collect();
    assert_eq!(calls.iter().map(|call| &*call.method).collect::<Vec<_>>(), ["claimUserTab", "getTabs", "finalizeTabs", "claimUserTab"]);
    assert_eq!(calls[2].params["session_id"], OVER);
    assert_eq!(calls[2].params["keep"], json!([{ "tabId": TAB, "status": "deliverable" }]));
}

#[tokio::test]
async fn a_tab_of_a_running_session_is_taken_only_on_demand() {
    let directory = Directory::new("running");
    let host = start(&directory);
    host.give(TAB, &running());
    let chrome = directory.chrome(vec![], None);
    let error = chrome.claim_tab(TAB, false).await.unwrap_err().to_string();
    assert!(error.contains("in use by another running session") && error.contains("takeover: true"), "{error}");
    assert_eq!(host.owner(TAB), Some(running()));
    chrome.claim_tab(TAB, true).await.unwrap();
    assert_eq!(host.owner(TAB).as_deref(), Some(SESSION));
}

#[tokio::test]
async fn an_answer_in_many_pieces_is_read_whole() {
    let directory = Directory::new("pieces");
    let _host = start(&directory);
    let tab = directory.chrome(vec![], None).bind(TAB, None);
    let large = tab.raw(None, "Test.large", json!({})).await.unwrap();
    assert_eq!(large["text"].as_str().map(str::len), Some(300_000));
    // The next answer begins where it should.
    assert_eq!(tab.raw(None, "Test.command", json!({})).await.unwrap(), json!({ "ok": true }));
}

#[tokio::test]
async fn what_a_killed_session_left_is_closed_except_what_it_keeps() {
    let directory = Directory::new("sweep");
    let records = directory.path("sessions");
    let record = |session: &str| records.join(format!("{session}.json"));
    fs::create_dir_all(&records).unwrap();
    fs::write(record(OVER), json!({ "keep": { "7": "handoff", "999": "deliverable" } }).to_string()).unwrap();
    fs::write(record(&running()), json!({ "keep": {} }).to_string()).unwrap();
    let host = start(&directory);
    host.give(TAB, OVER);

    let chrome = directory.chrome(vec![], Some(records.clone()));
    chrome.create_tab(None).await.unwrap();
    assert!(record(SESSION).exists());
    eventually(|| !record(OVER).exists()).await;
    let ends = host.calls(&["finalizeTabs"]);
    assert_eq!(ends.len(), 1);
    // Only a tab that the session still holds is named, with the reason to keep it.
    let expected: Value = json!([{ "tabId": TAB, "status": "handoff" }]);
    assert_eq!((&ends[0].params["session_id"], &ends[0].params["keep"]), (&json!(OVER), &expected));
    assert!(record(&running()).exists());

    chrome.finalize([]).await;
    assert!(!record(SESSION).exists(), "a session that ends well leaves nothing behind");
}
