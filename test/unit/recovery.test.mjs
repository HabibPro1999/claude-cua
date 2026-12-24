// Recovery paths of the browser backend, against a scripted Open Browser Use host:
// a lost debugger, a tab that left the session, and a tab owned by another session.

import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { BrowserBackend, sessionIsOver } from "../../src/backends/browser.mjs";

const TAB = { id: 7, title: "Inbox", url: "https://mail.example/" };
// No process has this id (macOS and Linux process ids are far smaller).
const OVER = "claude-cua-20260101000000-2000000000";
const RUNNING = `claude-cua-20260101000000-${process.pid}`;

const AX_NODES = [
  { nodeId: "1", role: { type: "role", value: "button" }, chromeRole: { value: 9 }, name: { type: "computedString", value: "Save", sources: [{ type: "contents" }] }, childIds: ["2"], backendDOMNodeId: 5,
    properties: [{ name: "focusable", value: { type: "booleanOrUndefined", value: true } }] },
  { nodeId: "2", parentId: "1", role: { value: "StaticText" }, name: { value: "Save" }, childIds: ["3"], backendDOMNodeId: 6 },
  { nodeId: "3", parentId: "2", role: { value: "InlineTextBox" }, name: { value: "Save" } },
];

function frame(message) {
  const payload = Buffer.from(JSON.stringify(message));
  const header = Buffer.alloc(4);
  header.writeUInt32LE(payload.length, 0);
  return Buffer.concat([header, payload]);
}

let dir, server, backend, calls, failures, owner;
let stateDir = null; // set by the test that checks cleanup after an ended session

// A fake host on a Unix socket (4-byte length + JSON). `failures` holds one-shot errors
// per method; `owner` is the session whose tab group holds the tab.
before(async () => {
  dir = mkdtempSync(path.join(tmpdir(), "cua-recovery-"));
  server = createServer(socket => {
    let buffer = Buffer.alloc(0);
    socket.on("data", chunk => {
      buffer = Buffer.concat([buffer, chunk]);
      while (buffer.length >= 4) {
        const length = buffer.readUInt32LE(0);
        if (buffer.length < 4 + length) return;
        const { id, method, params } = JSON.parse(buffer.subarray(4, 4 + length).toString("utf8"));
        buffer = buffer.subarray(4 + length);
        calls.push({ method, params });
        const reply = { jsonrpc: "2.0", id };
        const failure = failures[method]?.shift();
        if (failure) reply.error = { message: failure };
        else if (method === "executeCdp" && params.method === "Test.big") {
          // Two events in one write, then a large reply in small pieces.
          const event = name => frame({ jsonrpc: "2.0", method: "onCDPEvent", params: { source: { tabId: TAB.id }, method: name, params: {} } });
          socket.write(Buffer.concat([event("Network.dataReceived"), event("Network.requestWillBeSent")]));
          const bytes = frame({ jsonrpc: "2.0", id, result: { text: "x".repeat(300_000) } });
          for (let at = 0; at < bytes.length; at += 4_099) socket.write(bytes.subarray(at, at + 4_099));
          continue;
        } else if (method === "executeCdp" && params.method === "Accessibility.getFullAXTree") reply.result = { nodes: AX_NODES };
        else if (method === "getInfo") reply.result = { version: "1.0.0", metadata: { extensionInstanceId: "none" } };
        else if (method === "getUserTabs") reply.result = [TAB];
        else if (method === "getTabs") reply.result = owner === params.session_id ? [TAB] : [];
        else if (method === "claimUserTab") {
          if (owner && owner !== params.session_id) reply.error = { message: `Tab ${TAB.id} is already part of browser session ${owner}` };
          else { owner = params.session_id; reply.result = TAB; }
        } else if (method === "finalizeTabs") { if (owner === params.session_id) owner = null; reply.result = {}; }
        else reply.result = { ok: true };
        socket.write(frame(reply));
      }
    });
  });
  await new Promise(resolve => server.listen(path.join(dir, "host.sock"), resolve));
});

after(() => {
  backend?.close();
  server.close();
  rmSync(dir, { recursive: true, force: true });
});

function fresh(tabOwner = null) {
  backend?.close();
  calls = [];
  failures = {};
  owner = tabOwner;
  const events = [];
  backend = new BrowserBackend({ sessionId: "claude-cua-test", socketDir: dir, roots: [], onEvent: event => events.push(event), stateDir });
  return events;
}
const methods = () => calls.map(call => call.method).filter(method => !["getInfo", "getUserTabs"].includes(method));
const cdp = () => backend.request("executeCdp", { tabId: TAB.id, method: "Page.enable" });

test("a session is over when its server process is gone", () => {
  assert.equal(sessionIsOver(OVER), true);
  assert.equal(sessionIsOver(RUNNING), false);
  assert.equal(sessionIsOver("some-other-tool-session"), false);
});

test("\"Debugger unattached\" reattaches and retries", async () => {
  const events = fresh();
  await cdp();
  failures.executeCdp = ["Debugger unattached"];
  assert.deepEqual(await cdp(), { ok: true });
  assert.deepEqual(methods(), ["attach", "executeCdp", "executeCdp", "attach", "executeCdp"]);
  assert.deepEqual(events, [{ method: "cua.attached", params: { tabId: TAB.id } }]);
});

test("a tab that left the session is claimed again", async () => {
  fresh();
  failures.attach = [`Tab ${TAB.id} is not part of browser session claude-cua-test`];
  assert.deepEqual(await cdp(), { ok: true });
  assert.deepEqual(methods(), ["attach", "claimUserTab", "attach", "executeCdp"]);
});

test("a tab of a session that is over is taken; nothing of that session is closed", async () => {
  fresh(OVER);
  const claimed = await backend.request("claimUserTab", { tabId: TAB.id });
  assert.equal(claimed.id, TAB.id);
  assert.deepEqual(methods(), ["claimUserTab", "getTabs", "finalizeTabs", "claimUserTab"]);
  const finalize = calls.find(call => call.method === "finalizeTabs");
  assert.equal(finalize.params.session_id, OVER);
  assert.deepEqual(finalize.params.keep, [{ tabId: TAB.id, status: "deliverable" }]);
  assert.equal(owner, "claude-cua-test");
});

test("a tab of a running session is refused unless the caller takes it over", async () => {
  fresh(RUNNING);
  await assert.rejects(backend.request("claimUserTab", { tabId: TAB.id }), /in use by another running session .*takeover: true/);
  assert.equal(owner, RUNNING);
  await backend.request("claimUserTab", { tabId: TAB.id, takeover: true });
  assert.equal(owner, "claude-cua-test");
  assert.equal(calls.filter(call => call.method === "claimUserTab").at(-1).params.takeover, undefined);
});

test("a large reply that arrives in pieces is read whole; high-volume network events are dropped", async () => {
  const events = fresh();
  const result = await backend.request("executeCdp", { tabId: TAB.id, method: "Test.big" });
  assert.equal(result.text.length, 300_000);
  assert.deepEqual(events.map(event => event.params.method), ["Network.requestWillBeSent"]);
  // The connection still frames the next reply correctly.
  assert.deepEqual(await cdp(), { ok: true });
});

test("compact: true returns the accessibility tree without inline text boxes and name sources", async () => {
  fresh();
  const full = await backend.request("executeCdp", { tabId: TAB.id, method: "Accessibility.getFullAXTree" });
  assert.equal(full.nodes.length, 3);
  const { nodes } = await backend.request("executeCdp", { tabId: TAB.id, method: "Accessibility.getFullAXTree", compact: true });
  assert.deepEqual(nodes, [
    { nodeId: "1", role: { value: "button" }, backendDOMNodeId: 5, childIds: ["2"], name: { value: "Save" }, properties: [{ name: "focusable", value: { value: true } }] },
    { nodeId: "2", role: { value: "StaticText" }, parentId: "1", backendDOMNodeId: 6, name: { value: "Save" } },
  ]);
});

test("a session that ended without cleaning up is finalized by the next one, keeping what it marked", async () => {
  stateDir = path.join(dir, "sessions");
  mkdirSync(stateDir, { recursive: true });
  writeFileSync(path.join(stateDir, `${OVER}.json`), JSON.stringify({ keep: { [TAB.id]: "handoff", 999: "deliverable" } }));
  writeFileSync(path.join(stateDir, `${RUNNING}.json`), JSON.stringify({ keep: {} }));
  try {
    fresh(OVER);
    await backend.request("createTab", {});
    assert.equal(existsSync(path.join(stateDir, "claude-cua-test.json")), true);
    await backend.sweepEndedSessions();
    for (let i = 0; i < 50 && existsSync(path.join(stateDir, `${OVER}.json`)); i++) await new Promise(resolve => setTimeout(resolve, 20));
    const finalize = calls.filter(call => call.method === "finalizeTabs");
    assert.equal(finalize.length, 1);
    assert.equal(finalize[0].params.session_id, OVER);
    // Only the tab that is still in that session is named; its mark is kept.
    assert.deepEqual(finalize[0].params.keep, [{ tabId: TAB.id, status: "handoff" }]);
    assert.equal(existsSync(path.join(stateDir, `${OVER}.json`)), false);
    assert.equal(existsSync(path.join(stateDir, `${RUNNING}.json`)), true);
    // A clean end leaves no file behind.
    await backend.finalize();
    assert.equal(existsSync(path.join(stateDir, "claude-cua-test.json")), false);
  } finally {
    stateDir = null;
  }
});
