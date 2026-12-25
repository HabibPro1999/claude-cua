//! The Open Computer Use runtime: an MCP server of its own, which starts with the first call.
//! A session that only uses the browser never starts it, and never sees its questions.

use crate::error::MacError;
use rmcp::{
    RoleClient, ServiceError, ServiceExt as _,
    model::{CallToolRequestParams, CallToolResult, ContentBlock},
    service::RunningService,
    transport::TokioChildProcess,
};
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{process::Command, time::timeout};

/// How long a call may take, as the first one asks the user for permissions.
const PATIENCE: Duration = Duration::from_secs(30);
/// A picture of a large screen is one line.
const MAX_LINE: usize = 32 * 1024 * 1024;
const BUNDLE: &str = "Open Computer Use.app/Contents/MacOS/OpenComputerUse";

/// The runtime on this machine: what `CLAUDE_CUA_NATIVE_COMMAND` says, or the app in the npm
/// package `open-computer-use`, or the one in the Applications folder.
///
/// # Errors
/// When it is not installed.
pub fn installed() -> Result<PathBuf, MacError> {
    if let Some(command) = env::var_os("CLAUDE_CUA_NATIVE_COMMAND").filter(|command| !command.is_empty()) {
        return Ok(command.into());
    }
    let path = env::var_os("PATH").unwrap_or_default();
    // npm links a script in the package: <package>/bin/open-computer-use.
    let scripts = env::split_paths(&path).filter_map(|directory| fs::canonicalize(directory.join("open-computer-use")).ok());
    let packages = scripts.filter_map(|script| Some(script.parent()?.parent()?.join("dist")));
    let mut directories = packages.chain(["/Applications".into()]);
    directories.find_map(|directory| Some(directory.join(BUNDLE)).filter(|program| program.is_file())).ok_or(MacError::NotInstalled)
}

/// The connection to the runtime.
#[derive(Debug, Default)]
pub(crate) struct Runtime {
    service: Option<RunningService<RoleClient, ()>>,
}

/// What a tool has answered.
#[derive(Debug, Default)]
pub(crate) struct Reply {
    pub text: String,
    /// The first picture, in Base64.
    pub image: Option<String>,
}

impl From<CallToolResult> for Reply {
    fn from(result: CallToolResult) -> Self {
        let (mut texts, mut image) = (Vec::new(), None);
        for block in result.content {
            match block {
                ContentBlock::Text(text) => texts.push(text.text),
                ContentBlock::Image(picture) => image = image.or(Some(picture.data)),
                _ => {}
            }
        }
        Self { text: texts.join("\n"), image }
    }
}

async fn start(program: &Path) -> Result<RunningService<RoleClient, ()>, MacError> {
    let failed = |error: &dyn std::error::Error| MacError::Start(error.to_string());
    let mut command = Command::new(program);
    // Actions answer with their outcome alone, as the state is read on demand. The cursor that
    // glides over the screen costs more than a second for each click.
    let with_cursor = env::var_os("CLAUDE_CUA_VISUAL_CURSOR").is_some_and(|value| value == "1");
    command.arg("mcp").env("OPEN_COMPUTER_USE_ACTION_READ_BACK", "0");
    command.env("OPEN_COMPUTER_USE_VISUAL_CURSOR", if with_cursor { "1" } else { "0" });
    let process = TokioChildProcess::builder(command).stderr(Stdio::null()).max_line_length(MAX_LINE).spawn();
    let (process, _) = process.map_err(|error| failed(&error))?;
    let service = timeout(PATIENCE, ().serve(process)).await.map_err(|error| failed(&error))?;
    service.map_err(|error| failed(&error))
}

impl Runtime {
    #[cfg(test)]
    pub(crate) const fn connected(service: RunningService<RoleClient, ()>) -> Self {
        Self { service: Some(service) }
    }

    /// Call a tool. The runtime is started when it does not run, also when it has ended.
    pub(crate) async fn call(&mut self, tool: &'static str, arguments: Value) -> Result<Reply, MacError> {
        let service = match self.service.take().filter(|service| !service.is_closed() && !service.is_transport_closed()) {
            Some(service) => service,
            // The futures of the protocol are large, and are part of every one that waits for them.
            None => Box::pin(start(&installed()?)).await?,
        };
        let service = self.service.insert(service);
        let mut call = CallToolRequestParams::new(tool);
        if let Value::Object(arguments) = arguments {
            call = call.with_arguments(arguments);
        }
        let result = timeout(PATIENCE, Box::pin(service.call_tool(call))).await;
        let result = result.map_err(|_| MacError::Runtime(format!("{tool} did not finish within {} s", PATIENCE.as_secs())))?;
        let result = result.map_err(|error| match error {
            ServiceError::McpError(error) => MacError::Refused(error.message.into_owned()),
            error => MacError::Runtime(error.to_string()),
        })?;
        let is_error = result.is_error == Some(true);
        let reply = Reply::from(result);
        match (is_error, reply.text.is_empty()) {
            (false, _) => Ok(reply),
            (true, false) => Err(MacError::Refused(reply.text)),
            (true, true) => Err(MacError::Refused(format!("{tool} failed"))),
        }
    }

    /// End the runtime, which puts back the windows that it has moved.
    pub(crate) async fn close(&mut self) {
        if let Some(mut service) = self.service.take() {
            // There is nothing to do about a runtime that does not end well.
            let _ = service.close_with_timeout(Duration::from_secs(3)).await;
        }
    }
}

/// What the runtime says about the permissions that macOS has given it, such as
/// `accessibility=granted`.
///
/// # Errors
/// When it does not run.
pub async fn permissions(program: &Path) -> Result<String, MacError> {
    let output = Command::new(program).arg("doctor").stdin(Stdio::null()).kill_on_drop(true).output();
    let output = timeout(Duration::from_mins(1), output).await.map_err(|error| MacError::Start(error.to_string()))?;
    let output = output.map_err(|error| MacError::Start(error.to_string()))?;
    let text = [output.stdout, output.stderr].concat();
    Ok(String::from_utf8_lossy(&text).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The runtime is built for Linux as well, and speaks the same protocol there.
    #[tokio::test]
    #[ignore = "needs the runtime, for example through CLAUDE_CUA_NATIVE_COMMAND"]
    async fn the_real_runtime_answers() {
        let mut runtime = Runtime::default();
        assert_ne!(runtime.call("list_apps", json!({})).await.unwrap().text, "");
        let refused = runtime.call("get_app_state", json!({ "app": "No Such App", "include_screenshot": false })).await;
        assert!(matches!(refused, Err(MacError::Refused(_))), "{refused:?}");
        runtime.close().await;
        assert!(runtime.service.is_none());
        assert_ne!(runtime.call("list_apps", json!({})).await.unwrap().text, "", "it starts again");
        runtime.close().await;
    }
}
