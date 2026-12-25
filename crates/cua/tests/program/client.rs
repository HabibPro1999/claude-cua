//! A small MCP client that talks to the real program.

use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
};

const PATIENCE: Duration = Duration::from_secs(30);

pub struct Client {
    child: Child,
    input: Option<ChildStdin>,
    output: Lines<BufReader<ChildStdout>>,
    next_id: u64,
}

impl Client {
    /// Start the program and introduce this client. Calls are logged when there is a directory.
    pub async fn start(log: Option<&Path>, environment: &[(&str, &str)]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_claude-cua"));
        command.arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true);
        match log {
            Some(directory) => command.env("CLAUDE_CUA_LOG_DIR", directory).env_remove("CLAUDE_CUA_LOG"),
            None => command.env("CLAUDE_CUA_LOG", "0"),
        };
        // Without the Chrome, the notes and the sessions of the user, unless a test says so.
        let own =
            ["CLAUDE_CUA_OBU_SOCKET_DIR", "CHROME_USER_DATA_DIR", "CHROME_CONFIG_HOME", "CLAUDE_CUA_NOTES_DIR", "CLAUDE_CUA_STATE_DIR"];
        command.envs(own.map(|name| (name, "/nonexistent")));
        let mut child = command.envs(environment.iter().copied()).spawn().unwrap();
        let (input, output) = (child.stdin.take(), BufReader::new(child.stdout.take().unwrap()).lines());
        let mut client = Self { child, input, output, next_id: 1 };
        let about = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } });
        let answer = client.request("initialize", about).await;
        assert_eq!(answer["result"]["serverInfo"]["name"], "claude-cua");
        client.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await;
        client
    }

    async fn send(&mut self, message: &Value) {
        self.input.as_mut().unwrap().write_all(format!("{message}\n").as_bytes()).await.unwrap();
    }

    /// Send a request without waiting for its answer.
    pub async fn ask(&mut self, method: &str, params: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await;
        id
    }

    pub async fn ask_js(&mut self, code: &str) -> u64 {
        self.ask("tools/call", json!({ "name": "js", "arguments": { "code": code } })).await
    }

    pub async fn cancel(&mut self, id: u64) {
        self.send(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id } })).await;
    }

    /// The next message of the server.
    pub async fn receive(&mut self) -> Value {
        let line = tokio::time::timeout(PATIENCE, self.output.next_line()).await.unwrap().unwrap().unwrap();
        serde_json::from_str(&line).unwrap()
    }

    pub async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.ask(method, params).await;
        let answer = self.receive().await;
        assert_eq!(answer["id"], id, "{answer}");
        answer
    }

    /// Run code, and return its text and whether it failed.
    pub async fn run(&mut self, code: &str) -> (String, bool) {
        let answer = self.request("tools/call", json!({ "name": "js", "arguments": { "code": code } })).await;
        text(&answer)
    }

    /// Run code that has to work.
    pub async fn js(&mut self, code: &str) -> String {
        let (text, is_error) = self.run(code).await;
        assert!(!is_error, "{code}\n{text}");
        text
    }

    /// Run code that has to fail.
    pub async fn error(&mut self, code: &str) -> String {
        let (text, is_error) = self.run(code).await;
        assert!(is_error, "{code}\n{text}");
        text
    }

    /// Go away, and wait for the program to end.
    pub async fn leave(mut self) -> bool {
        self.input.take();
        tokio::time::timeout(PATIENCE, self.child.wait()).await.unwrap().unwrap().success()
    }
}

/// The text of a tool result, and whether it is an error.
pub fn text(answer: &Value) -> (String, bool) {
    let result = &answer["result"];
    let texts = result["content"].as_array().unwrap().iter().filter_map(|item| item["text"].as_str());
    (texts.collect::<Vec<_>>().join("\n"), result["isError"] == true)
}
