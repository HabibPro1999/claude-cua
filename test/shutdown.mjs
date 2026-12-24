#!/usr/bin/env node
// Session-end cleanup test: when the MCP host goes away, claude-cua must close
// unmarked agent tabs, keep deliverable tabs, and never close a tab it took over
// from the user. Closes every test tab at the end. On Linux, creating the
// initial Chrome tab can take focus.

import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { openUserTab, closeTestTabs } from "./chrome.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const site = createServer(async (request, response) => {
  let body;
  try { body = await readFile(path.join(ROOT, "test/fixtures/second.html")); } catch { return response.writeHead(404).end(); }
  response.writeHead(200, { "content-type": "text/html" }).end(body);
});
await new Promise(resolve => site.listen(0, "127.0.0.1", resolve));
const BASE = `http://127.0.0.1:${site.address().port}`;
const URLS = { user: `${BASE}/user.html`, deliverable: `${BASE}/deliverable.html`, scratch: `${BASE}/scratch.html` };

await openUserTab(URLS.user);
await new Promise(resolve => setTimeout(resolve, 1500));

const server = spawn(process.execPath, [path.join(ROOT, "bin/claude-cua.mjs"), "mcp"], { stdio: ["pipe", "pipe", "inherit"], env: { ...process.env, CLAUDE_CUA_LOG: "0", CLAUDE_CUA_NOTES: "0", CLAUDE_CUA_STATE_DIR: mkdtempSync(path.join(tmpdir(), "claude-cua-shutdown-")) } });
let buffer = "";
const waiting = new Map();
server.stdout.setEncoding("utf8");
server.stdout.on("data", chunk => {
  buffer += chunk;
  for (let newline; (newline = buffer.indexOf("\n")) >= 0;) {
    const message = JSON.parse(buffer.slice(0, newline));
    buffer = buffer.slice(newline + 1);
    waiting.get(message.id)?.(message);
  }
});
let nextId = 1;
const rpc = (method, params = {}) => {
  const id = nextId++;
  server.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
  return new Promise(resolve => waiting.set(id, resolve));
};
await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "shutdown-test", version: "1" } });
const reply = await rpc("tools/call", { name: "js", arguments: { code: `
var mine = await cua.getTab({ url: "${URLS.user}" }, { emit: false });
var kept = await cua.createBrowserTab("chrome", "${URLS.deliverable}", { emit: false });
await kept.markDeliverable();
var scratch = await cua.createBrowserTab("chrome", "${URLS.scratch}", { emit: false });
nodeRepl.write("ids=" + JSON.stringify({ user: mine.id, deliverable: kept.id, scratch: scratch.id }));` } });
const text = reply.result.content.map(item => item.text ?? "").join("\n");
if (reply.result.isError) { console.log(text); process.exitCode = 1; }
const ids = JSON.parse(/ids=(\{.*\})/.exec(text)[1]);

// The host goes away: no finalizeTabs call, only stdin closing.
server.stdin.end();
await new Promise(resolve => server.on("exit", resolve));
await new Promise(resolve => setTimeout(resolve, 1000));

const tabs = JSON.parse(execFileSync("obu", ["user-tabs", "--session-id", `shutdown-check-${process.pid}`], { encoding: "utf8" }));
const list = Array.isArray(tabs) ? tabs : tabs.result ?? tabs.tabs ?? [];
const find = id => list.find(tab => tab.id === id);
const checks = [
  ["user tab still open", Boolean(find(ids.user))],
  ["deliverable tab still open", Boolean(find(ids.deliverable))],
  ["unmarked agent tab closed", !find(ids.scratch)],
  ["user tab released from the agent group", !find(ids.user)?.tabGroup],
];
for (const [label, ok] of checks) console.log(`${ok ? "✔" : "✘"} ${label}`);
console.log(`user tab group after session: ${JSON.stringify(find(ids.user)?.tabGroup ?? null)}`);
console.log(`deliverable tab group: ${JSON.stringify(find(ids.deliverable)?.tabGroup ?? null)}`);
if (checks.some(([, ok]) => !ok)) process.exitCode = 1;

await closeTestTabs(BASE);
site.close();
// Chrome keeps idle connections to the test site open for minutes; do not wait for them.
site.closeAllConnections();
