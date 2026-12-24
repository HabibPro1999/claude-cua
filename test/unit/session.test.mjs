import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { appKey } from "../../src/apps/app.mjs";
import { nearest, withHints } from "../../src/hints.mjs";
import { redeclarable } from "../../src/repl/rewrite.mjs";
import { WorkerJavaScriptSession } from "../../src/repl/worker-session.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const text = result => result.content.map(item => item.text ?? "").join("\n");

test("top-level const, let, and class become var; inner scopes are untouched", () => {
  assert.equal(redeclarable("const a = 1; let b = 2;"), "var a = 1; var b = 2;");
  assert.equal(redeclarable("const { a, b } = await load();"), "var { a, b } = await load();");
  assert.equal(redeclarable("for (const x of xs) { let y = x; }"), "for (const x of xs) { let y = x; }");
  assert.equal(redeclarable("function f() { const z = 1; return z; }"), "function f() { const z = 1; return z; }");
  assert.equal(redeclarable("class A {}\n(1)"), "var A = class A {};\n(1)");
  assert.equal(redeclarable('var s = "const x = 1";'), 'var s = "const x = 1";');
  assert.equal(redeclarable("const = oops"), "const = oops"); // a syntax error is left for the REPL to report
});

test("an unknown method name gets an error that names the right one", () => {
  const tab = withHints(Object.freeze({ getScreenshot() {}, getAXState() {}, click() {}, get id() { return 7; } }), "tab", { screenshot: "tab.getScreenshot()" }, "browser");
  assert.equal(tab.id, 7);
  assert.equal(typeof tab.click, "function");
  assert.equal(tab.then, undefined); // `await tab` must not throw
  assert.throws(() => tab.screenshot(), /tab\.screenshot does not exist\. Use tab\.getScreenshot\(\)\. cua\.help\("browser"\)/);
  assert.throws(() => tab.getAxState(), /Did you mean tab\.getAXState\(\)\?/);
  assert.throws(() => tab.zzz(), /Methods: getScreenshot, getAXState, click\./);
  assert.equal(nearest("clik", ["click", "close"]), "click");
  assert.equal(nearest("qqqqqq", ["click", "close"]), null);
});

test("app keys: aliases map to runtime names, punctuation is typed, and chords with it are refused", () => {
  assert.deepEqual(appKey("cmd+s"), { key: "cmd+s" });
  assert.deepEqual(appKey("ArrowUp"), { key: "Up" });
  assert.deepEqual(appKey("shift+arrowdown"), { key: "shift+Down" });
  assert.deepEqual(appKey(","), { text: "," });
  assert.deepEqual(appKey("period"), { text: "." });
  assert.deepEqual(appKey("+"), { text: "+" });
  assert.throws(() => appKey("cmd+comma"), /cannot press "," with modifiers/);
  assert.throws(() => appKey("super+,"), /Run the menu command instead: app\.menu\(/);
});

// A session whose backends never answer, so a call stays in flight until it is stopped.
function hangingSession() {
  const session = new WorkerJavaScriptSession({ handleRequest: () => new Promise(() => {}) });
  after(() => session.close());
  return session;
}

test("a name can be declared again in a later call", async () => {
  const session = hangingSession();
  assert.equal((await session.run("const ax = 1; let other = 2; class Box {}", 5_000)).isError, false);
  const second = await session.run("const ax = 5; let other = ax + 1; class Box {}; other", 5_000);
  assert.equal(second.isError, false);
  assert.equal(text(second), "6");
});

test("a timeout stops the call at its backend call and keeps the bindings", async () => {
  const session = hangingSession();
  const stopped = await session.run('var kept = 41; nodeRepl.write("before"); await cua.listApps(); kept = 0;', 300);
  assert.equal(stopped.isError, true);
  assert.match(text(stopped), /^before\nError: js execution timed out after 300 ms\. The running code was stopped; bindings are kept\.$/);
  const next = await session.run("kept + 1", 5_000);
  assert.equal(text(next), "42");
});

test("cancel ends cua.sleep early, and the stopped code cannot act afterwards", async () => {
  const session = hangingSession();
  const started = Date.now();
  const run = session.run('var late = "none"; try { await cua.sleep(60000); } catch { /* keep going on purpose */ } await cua.listApps().catch(error => { late = error.message; });', 120_000);
  setTimeout(() => session.cancel(), 200);
  const stopped = await run;
  assert.ok(Date.now() - started < 5_000, "the call returned long before the sleep ended");
  assert.match(text(stopped), /Error: js call cancelled\. The running code was stopped; bindings are kept\./);
  await new Promise(resolve => setTimeout(resolve, 50));
  assert.match(text(await session.run("late", 5_000)), /This js call was stopped/);
});

test("code that never yields is stopped by replacing the worker", async () => {
  const session = hangingSession();
  await session.run("var kept = 1;", 5_000);
  const stopped = await session.run("for (;;) {}", 200);
  assert.match(text(stopped), /timed out after 200 ms; session reset/);
  const next = await session.run("typeof kept", 5_000);
  assert.equal(text(next), "undefined");
});

test("the server stops the running call on notifications/cancelled and skips a queued one", async () => {
  const server = spawn(process.execPath, [path.join(ROOT, "bin/claude-cua.mjs"), "mcp"], { stdio: ["pipe", "pipe", "inherit"], env: { ...process.env, CLAUDE_CUA_LOG: "0", CLAUDE_CUA_NOTES: "0", CLAUDE_CUA_STATE_DIR: path.join(ROOT, "node_modules/.cache/claude-cua-test-sessions") } });
  after(() => server.kill());
  const replies = new Map();
  const waiting = new Map();
  let buffer = "";
  server.stdout.setEncoding("utf8");
  server.stdout.on("data", chunk => {
    buffer += chunk;
    for (let newline; (newline = buffer.indexOf("\n")) >= 0;) {
      const message = JSON.parse(buffer.slice(0, newline));
      buffer = buffer.slice(newline + 1);
      replies.set(message.id, message);
      waiting.get(message.id)?.(message);
    }
  });
  const send = message => server.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
  const reply = id => new Promise(resolve => (replies.has(id) ? resolve(replies.get(id)) : waiting.set(id, resolve)));
  const js = (id, code) => send({ id, method: "tools/call", params: { name: "js", arguments: { code } } });

  send({ id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "test", version: "1" } } });
  await reply(1);
  const started = Date.now();
  js(2, "var kept = 7; await cua.sleep(60000);");
  js(3, "kept = 0;");
  js(4, "kept");
  await new Promise(resolve => setTimeout(resolve, 400));
  send({ method: "notifications/cancelled", params: { requestId: 3 } });
  send({ method: "notifications/cancelled", params: { requestId: 2 } });
  const cancelled = await reply(2);
  assert.ok(Date.now() - started < 10_000);
  assert.match(text(cancelled.result), /js call cancelled/);
  assert.equal(text((await reply(4)).result), "7");
  assert.equal(replies.has(3), false, "a call cancelled in the queue does not run and gets no reply");
});
