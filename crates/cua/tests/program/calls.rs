//! The program as an MCP client sees it. No desktop is needed.

use crate::client::{Client, Directory, text};
use serde_json::{Value, json};
use std::{fs, time::Instant};

/// What the program says where there are no apps to control.
const NO_APPS: &str =
    if cfg!(target_os = "macos") { "The Open Computer Use runtime is not installed" } else { "No running Hyprland session" };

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
    assert!(client.error("cua.getApp()").await.contains("expects the id of an app"));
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
    let mut client = Client::start(None, &[("PATH", path), ("XDG_RUNTIME_DIR", path), ("HYPRLAND_INSTANCE_SIGNATURE", "")]).await;
    let state = client.js("await cua.getState()").await;
    assert!(state.contains("## claude-cua: computer use") && state.contains(&format!("- apps: {NO_APPS}")), "{state}");
    assert!(state.contains("- chrome: "), "{state}");
    // The guide is printed once.
    assert!(!client.js("await cua.getState()").await.contains("## claude-cua"));
    assert!(client.js("cua.help('apps')").await.starts_with("## App ("));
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

#[tokio::test]
async fn what_a_session_has_learned_is_there_for_the_next_one() {
    let directory = Directory::new("notes");
    let environment = [("CLAUDE_CUA_NOTES_DIR", directory.0.to_str().unwrap())];
    let mut client = Client::start(None, &environment).await;
    let saved = client.js("await cua.addNote('https://dashboard.render.com/web/x', 'Deploy status is the STATUS line')").await;
    assert!(saved.starts_with("Note saved for dashboard.render.com in ") && saved.contains("sites/render.md"), "{saved}");
    client.js("await cua.addNote({ app: 'Editor' }, 'Save is ctrl+s'); 0").await;

    let mut next = Client::start(None, &environment).await;
    let notes = next.js("await cua.notes('dashboard.render.com')").await;
    assert!(
        notes.starts_with("Notes for Render (dashboard.render.com)") && notes.contains(") Deploy status is the STATUS line"),
        "{notes}"
    );
    let list = next.js("await cua.notes()").await;
    assert!(
        list.contains("- site Render (dashboard.render.com) [built-in]") && list.contains("- app editor (editor) [learned] /"),
        "{list}"
    );
    assert!(next.js("await cua.notes({ app: 'other' })").await.contains("(no notes for other)"));
    for (code, message) in [
        ("cua.addNote(42, 'x')", "Expected a tab, an app"),
        ("await cua.addNote('chrome://extensions', 'x')", "is not a tab, an app, a host"),
        ("await cua.addNote('example.com', '')", "expects the note text"),
        ("cua.remember", "Use cua.addNote(tab | app, text)."),
    ] {
        let error = next.error(code).await;
        assert!(error.contains(message), "{code}: {error}");
    }
}

#[tokio::test]
async fn the_doctor_names_what_is_missing() {
    let empty = Directory::new("doctor");
    let path = empty.0.to_str().unwrap();
    let mut client =
        Client::start(None, &[("PATH", path), ("XDG_RUNTIME_DIR", path), ("HYPRLAND_INSTANCE_SIGNATURE", ""), ("XDG_CONFIG_HOME", path)])
            .await;
    let report = client.js("await cua.doctor()").await;
    assert!(report.contains(&format!(" — {NO_APPS}")), "{report}");
    assert!(report.contains("✘ Chrome extension — for Chrome tabs run npm i -g open-browser-use"), "{report}");
}

#[test]
fn commands_do_their_work_without_a_session() {
    let directory = Directory::new("commands");
    let run = |arguments: &[&str]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_claude-cua"));
        let output = command.args(arguments).env("CLAUDE_CUA_LOG_DIR", &directory.0).env("CLAUDE_CUA_NOTES", "0").output().unwrap();
        (String::from_utf8(output.stdout).unwrap(), output.status.success())
    };
    let call = json!({ "ts": "2026-01-01T00:00:00.000Z", "session": "a", "ms": 40, "outChars": 8 });
    fs::write(directory.0.join("calls.jsonl"), format!("{call}\n")).unwrap();
    let (stats, _) = run(&["stats"]);
    assert!(stats.starts_with("All calls (/") && stats.contains("1 js calls in 1 sessions"), "{stats}");
    let (stats, _) = run(&["stats", "--days", "1", "--json"]);
    assert_eq!(serde_json::from_str::<Value>(&stats).unwrap()["calls"], 0, "that call is older");
    assert_eq!(run(&["notes"]), ("Notes are turned off (CLAUDE_CUA_NOTES=0).\n".to_owned(), true));
    let target = directory.0.join("skill");
    assert!(run(&["install-skill", target.to_str().unwrap()]).0.starts_with("Installed the cua skill (5 files)"));
    assert!(target.join("SKILL.md").exists());
    assert!(!run(&["nonsense"]).1);

    // Nobody reads what this one prints, as after `head`.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let mut version = std::process::Command::new(env!("CARGO_BIN_EXE_claude-cua"));
    assert!(version.arg("version").stdout(writer).status().unwrap().success());
}
