#!/usr/bin/env node
// Tab ownership test against the real extension: a tab held by a session whose server
// was killed is taken by the next session, and a tab held by a running session is
// refused until the caller asks for it. Opens a Chrome tab and closes it at the end.
// On Linux, opening the tab can take focus.

import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { openUserTab, userTabs } from "./chrome.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const site = createServer(async (request, response) => {
  response.writeHead(200, { "content-type": "text/html" }).end(await readFile(path.join(ROOT, "test/fixtures/second.html")));
});
await new Promise(resolve => site.listen(0, "127.0.0.1", resolve));
const URL = `http://127.0.0.1:${site.address().port}/owned.html`;

await openUserTab(URL);
await new Promise(resolve => setTimeout(resolve, 1500));

// The sessions of this test record themselves here, not among the user's sessions.
const STATE = mkdtempSync(path.join(tmpdir(), "claude-cua-takeover-"));

// One MCP server per session; `js` runs code in it and returns the text of the result.
function startSession() {
  const server = spawn(process.execPath, [path.join(ROOT, "bin/claude-cua.mjs"), "mcp"], { stdio: ["pipe", "pipe", "inherit"], env: { ...process.env, CLAUDE_CUA_LOG: "0", CLAUDE_CUA_NOTES: "0", CLAUDE_CUA_STATE_DIR: STATE } });
  const waiting = new Map();
  let buffer = "";
  let nextId = 1;
  server.stdout.setEncoding("utf8");
  server.stdout.on("data", chunk => {
    buffer += chunk;
    for (let newline; (newline = buffer.indexOf("\n")) >= 0;) {
      const message = JSON.parse(buffer.slice(0, newline));
      buffer = buffer.slice(newline + 1);
      waiting.get(message.id)?.(message);
    }
  });
  const rpc = (method, params = {}) => {
    const id = nextId++;
    server.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
    return new Promise(resolve => waiting.set(id, resolve));
  };
  return {
    server,
    ready: rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "takeover-test", version: "1" } }),
    async js(code) {
      const reply = await rpc("tools/call", { name: "js", arguments: { code } });
      return (reply.result?.content ?? []).map(item => item.text ?? "").join("\n");
    },
    end() {
      server.stdin.end();
      return new Promise(resolve => server.on("exit", resolve));
    },
  };
}

const bind = options => `try { var t = await cua.getTab({ url: "${URL}" }, { emit: false${options} }); nodeRepl.write("bound=" + await t.title()); } catch (e) { nodeRepl.write("refused=" + e.message); }`;
const checks = [];
const check = (label, ok, detail) => { checks.push(ok); console.log(`${ok ? "✔" : "✘"} ${label}${ok ? "" : `\n  ${detail}`}`); };

// 1. A session binds the tab, then its server is killed: no cleanup runs.
const killed = startSession();
await killed.ready;
let out = await killed.js(bind(""));
check("first session binds the user tab", /bound=Second Page/.test(out), out);
killed.server.kill("SIGKILL");
await new Promise(resolve => killed.server.on("exit", resolve));

// 2. The next session takes the tab, because the owner is gone.
const second = startSession();
await second.ready;
out = await second.js(bind(""));
check("next session takes the tab of the killed session", /bound=Second Page/.test(out), out);

// 3. A third session is refused while the second one runs, and can take the tab over.
const third = startSession();
await third.ready;
out = await third.js(bind(""));
check("a tab of a running session is refused", /refused=Tab \d+ is in use by another running session/.test(out), out);
out = await third.js(bind(", takeover: true"));
check("takeover: true takes it", /bound=Second Page/.test(out), out);

// 4. The second session lost the tab: its binding says who has it now.
out = await second.js(`try { nodeRepl.write("still=" + await t.title()); } catch (e) { nodeRepl.write("lost=" + e.message); }`);
check("the session that lost the tab gets a clear error", /lost=Tab \d+ is in use by another running session/.test(out), out);

await third.js("await t.close();");
await Promise.all([second.end(), third.end()]);
const left = String((await userTabs()).filter(tab => tab.url === URL).length);
check("the test tab is closed", left === "0", `tabs left: ${left}`);

// 5. A session opens two tabs of its own, marks one to keep, and is killed. The next
// session that takes a tab closes the unmarked one and leaves the kept one open.
let inventory;
const count = name => String(inventory.filter(tab => tab.url === URL.replace("owned.html", name)).length);
const orphaned = startSession();
await orphaned.ready;
out = await orphaned.js(`var a = await cua.createBrowserTab("chrome", "${URL.replace("owned.html", "orphan-closed.html")}", { emit: false });
var b = await cua.createBrowserTab("chrome", "${URL.replace("owned.html", "orphan-kept.html")}", { emit: false });
await b.markDeliverable();
nodeRepl.write("opened=" + await a.title() + "," + await b.title());`);
inventory = await userTabs();
check("a session opens two tabs and keeps one", /opened=Second Page,Second Page/.test(out) && count("orphan-closed.html") === "1" && count("orphan-kept.html") === "1", out);
orphaned.server.kill("SIGKILL");
await new Promise(resolve => orphaned.server.on("exit", resolve));
const cleaner = startSession();
await cleaner.ready;
out = await cleaner.js(`var c = await cua.createBrowserTab("chrome", "${URL.replace("owned.html", "cleaner.html")}", { emit: false });
await cua.waitFor(async () => !(await cua.listTabs({ url: "orphan-closed.html", emit: false })).length, { timeoutMs: 8000 }).catch(() => {});
nodeRepl.write("left=" + (await cua.listTabs({ url: "orphan-", emit: false })).map(tab => tab.url.split("/").pop()).join(","));
var kept = await cua.getTab({ url: "orphan-kept.html" }, { emit: false });
await kept.close();`);
check("the next session closes the killed session's tab and leaves the kept one", /left=orphan-kept\.html$/m.test(out), out);
await cleaner.end();
inventory = await userTabs();
check("nothing of the test is left open", count("orphan-kept.html") === "0" && count("orphan-closed.html") === "0" && count("cleaner.html") === "0", `${count("orphan-kept.html")} ${count("orphan-closed.html")} ${count("cleaner.html")}`);
site.close();
site.closeAllConnections();
rmSync(STATE, { recursive: true, force: true });
process.exit(checks.every(Boolean) ? 0 : 1);
