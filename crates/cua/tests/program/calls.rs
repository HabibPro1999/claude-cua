//! The program as an MCP client sees it. No desktop is needed.

use crate::client::{Client, text};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, time::Instant};

/// A directory that goes away with the test.
struct Directory(PathBuf);

impl Directory {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("claude-cua-{name}-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn it_offers_two_tools() {
    let mut client = Client::start(None, &[]).await;
    let answer = client.request("tools/list", json!({})).await;
    let tools = answer["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect::<Vec<_>>(), ["js", "js_reset"]);
    let js = &tools[0];
    assert!(js["description"].as_str().unwrap().contains("cua.getApp"));
    assert_eq!(js["annotations"]["destructiveHint"], true);
    let schema = &js["inputSchema"];
    assert_eq!((&schema["required"], &schema["additionalProperties"]), (&json!(["code"]), &json!(false)));
    assert_eq!(schema["properties"]["timeout_ms"]["maximum"], 600_000);
    assert_eq!(tools[1]["annotations"]["readOnlyHint"], true);
    assert!(client.leave().await);
}

#[tokio::test]
async fn calls_share_a_session_and_run_in_order() {
    let mut client = Client::start(None, &[]).await;
    let ids = [
        client.ask_js("const steps = ['a']; await cua.sleep(40); steps.push('b')").await,
        client.ask_js("steps.push('c'); steps.join()").await,
        client.ask("tools/call", json!({ "name": "js_reset", "arguments": {} })).await,
        client.ask_js("typeof steps").await,
    ];
    let mut answers = Vec::new();
    for id in ids {
        let answer = client.receive().await;
        assert_eq!(answer["id"], id);
        answers.push(text(&answer).0);
    }
    assert_eq!(answers[1], "a,b,c");
    assert_eq!(answers[3], "undefined");
}

#[tokio::test]
async fn a_cancelled_call_is_stopped_and_gets_no_answer() {
    let mut client = Client::start(None, &[]).await;
    client.js("var log = []").await;
    let started = Instant::now();
    let running = client.ask_js("log.push('running'); await cua.sleep(60000); log.push('late')").await;
    let waiting = client.ask_js("log.push('waiting')").await;
    // The call has to be running before it is cancelled.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    client.cancel(waiting).await;
    client.cancel(running).await;
    // The next message answers this call, and not the cancelled ones.
    assert_eq!(client.js("log.join()").await, "running");
    assert!(started.elapsed().as_secs() < 5);
}

#[tokio::test]
async fn a_call_that_takes_too_long_is_stopped() {
    let mut client = Client::start(None, &[]).await;
    let call = json!({ "name": "js", "arguments": { "code": "var kept = 1; for (;;) {}", "timeout_ms": 100 } });
    let answer = client.request("tools/call", call).await;
    assert_eq!(
        text(&answer),
        ("Error: js execution timed out after 100 ms. The running code was stopped; bindings are kept.".to_owned(), true)
    );
    assert_eq!(client.js("kept").await, "1");
}

#[tokio::test]
async fn wrong_calls_say_what_is_wrong() {
    let mut client = Client::start(None, &[]).await;
    for (call, message) in [
        (json!({ "name": "js", "arguments": { "code": "  " } }), "non-empty"),
        (json!({ "name": "js", "arguments": {} }), "missing field `code`"),
        (json!({ "name": "js", "arguments": { "code": "1", "timeout": 5 } }), "unknown field `timeout`"),
        (json!({ "name": "python", "arguments": {} }), "tool not found"),
    ] {
        let answer = client.request("tools/call", call).await;
        assert!(answer.to_string().contains(message), "{answer}");
    }
    assert!(client.error("cua.waitForTimeout(5)").await.contains("cua.waitForTimeout does not exist. Use cua.sleep(ms)."));
    assert!(client.error("cua.listApp()").await.contains("Did you mean cua.listApps()?"));
    assert!(client.error("cua.getTab(1)").await.contains("Chrome is not connected"));
    assert!(client.error("cua.getApp()").await.contains("expects the id of a running app"));
}

#[tokio::test]
async fn waiting_ends_with_a_value_or_with_the_last_problem() {
    let mut client = Client::start(None, &[]).await;
    let code = "var n = 0; await cua.waitFor(() => { if (++n < 3) throw new Error('early'); return `after ${n}` }, { intervalMs: 5 })";
    assert_eq!(client.js(code).await, "after 3");
    let error = client.error("await cua.waitFor(() => { throw new Error('never') }, { timeoutMs: 30, intervalMs: 5 })").await;
    assert!(error.starts_with("Error: cua.waitFor: the condition was not met within 30 ms (last error: never)."), "{error}");
}

#[tokio::test]
async fn without_a_desktop_it_still_runs_and_says_so() {
    let empty = Directory::new("no-desktop");
    let path = empty.0.to_str().unwrap();
    let mut client = Client::start(None, &[("XDG_RUNTIME_DIR", path), ("HYPRLAND_INSTANCE_SIGNATURE", "")]).await;
    let state = client.js("await cua.getState()").await;
    assert!(state.contains("## claude-cua: computer use") && state.contains("- apps: No running Hyprland session"), "{state}");
    assert!(state.contains("- chrome: "), "{state}");
    // The guide is printed once.
    assert!(!client.js("await cua.getState()").await.contains("## claude-cua"));
    assert!(client.js("cua.help('apps')").await.starts_with("## App (Omarchy"));
}

#[tokio::test]
async fn each_call_leaves_one_line_in_the_log() {
    let directory = Directory::new("log");
    let mut client = Client::start(Some(&directory.0), &[]).await;
    client.js("await cua.sleep(5); 'some output'").await;
    client.error("throw new TypeError('wrong')").await;
    assert!(client.leave().await);
    let log = fs::read_to_string(directory.0.join("calls.jsonl")).unwrap();
    let calls: Vec<Value> = log.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(calls.len(), 2);
    assert_eq!((&calls[0]["sleepMs"], &calls[0]["outChars"]), (&json!(5), &json!(11)));
    assert_eq!(calls[1]["error"], "TypeError: wrong");
    assert!(!log.contains("some output"));
}
