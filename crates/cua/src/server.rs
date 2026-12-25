//! The MCP server: a tool that runs JavaScript, and one that starts over.

use crate::{
    api,
    call_log::CallLog,
    host::{self, Host},
};
use cua_repl::{Item, Output, Session, SessionError};
use rmcp::{
    ErrorData, ServerHandler, ServiceExt as _,
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig},
    schemars::JsonSchema,
    tool, tool_handler, tool_router,
    transport::io::stdio,
};
use serde::Deserialize;
use std::{
    error::Error,
    time::{Duration, Instant},
};
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

pub(crate) const DEFAULT_TIMEOUT_MS: u64 = 60_000;
const MAX_TIMEOUT_MS: u64 = 600_000;

/// Serve one client on standard input and output until it goes away.
pub(crate) async fn serve() -> Result<(), Box<dyn Error>> {
    let id = host::session_id();
    let host = Host::new(&id);
    let server = Server { session: Session::start(host.clone()).await?, log: CallLog::from_environment(&id) };
    let service = server.serve(stdio()).await?;
    tokio::select! {
        end = service.waiting() => drop(end?),
        () = told_to_stop() => {}
    }
    host.close().await;
    Ok(())
}

/// Wait for a signal that ends the program.
async fn told_to_stop() {
    let signals = [SignalKind::interrupt(), SignalKind::terminate(), SignalKind::hangup()];
    let signals = signals.map(|kind| async move {
        match signal(kind) {
            Ok(mut signal) => drop(signal.recv().await),
            // Then it ends the program as it always does.
            Err(_) => std::future::pending().await,
        }
    });
    let [interrupt, terminate, hangup] = signals;
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
        () = hangup => {}
    }
}

struct Server {
    session: Session,
    log: Option<CallLog>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
struct JsArguments {
    /// JavaScript to run with top-level await and the initialized `cua` API.
    #[schemars(length(min = 1))]
    code: String,
    /// Optional timeout. Default 60000, maximum 600000.
    #[schemars(range(min = 1, max = 600_000))]
    timeout_ms: Option<u64>,
    /// Short description of what this code does, shown to the user.
    #[schemars(length(min = 1, max = 80))]
    #[expect(dead_code, reason = "the client shows it")]
    title: Option<String>,
}

fn internal(error: &SessionError) -> ErrorData {
    ErrorData::internal_error(error.to_string(), None)
}

fn result(output: Output) -> CallToolResult {
    let content = output.items.into_iter().map(|item| match item {
        Item::Text(text) => ContentBlock::text(text),
        Item::Image { data, media_type } => ContentBlock::image(data, media_type),
    });
    let content = content.collect();
    if output.is_error { CallToolResult::error(content) } else { CallToolResult::success(content) }
}

#[tool_router]
impl Server {
    #[tool(
        description = api::js(),
        annotations(title = "Computer use (JavaScript)", destructive_hint = true, open_world_hint = true)
    )]
    async fn js(&self, Parameters(arguments): Parameters<JsArguments>, cancelled: CancellationToken) -> Result<CallToolResult, ErrorData> {
        let JsArguments { code, timeout_ms, .. } = arguments;
        if code.trim().is_empty() {
            return Err(ErrorData::invalid_params("js expects non-empty JavaScript source", None));
        }
        let limit = Duration::from_millis(timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS).clamp(1, MAX_TIMEOUT_MS));
        let started = Instant::now();
        let output = self.session.run(&code, limit, cancelled).await.map_err(|error| internal(&error))?;
        if let Some(log) = &self.log {
            log.record(&code, &output, started.elapsed(), limit);
        }
        Ok(result(output))
    }

    #[tool(description = api::RESET, annotations(title = "Reset computer-use session", read_only_hint = true))]
    async fn js_reset(&self) -> Result<CallToolResult, ErrorData> {
        self.session.reset().await.map_err(|error| internal(&error))?;
        Ok(CallToolResult::success(vec![ContentBlock::text("Session reset. Bindings are gone; apps and browser tabs are unchanged.")]))
    }
}

#[expect(clippy::unused_async_trait_impl, reason = "the macro writes such functions")]
#[tool_handler]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("claude-cua", env!("CARGO_PKG_VERSION")))
            .with_instructions(api::instructions())
    }
}
