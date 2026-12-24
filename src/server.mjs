// stdio MCP server: two tools, `js` and `js_reset`, over newline-delimited JSON-RPC.

import { BrowserBackend } from "./backends/browser.mjs";
import { isHyprland } from "./apps/wayland.mjs";
import { HyprlandBackend } from "./backends/hyprland.mjs";
import { NativeBackend } from "./backends/native.mjs";
import { createCallLog, describeCall } from "./calllog.mjs";
import { JS_DESCRIPTION, RESET_DESCRIPTION, SERVER_INSTRUCTIONS } from "./docs.mjs";
import { asError } from "./repl/session.mjs";
import { WorkerJavaScriptSession } from "./repl/worker-session.mjs";

export const VERSION = "0.3.0";
const DEFAULT_TIMEOUT_MS = 60_000;
const MAX_TIMEOUT_MS = 600_000;

export function toolDefinitions() {
  return [
    {
      name: "js",
      description: JS_DESCRIPTION,
      annotations: { title: "Computer use (JavaScript)", destructiveHint: true, openWorldHint: true },
      inputSchema: {
        type: "object",
        additionalProperties: false,
        properties: {
          code: { type: "string", minLength: 1, description: "JavaScript to run with top-level await and the initialized `cua` API." },
          timeout_ms: { type: "integer", minimum: 1, maximum: MAX_TIMEOUT_MS, description: `Optional timeout. Default ${DEFAULT_TIMEOUT_MS}, maximum ${MAX_TIMEOUT_MS}.` },
          title: { type: "string", minLength: 1, maxLength: 80, description: "Short description of what this code does, shown to the user." },
        },
        required: ["code"],
      },
    },
    {
      name: "js_reset",
      description: RESET_DESCRIPTION,
      annotations: { title: "Reset computer-use session", readOnlyHint: true },
      inputSchema: { type: "object", additionalProperties: false, properties: {} },
    },
  ];
}

export function createRuntime() {
  const stamp = new Date().toISOString().replace(/\D/g, "").slice(0, 14);
  const sessionId = `claude-cua-${stamp}-${process.pid}`;
  const native = isHyprland ? new HyprlandBackend() : new NativeBackend();
  let session;
  const browser = new BrowserBackend({ sessionId, onEvent: event => session?.postEvent(event) });
  session = new WorkerJavaScriptSession({
    workerData: { sessionId },
    handleRequest(target, method, params, timeoutMs) {
      if (target === "native") return native.request(method, params, timeoutMs);
      if (target === "browser") return browser.request(method, params, timeoutMs);
      return Promise.reject(new Error(`unknown backend: ${target}`));
    },
  });
  let closing;
  return {
    sessionId,
    session,
    native,
    browser,
    close() {
      closing ??= (async () => {
        await browser.finalize().catch(() => {});
        browser.close();
        native.close();
        await session.close().catch(() => {});
      })();
      return closing;
    },
  };
}

export async function runServer() {
  const runtime = createRuntime();
  const callLog = createCallLog();
  let buffer = "";
  let queue = Promise.resolve();
  const send = message => process.stdout.write(`${JSON.stringify(message)}\n`);
  // Cancellation (the user interrupted a call) is handled as it arrives, not in the
  // queue: the call to cancel is the one the queue is waiting for.
  let runningCall;                 // JSON-RPC id of the js call that is executing
  const queuedCalls = new Set();   // ids of requests that wait in the queue
  const cancelledCalls = new Set();
  function cancel(requestId) {
    if (requestId === runningCall) runtime.session.cancel();
    else if (queuedCalls.has(requestId)) cancelledCalls.add(requestId);
  }

  async function handle(request) {
    const { id, method, params = {} } = request;
    queuedCalls.delete(id);
    if (cancelledCalls.delete(id)) return; // cancelled while it waited; the client expects no reply
    try {
      if (method === "initialize") {
        return send({ jsonrpc: "2.0", id, result: { protocolVersion: params.protocolVersion ?? "2025-06-18", capabilities: { tools: { listChanged: false } }, serverInfo: { name: "claude-cua", version: VERSION }, instructions: SERVER_INSTRUCTIONS } });
      }
      if (method === "ping") return send({ jsonrpc: "2.0", id, result: {} });
      if (method === "tools/list") return send({ jsonrpc: "2.0", id, result: { tools: toolDefinitions() } });
      if (method === "tools/call") {
        if (params.name === "js_reset") {
          await runtime.session.reset();
          return send({ jsonrpc: "2.0", id, result: { content: [{ type: "text", text: "Session reset. Bindings are gone; open browser tabs and apps are unchanged." }], isError: false } });
        }
        if (params.name === "js") {
          const requested = params.arguments?.timeout_ms;
          const timeoutMs = Number.isInteger(requested) && requested > 0 ? Math.min(requested, MAX_TIMEOUT_MS) : DEFAULT_TIMEOUT_MS;
          runningCall = id;
          const startedAt = Date.now();
          try {
            const result = await runtime.session.run(params.arguments?.code, timeoutMs, params._meta ?? {});
            callLog.record(describeCall({ code: String(params.arguments?.code ?? ""), result, ms: Date.now() - startedAt, timeoutMs, session: runtime.sessionId, withCode: callLog.withCode }));
            return send({ jsonrpc: "2.0", id, result });
          } finally {
            runningCall = undefined;
          }
        }
        throw new Error(`Unknown tool: ${params.name}`);
      }
      throw new Error(`Unsupported method: ${method}`);
    } catch (error) {
      send({ jsonrpc: "2.0", id, error: { code: -32603, message: asError(error).message } });
    }
  }

  function receive(line) {
    let request;
    try { request = JSON.parse(line); } catch { request = null; }
    if (!request || typeof request !== "object") return send({ jsonrpc: "2.0", id: null, error: { code: -32700, message: "Invalid JSON-RPC payload" } });
    if (request.id === undefined) {
      // Notifications need no reply.
      if (request.method === "notifications/cancelled") cancel(request.params?.requestId);
      return;
    }
    queuedCalls.add(request.id);
    // Requests run one at a time; the REPL state is shared, so order matters.
    queue = queue.then(() => handle(request)).catch(error => console.error(asError(error).message));
  }

  process.stdin.setEncoding("utf8");
  process.stdin.on("data", chunk => {
    buffer += chunk;
    for (;;) {
      const newline = buffer.indexOf("\n");
      if (newline < 0) break;
      const line = buffer.slice(0, newline).trim();
      buffer = buffer.slice(newline + 1);
      if (line) receive(line);
    }
  });
  const shutdown = () => runtime.close().finally(() => process.exit(0));
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(signal, shutdown);
  // The host went away: nobody can read replies, so clean up and exit.
  process.stdout.on("error", shutdown);
  process.stdin.on("end", () => { void queue.finally(shutdown); });
}
