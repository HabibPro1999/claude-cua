#!/usr/bin/env node
// End-to-end test through the real MCP protocol: a local test site in the user's
// Chrome (through the extension) and Calculator (through the native runtime).
// Usage: node test/e2e.mjs [--only name,name] [--no-apps] [--visible] [--show]   (--show prints each step's output)

import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { evaluateOutside } from "./chrome.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const FIXTURES = path.join(ROOT, "test/fixtures");
const args = process.argv.slice(2);
const only = args.includes("--only") ? args[args.indexOf("--only") + 1].split(",") : null;
const withApps = process.platform === "darwin" && !args.includes("--no-apps");
// --visible also tests real CDP mouse input in a foreground tab; it brings Chrome to the front briefly.
const withVisible = args.includes("--visible");
const show = args.includes("--show");
const frontApp = withVisible && process.platform === "darwin"
  ? execFileSync("osascript", ["-e", 'tell application "System Events" to get name of first application process whose frontmost is true'], { encoding: "utf8" }).trim()
  : null;

const frontWindow = withVisible && process.platform === "linux"
  ? JSON.parse(execFileSync("hyprctl", ["-j", "activewindow"])).address : null;

const DOWNLOAD_NAME = `claude-cua-e2e-${Date.now()}.txt`;
const site = createServer(async (request, response) => {
  const url = new URL(request.url, "http://x");
  // A slow JSON endpoint, for content that arrives from the network after a click.
  if (url.pathname === "/slow") {
    await new Promise(resolve => setTimeout(resolve, Number(url.searchParams.get("ms")) || 500));
    return response.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ value: 42 }));
  }
  // A file that the browser saves instead of showing.
  if (url.pathname === "/download") return response.writeHead(200, { "content-type": "text/plain", "content-disposition": `attachment; filename="${DOWNLOAD_NAME}"` }).end("report\n");
  const name = path.basename(url.pathname) || "form.html";
  let body;
  try { body = await readFile(path.join(FIXTURES, name)); } catch { return response.writeHead(404).end("not found"); }
  response.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end(body);
});
await new Promise(resolve => site.listen(0, "127.0.0.1", resolve));
const BASE = `http://127.0.0.1:${site.address().port}`;

// Learned notes go to a temporary directory, with one note for the test site.
const NOTES = mkdtempSync(path.join(tmpdir(), "claude-cua-e2e-notes-"));
mkdirSync(path.join(NOTES, "sites"));
writeFileSync(path.join(NOTES, "sites/127.0.0.1.md"), "---\nname: Test site\nhosts: 127.0.0.1\n---\n- (2026-01-01) The Save button is under the form\n");

const server = spawn(process.env.CLAUDE_CUA_PROGRAM ?? path.join(ROOT, "bin/claude-cua.mjs"), ["mcp"], { stdio: ["pipe", "pipe", "inherit"], env: { ...process.env, CLAUDE_CUA_NOTES_DIR: NOTES, CLAUDE_CUA_LOG_DIR: path.join(NOTES, "log"), CLAUDE_CUA_STATE_DIR: path.join(NOTES, "sessions") } });
let buffer = "";
const waiting = new Map();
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
function rpc(method, params = {}) {
  const id = nextId++;
  server.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
  return new Promise(resolve => waiting.set(id, resolve));
}
async function js(code, timeoutMs = 120_000) {
  const reply = await rpc("tools/call", { name: "js", arguments: { code, timeout_ms: timeoutMs } });
  const content = reply.result?.content ?? [];
  return {
    text: content.filter(item => item.type === "text").map(item => item.text).join("\n"),
    images: content.filter(item => item.type === "image"),
    isError: Boolean(reply.result?.isError) || Boolean(reply.error),
    error: reply.error?.message,
  };
}

const steps = [
  {
    name: "open",
    code: `var tab = await cua.createBrowserTab("chrome", "${BASE}/form.html");`,
    expect: [/## Tab \(Chrome/, /CUA Test Page/, /textbox "Email"/, /button "Save"/, /combobox "Plan"/, /Notes for Test site \(127\.0\.0\.1:\d+\)[^]*The Save button is under the form[^]*\nTab \d+ "CUA Test Page"/],
  },
  {
    name: "indexed-actions",
    code: `var tree = await tab.getAXState({ emit: false });
var idx = re => { const line = tree.split("\\n").find(l => re.test(l)); if (!line) throw new Error("no line for " + re); return Number(/\\[(\\d+)\\]/.exec(line)[1]); };
await tab.typeText(idx(/textbox "Email"/), "a@b.co");
await tab.setValue(idx(/combobox "Plan"/), "Pro");
await tab.click(idx(/checkbox "Accept terms"/));
await tab.click(idx(/button "Save"/));
await tab.getAXState();`,
    expect: [/changes since the last state/, /Saved a@b\.co plan=pro terms=true/],
  },
  {
    name: "locators",
    code: `var status = tab.getByRole("status");
await tab.getByLabel("Email").fill("c@d.co");
await tab.getByTestId("save").click();
nodeRepl.write("status=" + await status.innerText());
nodeRepl.write("items=" + await tab.locator("#long li").count());
nodeRepl.write("item=" + await tab.getByText("Item 42", { exact: true }).innerText());
nodeRepl.write("heading=" + await tab.getByRole("heading", { level: 1 }).innerText());
try { await tab.getByRole("button").click({ timeoutMs: 500 }); } catch (e) { nodeRepl.write("strict=" + e.message.split(":")[0]); }`,
    expect: [/status=Saved c@d\.co/, /items=60/, /item=Item 42/, /heading=CUA Test Page/, /strict=.*matched \d+ elements/],
  },
  {
    name: "keys-paste-select",
    code: `await tab.getByLabel("Notes").fill("line one");
await tab.pressKey(await tab.getByLabel("Notes").index(), "cmd+Return");
nodeRepl.write("keys=" + await tab.getByRole("status").innerText());
await tab.selectText(await tab.getByLabel("Notes").index(), "one");
nodeRepl.write("selection=" + await tab.evaluate(() => { const t = document.getElementById("notes"); return t.value.slice(t.selectionStart, t.selectionEnd); }));
await tab.paste(await tab.getByLabel("Editor").index(), "<b>bold</b> text", { format: "html" });
nodeRepl.write("editor=" + await tab.getByLabel("Editor").evaluate(el => el.innerHTML));
await tab.typeText(await tab.getByLabel("Notes").index(), " and two");
nodeRepl.write("notes=" + await tab.getByLabel("Notes").inputValue());`,
    // typeText replaces the selected word "one", like a user typing over a selection.
    expect: [/keys=cmd\+enter pressed/, /selection=one/, /editor=.*<b>bold<\/b>/, /notes=line  and two/],
  },
  {
    name: "regex-labels-redeclare-hints",
    // `const status` repeats a name that the "locators" step declared with var.
    code: `const status = tab.getByRole("status");
await tab.getByLabel(/^Em/).fill("re@x.y");
nodeRepl.write("regex-label=" + await tab.getByLabel("Email").inputValue());
nodeRepl.write("regex-placeholder=" + await tab.getByPlaceholder(/EXAMPLE\\.com$/i).count());
try { await tab.getByLabel(/nothing like this/).click({ timeoutMs: 300 }); } catch (e) { nodeRepl.write("described=" + e.message); }
try { await tab.screenshot(); } catch (e) { nodeRepl.write("hint=" + e.message); }
try { await status.isHidden(); } catch (e) { nodeRepl.write("locator-hint=" + e.message); }
try { cua.newTab("x"); } catch (e) { nodeRepl.write("cua-hint=" + e.message); }`,
    expect: [/regex-label=re@x\.y/, /regex-placeholder=1/, /described=tab\.getByLabel\(\/nothing like this\/\) matched no elements/,
      /hint=tab\.screenshot does not exist\. Use tab\.getScreenshot\(\)/, /locator-hint=locator\.isHidden does not exist/, /cua-hint=cua\.newTab does not exist\. Use cua\.createBrowserTab/],
  },
  {
    name: "multiline-typing-never-sends",
    code: `const status = 1;
await tab.typeText(await tab.getByLabel("Message").index(), "line one\\nline two");
nodeRepl.write("chat=" + JSON.stringify(await tab.getByLabel("Message").innerText()) + " sent=" + await tab.evaluate(() => window.sent));
await tab.getByLabel("Notes").fill("");
await tab.typeText(await tab.getByLabel("Notes").index(), "a\\nb");
nodeRepl.write("notes=" + JSON.stringify(await tab.getByLabel("Notes").inputValue()));
await tab.pressKey(await tab.getByLabel("Message").index(), "Return");
nodeRepl.write("after-return sent=" + await tab.evaluate(() => window.sent));
await tab.typeText(await tab.getByLabel("Email").index(), "\\n");
nodeRepl.write("submit=" + await tab.getByRole("status").innerText());`,
    expect: [/chat="line one\\nline two" sent=0/, /notes="a\\nb"/, /after-return sent=1/, /submit=Saved re@x\.y/],
  },
  {
    name: "boxless-elements",
    // An <option> of a closed select and a display: none element have no box to click.
    code: `await tab.click(await tab.getByRole("option", { name: "Team" }).index({ visible: false }));
nodeRepl.write("option=" + await tab.getByLabel("Plan").inputValue() + " changes=" + await tab.evaluate(() => window.planChanges));
await tab.click(await tab.locator("#hidden-action").index({ visible: false }));
nodeRepl.write("hidden=" + await tab.getByRole("status").innerText());
try { await tab.hover(await tab.getByRole("option", { name: "Pro" }).index({ visible: false })); nodeRepl.write("hover=ok"); } catch (e) { nodeRepl.write("hover=" + e.message); }`,
    expect: [/option=team changes=\d+/, /hidden=hidden action ran/, /hover=ok/],
  },
  {
    name: "dialog",
    code: `await tab.getByRole("button", { name: "Delete all" }).click();
nodeRepl.write("first=" + await tab.getByRole("status").innerText());
await tab.getAXState({ disableDiffing: true, emit: false }).then(s => nodeRepl.write(s.split("\\n").slice(0, 3).join("\\n")));
await tab.handleNextDialog({ accept: true });
await tab.getByRole("button", { name: "Delete all" }).click();
nodeRepl.write("second=" + await tab.getByRole("status").innerText());`,
    expect: [/first=Kept/, /Dialog: confirm "Delete everything\?" → dismissed/, /second=Deleted/],
  },
  {
    // The answers hold only while the agent works in the page: after that the browser asks for itself.
    name: "dialog-after-the-hold",
    code: `await tab.evaluate(() => { __claudeCuaDialogs.until = 0; });
await tab.getByRole("button", { name: "Delete all" }).click();
nodeRepl.write("native=" + JSON.stringify(await cua.waitFor(() => tab.dialog, { timeoutMs: 5000 })));
await tab.acceptDialog();
nodeRepl.write("answered=" + await tab.getByRole("status").innerText());
await tab.evaluate(() => { __claudeCuaDialogs.hold(Date.now() + 30000); });`,
    expect: [/native=\{"type":"confirm","message":"Delete everything\?"/, /answered=Deleted/],
  },
  {
    name: "screenshot-coordinates",
    code: `await tab.getByLabel("Email").fill("coords@x.y");
var shot = await tab.getScreenshot();
var box = await tab.getByTestId("save").boundingBox();
var ratio = await tab.evaluate(() => Math.min(1, 1440 / Math.max(innerWidth, innerHeight)));
await tab.click([(box.x + box.width / 2) * ratio, (box.y + box.height / 2) * ratio]);
nodeRepl.write("shot=" + shot.length + " status=" + await tab.getByRole("status").innerText());`,
    expect: [/status=Saved coords@x\.y/],
    images: 1,
  },
  {
    name: "scroll-console-upload",
    code: `await tab.scroll(null, "down", 2);
nodeRepl.write("scrollY>0=" + (await tab.evaluate(() => scrollY) > 0));
nodeRepl.write("logged=" + tab.consoleLogs().some(l => l.text.includes("saved")));
try {
  await tab.getByLabel("Upload").setInputFiles(["${path.join(FIXTURES, "second.html")}"]);
  nodeRepl.write("upload=" + await tab.locator("#upload-name").innerText());
} catch (e) { nodeRepl.write("upload-blocked=" + e.message); }`,
    // Upload needs "Allow access to file URLs" on the extension; without it the error must say so.
    expect: [/scrollY>0=true/, /logged=true/, /upload=Uploaded second\.html|upload-blocked=File upload is blocked by Chrome/],
  },
  {
    name: "navigation",
    code: `await tab.getByRole("link", { name: "Go to second page" }).click();
await tab.getAXState();
await tab.back();
nodeRepl.write("back=" + await tab.title());`,
    expect: [/Second Page/, /You arrived/, /back=CUA Test Page/],
    reject: [/changes since the last state/],
  },
  {
    name: "read-text-markdown-table",
    code: `await tab.goto("${BASE}/data.html");
var guide = tab.locator("#guide");
await guide.getMarkdown();
var text = await tab.getText({ maxChars: 60, emit: false });
nodeRepl.write("slice=" + JSON.stringify(text) + " len=" + text.length);
await tab.getText({ offset: 20, maxChars: 30 });
var table = await tab.getTable({ maxRows: 3 });
nodeRepl.write("table=" + JSON.stringify(table.headers) + " rows=" + table.rows.length + "/" + table.totalRows + " first=" + table.rows[0].join(","));
nodeRepl.write("repeat-start"); nodeRepl.write(await tab.getMarkdown()); nodeRepl.write("repeat-end");
nodeRepl.write("count=" + await tab.locator("#feed li").count() + " in-scope=" + await tab.locator("#services").locator("td").count());`,
    expect: [/# Deploy guide/, /Run `npm run deploy` to ship\. Read the \[second page\]\(http:\/\/127\.0\.0\.1:\d+\/second\.html\) for \*\*details\*\*\./,
      /- Build the app\n- Push the image\n {2}1\. Tag it\n {2}2\. Upload it/, /```\nline one\n {2}line two\n```/, /len=60/, /more characters \(\d+ in all\)\. Continue with \{ offset: 50 \}/,
      /Table "Services": 30 rows × 3 columns/, /Name \| Status \| Region\nsvc-1 \| Live \| eu-1/, /… 27 more rows/, /table=\["Name","Status","Region"\] rows=3\/30 first=svc-1,Live,eu-1/,
      /count=80 in-scope=90/],
    reject: [/Hidden paragraph/, /never text/, /repeat-start\n[^]*# Deploy guide[^]*# Deploy guide[^]*repeat-end/],
  },
  {
    name: "narrow-states-and-find",
    code: `await tab.locator("section[aria-label=Billing]").getAXState();
nodeRepl.write("---viewport");
await tab.getAXState({ viewport: true });
nodeRepl.write("---interactive");
await tab.getAXState({ interactive: true, viewport: true });
nodeRepl.write("---find");
var hits = await tab.find("svc-7");
await tab.find(/receipt|invoice/i, { role: "button" });
await tab.click(hits[0].index);
await tab.find("no such thing anywhere");
nodeRepl.write("---budget");
await tab.getAXState({ maxChars: 600, disableDiffing: true });
nodeRepl.write("---card");
var card = (await tab.find("usage card", { emit: false }))[0];
await tab.click(card.index);
nodeRepl.write("card=" + await tab.locator("#card-status").getText({ emit: false }));`,
    expect: [/\(only the subtree of <section> "Billing/, /---viewport[^]*heading "Deploy guide"[^]*\(only the viewport; not shown: \d+ above, \d+ below/,
      /---interactive[^]*\(only elements you can operate[^]*button "Pay invoice"[^]*clickable: Open usage card/,
      /1 match for "svc-7" in tab \d+:\n\[\d+\] .*svc-7.*\(in .*table "Services"/, /2 matches for \/receipt\|invoice\/i \{ role: "button" \}/, /No element matches "no such thing anywhere"/,
      /---budget[^]*… \d+ more lines not shown\. Narrow the view/, /card=card opened/],
    reject: [/---viewport[^]*Bottom action[^]*---interactive/, /---interactive[^]*text "[^]*---find/, /\(only the subtree[^]*svc-1[^]*---viewport/],
  },
  {
    name: "waits-and-network-settle",
    code: `var t0 = Date.now();
await tab.getByRole("button", { name: "Load report" }).click();
nodeRepl.write("after-click=" + await tab.locator("#report").getText({ emit: false }) + " ms=" + (Date.now() - t0));
await tab.getByRole("button", { name: "Start job" }).click();
nodeRepl.write("waited=" + await tab.waitForText(/Job (finished|failed)/));
await tab.getByRole("button", { name: "Start job" }).click();
nodeRepl.write("fn=" + JSON.stringify(await tab.waitForFunction(() => window.jobDone, { timeoutMs: 5000 })));
await tab.waitForText("Job finished", { gone: true, timeout: 50 }).catch(e => nodeRepl.write("gone=" + e.message));
await tab.reload();
await tab.getByRole("button", { name: "Load report" }).click();
await tab.waitForNetworkIdle();
nodeRepl.write("idle=" + await tab.evaluate(() => document.getElementById("report").textContent));
var n = 0;
nodeRepl.write("poll=" + await cua.waitFor(() => ++n >= 3 && "third", { intervalMs: 20 }));
await cua.waitFor(() => false, { timeoutMs: 100, intervalMs: 20 }).catch(e => nodeRepl.write("poll-timeout=" + e.message));
await tab.getScreenshot({ target: tab.locator("#services") });
await tab.click([20, 20]);
var before = Date.now();
for (let i = 0; i < 5; i++) await tab.getByRole("button", { name: "Pay invoice" }).isVisible();
nodeRepl.write("five-role-reads-ms=" + (Date.now() - before));
await tab.goto("${BASE}/form.html");`,
    expect: [/after-click=Report ready: 42 ms=\d+/, /waited=Job finished/, /fn=\{"code":0\}/, /gone=The text "Job finished" did not go away within 50 ms/,
      /idle=Report ready: 42/, /poll=third/, /poll-timeout=cua\.waitFor: the condition was not met within 100 ms/, /five-role-reads-ms=\d+/],
    images: 1,
  },
  {
    // Actions do not wait for a page that did nothing, and do wait for one that is loading.
    name: "waits-between-actions",
    code: `await tab.goto("${BASE}/waits.html");
await tab.getByLabel("Country").fill("France");
await tab.getByLabel("City").fill("Paris");
nodeRepl.write("city=" + await tab.locator("#city").inputValue() + " " + await tab.locator("#city").getAttribute("class"));
let t = Date.now();
for (const name of ["One", "Two", "Three", "Four", "Five"]) await tab.getByLabel(name).fill(name);
nodeRepl.write("five-fills-ms=" + (Date.now() - t));
t = Date.now();
for (let i = 0; i < 3; i++) await tab.getByRole("button").click();
nodeRepl.write("three-clicks-ms=" + (Date.now() - t) + " " + await tab.getByRole("button").innerText());
await tab.goto("${BASE}/form.html");`,
    expect: [/city=Paris loaded/, /five-fills-ms=\d+/, /three-clicks-ms=\d+ Clicked 3/],
  },
  {
    name: "wait-stops-with-the-call",
    // The wait is longer than the call; the call's timeout ends it and the bindings stay.
    code: `await tab.waitForText("this text never appears", { timeoutMs: 60000 });`,
    timeoutMs: 1500,
    error: /js execution timed out after 1500 ms\. The running code was stopped; bindings are kept\./,
  },
  {
    name: "bindings-after-stopped-wait",
    code: `nodeRepl.write("title=" + await tab.title());`,
    expect: [/title=CUA Test Page/],
  },
  {
    name: "site-notes",
    code: `await cua.addNote(tab, "Plan is a native select: use setValue");
await cua.addNote(tab, "plan is a native select: use setValue");
await tab.getAXState({ disableDiffing: true });
nodeRepl.write("---again");
await cua.notes(tab);
try { await cua.addNote(tab, "token " + "a1".repeat(20)); } catch (e) { nodeRepl.write("refused=" + e.message); }
// A new session that binds without a state gets the notes with its first read.
var other = await cua.createBrowserTab("chrome", "http://localhost:" + new URL(await tab.url()).port + "/second.html", { emit: false });
await cua.addNote(other, "Reached through localhost");
nodeRepl.write("---localhost");
await other.find("page");
await other.close();`,
    expect: [/Note saved for 127\.0\.0\.1:\d+ in .*127\.0\.0\.1\.md/, /That note is already in/, /---again\nNotes for Test site[^]*The Save button is under the form\n- \(\d{4}-\d\d-\d\d\) Plan is a native select: use setValue\n/, /refused=.*placeholder/, /---localhost\nNotes for localhost:\d+, kept[^]*Reached through localhost/],
    reject: [/Notes for Test site[^]*---again/],
  },
  {
    // Frames are part of the tree: a same-origin frame, and a frame of another site
    // (another process, reached through a child session of the tab's debugger).
    name: "frames-in-the-tree",
    code: `await tab.goto("${BASE}/frames.html");
await tab.getAXState({ disableDiffing: true });
await tab.getByRole("button", { name: "Same button" }).click();
nodeRepl.write("same=" + await tab.getByRole("button", { name: "Same clicked" }).count());
await tab.getByRole("button", { name: "Cross button" }).click();
nodeRepl.write("cross=" + await tab.waitForText("message: clicked"));
await tab.getByLabel("Cross field").fill("by label");
nodeRepl.write("label=" + await tab.waitForText("message: typed by label"));
await tab.typeText(tab.getByRole("textbox", { name: "Cross field" }), " and keys");
nodeRepl.write("keys=" + await tab.waitForText("message: typed by label and keys"));
nodeRepl.write("counts=" + [await tab.getByText("Inside the same-origin frame").count(), await tab.getByText("Cross button").count(), await tab.locator("input[aria-label]").count(), await tab.locator("#same").locator("button").count()].join(","));
nodeRepl.write("scoped=" + await tab.locator("#cross").getByRole("textbox", { name: "Cross field" }).inputValue());
nodeRepl.write("---text\\n" + await tab.getText({ emit: false }));
nodeRepl.write("---frame\\n" + await tab.getText(tab.locator("#cross"), { emit: false }));
nodeRepl.write("---controls\\n" + await tab.getAXState({ interactive: true, viewport: true, emit: false }));
const box = await tab.getByRole("button", { name: "Cross button" }).boundingBox();
nodeRepl.write("box=" + [box.width, box.height, box.x > 400, box.y > 0].join(","));
const png = await tab.getScreenshot({ target: tab.getByRole("button", { name: "Cross button" }), padding: 0, format: "png", emit: false });
const view = new DataView(png.buffer, png.byteOffset);
nodeRepl.write("shot=" + (view.getUint32(16) / view.getUint32(20)).toFixed(2));
await tab.waitForText("Cross button");`,
    expect: [
      /\[\d+\] Iframe "Same origin"\n\s+\[\d+\] button "Same button"\n\s+\[\d+\] paragraph: Inside the same-origin frame/,
      /\[\d+\] Iframe "Other origin"\n\s+\[\d+\] button "Cross button"\n\s+\[\d+\] textbox "Cross field"/,
      /same=1/, /cross=message: clicked/, /label=message: typed by label/, /keys=message: typed by label and keys/, /counts=1,1,1,1/, /scoped=by label and keys/,
      /---text[^]*Same clicked\n+Inside the same-origin frame[^]*\[frame: Other origin\]\nCross button\n\[end of frame\][^]*---frame\nCross button\n---controls/,
      /---controls[^]*button "Same clicked"[^]*button "Cross button"[^]*textbox "Cross field"/, /box=400,60,true,true/, /shot=6\.67/,
    ],
    reject: [/frame content not shown/, /RootWebArea "Inner"/],
  },
  {
    // Paste and newlines follow the focus into frames; nothing is pasted in silence.
    name: "paste-and-newlines-in-frames",
    code: `await tab.getByLabel("Cross field").fill("");
await tab.paste(tab.getByRole("textbox", { name: "Cross field" }), "pasted");
nodeRepl.write("cross=" + await tab.waitForText("message: typed pasted"));
await tab.paste(null, " twice");
nodeRepl.write("focused=" + await tab.waitForText("message: typed pasted twice"));
await tab.paste(tab.locator("#same-field"), "same");
nodeRepl.write("same=" + await tab.locator("#same-field").inputValue());
const composer = tab.getByRole("textbox", { name: "Cross message" });
await tab.typeText(composer, "one\\ntwo");
nodeRepl.write("composer=" + JSON.stringify(await composer.inputValue()) + " " + await tab.locator("#log").innerText());
await tab.evaluate(() => { document.activeElement?.blur(); });
try { await tab.paste(null, "lost"); } catch (e) { nodeRepl.write("nowhere=" + e.message); }
await tab.getByLabel("Cross field").fill("by label and keys");`,
    expect: [/cross=message: typed pasted/, /focused=message: typed pasted twice/, /same=same/, /composer="one\\ntwo" message: typed pasted twice/, /nowhere=Nothing was pasted/],
  },
  {
    // A new session that binds a tab which already holds a frame of another site
    // gets that frame with its first state.
    name: "frames-after-rebind",
    reset: true,
    code: `var tab = await cua.getTab({ url: "/frames.html" }, { emit: false });
await tab.getAXState();
nodeRepl.write("field=" + await tab.getByRole("textbox", { name: "Cross field" }).inputValue());`,
    expect: [/\[\d+\] Iframe "Other origin"\n\s+\[\d+\] button "Cross button"/, /field=by label and keys/],
  },
  {
    name: "shadow-dom",
    code: `nodeRepl.write("css=" + await tab.locator("button.shadow-button").count());
await tab.getByLabel("Shadow field").fill("deep");
await tab.locator("input.shadow-input").type(" value");
nodeRepl.write("label=" + await tab.locator("#shadow-log").innerText());
await tab.locator("#host").locator("button").click();
nodeRepl.write("click=" + await tab.locator("#shadow-log").innerText());`,
    expect: [/css=1/, /label=shadow: deep value/, /click=shadow: clicked/],
  },
  {
    // What still needs coordinates (a canvas, a frame that cannot be attached) and a tab that a click opens.
    name: "coordinates-and-popup",
    code: `const png = await tab.getScreenshot({ target: tab.locator("#cross"), padding: 0, format: "png", emit: false });
const size = new DataView(png.buffer, png.byteOffset, png.byteLength);
const w = size.getUint32(16), h = size.getUint32(20);
await tab.evaluate(() => { document.getElementById("log").textContent = "reset"; });
// A click sent right after the load can come before the frame takes input: check, and click again.
let clicks = 0;
const clicked = await cua.waitFor(async () => { clicks++; await tab.click([w / 2, h / 4]); return tab.waitForText("message: clicked", { timeoutMs: 1500 }); }, { timeoutMs: 12000, intervalMs: 100 });
nodeRepl.write("cross=" + clicked);
const popup = await tab.waitForPopup(() => tab.getByRole("link", { name: /new tab/ }).click(), { emit: false });
nodeRepl.write("popup=" + await popup.title() + " listed=" + (await cua.listTabs({ url: "/second.html", emit: false })).length);
await popup.close();
try { await tab.waitForPopup(() => tab.getByRole("heading").click(), { timeoutMs: 600 }); } catch (e) { nodeRepl.write("none=" + e.message); }`,
    expect: [/cross=message: clicked/, /popup=Second Page listed=1/, /none=No new tab opened within 600 ms/],
  },
  {
    name: "network-log-and-files",
    code: `await tab.goto("${BASE}/data.html");
const response = await tab.waitForResponse("/slow", () => tab.getByRole("button", { name: "Load report" }).click());
nodeRepl.write("response=" + [response.status, response.method, response.type, response.body.value].join(","));
const logged = await tab.requests({ url: /slow/ });
nodeRepl.write("body=" + JSON.stringify(await tab.responseBody(logged.at(-1).id)));
nodeRepl.write("documents=" + (await tab.requests({ type: "document", emit: false })).some(entry => entry.url.endsWith("/data.html") && entry.status === 200));
try { await tab.waitForResponse("/never", { timeoutMs: 400 }); } catch (e) { nodeRepl.write("timeout=" + e.message); }
const file = require("node:path").join(require("node:os").tmpdir(), "claude-cua-e2e-shot.jpg");
await tab.getScreenshot({ path: file, emit: false });
nodeRepl.write("shot=" + (require("node:fs").statSync(file).size > 1000));
require("node:fs").rmSync(file);
nodeRepl.write("clipboard=" + typeof (await cua.readClipboard()));
await tab.goto("${BASE}/frames.html");
const download = await tab.waitForDownload(() => tab.getByRole("link", { name: "Download report" }).click(), { timeoutMs: 15000 });
nodeRepl.write("download=" + download.path);
await tab.goto("${BASE}/form.html");`,
    expect: [/response=200,GET,fetch,42/, /\d+ requests? in tab \d+[^]*GET 200 fetch \d+ms {2}http:\/\/127\.0\.0\.1:\d+\/slow\?ms=900/, /body=\{"value":42\}/, /documents=true/, /timeout=No response matched "\/never" within 400 ms/, /shot=true/, /clipboard=string/, /download=\/.*claude-cua-e2e-\d+/],
    cleanup: output => { const saved = /download=(\/.*claude-cua-e2e-[^\n]*)/.exec(output)?.[1]; if (saved) rmSync(saved, { force: true }); },
  },
  {
    name: "visible-real-mouse",
    visible: true,
    code: `await tab.activate();
nodeRepl.write("visibility=" + await tab.evaluate(() => document.visibilityState));
await tab.getByLabel("Email").fill("real@mouse.io");
await tab.getByTestId("save").click();
nodeRepl.write("status=" + await tab.getByRole("status").innerText());
await tab.scroll(null, "down", 1);
nodeRepl.write("scrolled=" + (await tab.evaluate(() => scrollY) > 0));`,
    expect: [/visibility=visible/, /status=Saved real@mouse\.io/, /scrolled=true/],
  },
  {
    name: "apps-and-browser",
    apps: true,
    code: `var calc = await cua.getApp("Calculator", { emit: false });
// The clear key is "AllClear" on an empty display and "Clear" after input.
for (const ids of [["AllClear", "Clear"], ["Six"], ["Multiply"], ["Seven"], ["Equals"]]) {
  const line = (await calc.getAXState({ emit: false })).split("\\n").find(l => ids.some(id => l.trim().endsWith("ID: " + id)));
  await calc.click(Number(line.trim().split(" ")[0]));
}
var t = await calc.getAXState({ emit: false });
nodeRepl.write("calc=" + (t.match(/text \\u200e?(\\d+)\\s*$/m)?.[1] ?? t.split("\\n").filter(l => / text /.test(l)).join("|")));
await tab.getByLabel("Email").fill("from-calc@x.y");
await tab.getByTestId("save").click();
nodeRepl.write("both=" + await tab.getByRole("status").innerText());
await calc.pressKey(null, "Escape");
await calc.pressKey(["1", "ArrowUp"]);
try { await calc.pressKey("cmd+comma"); } catch (e) { nodeRepl.write("chord=" + e.message); }
try { await calc.screenshot(); } catch (e) { nodeRepl.write("app-hint=" + e.message); }
var found = await calc.find("Equals");
nodeRepl.write("app-find=" + found.length + " index=" + Number.isInteger(found[0].index));
nodeRepl.write("app-wait=" + await cua.waitFor(async () => (await calc.getAXState({ emit: false })).includes("ID: Equals") && "ready", { timeoutMs: 5000 }));
nodeRepl.write("menus=" + (await calc.menuItems()).includes("View"));
await calc.menu("view", "scientific");
nodeRepl.write("menu=" + (await calc.waitForText(/ID: Sine/, { timeoutMs: 5000 })).includes("Sine"));
await calc.menu("View", "Basic");
nodeRepl.write("gone=" + await calc.waitForText(/ID: Sine/, { gone: true, timeoutMs: 5000 }));
try { await calc.menu("View", "Nope"); } catch (e) { nodeRepl.write("no-item=" + e.message); }
nodeRepl.write("windows=" + (await calc.windows({ emit: false })).join("|"));
await calc.pressKey("Escape");`,
    expect: [/Menu bar of Calculator: .*View/, /menus=true/, /menu=true/, /gone=true/, /no-item=No item "Nope" in the menu View\. It has: Basic, Scientific/, /windows=Calculator/, /calc=.*42/, /both=Saved from-calc@x\.y/, /chord=The app runtime cannot press "," with modifiers.*app\.menu\(/, /app-hint=app\.screenshot does not exist\. Use app\.getScreenshot\(\)/,
      /1 match for "Equals" in Calculator:\n\d+ button .*ID: Equals.*\(in /, /app-find=1 index=true/, /app-wait=ready/],
  },
  {
    name: "reset-rebind",
    reset: true,
    code: `var tabs = await cua.listTabs({ emit: false });
var mine = tabs.find(t => t.session && t.url.startsWith("${BASE}"));
var tab = await cua.getTab(mine.id, { emit: false });
nodeRepl.write("rebound=" + await tab.title());`,
    expect: [/rebound=CUA Test Page/],
  },
  {
    name: "finalize",
    code: `await cua.finalizeTabs([]);
var left = (await cua.listTabs({ emit: false })).filter(t => t.url.startsWith("${BASE}"));
nodeRepl.write("left=" + left.length);`,
    expect: [/left=0/],
  },
  {
    name: "dialogs-end-with-the-session",
    code: `var kept = await cua.createBrowserTab("chrome", "${BASE}/form.html?kept", { emit: false });
await kept.getByRole("button", { name: "Delete all" }).click();
nodeRepl.write("answered=" + (await kept.dialogs()).length);
await kept.markDeliverable();
await cua.finalizeTabs();`,
    expect: [/answered=1/],
    check: async () => {
      const seen = await evaluateOutside(`${BASE}/form.html?kept`, "[String(confirm), __claudeCuaDialogs.log.length].join(' ')");
      return /native code/.test(seen) && / 0$/.test(seen) ? null : `the page still answers dialogs for the agent: ${seen}`;
    },
  },
  {
    name: "close-kept-tab",
    code: `var kept = await cua.getTab({ url: "${BASE}/form.html?kept" }, { emit: false });
nodeRepl.write("old-dialogs=" + (await kept.getAXState({ emit: false })).includes("Dialog:"));
await kept.close();`,
    expect: [/old-dialogs=false/],
  },
];

let failed = 0;
const started = Date.now();
await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "e2e", version: "1" } });
server.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" })}\n`);
const tools = (await rpc("tools/list")).result.tools.map(tool => tool.name);
console.log(`tools: ${tools.join(", ")}`);

for (const step of steps) {
  if (only && !only.includes(step.name)) continue;
  if (step.apps && !withApps) continue;
  if (step.visible && !withVisible) continue;
  if (step.reset) await rpc("tools/call", { name: "js_reset", arguments: {} });
  const t0 = Date.now();
  const result = await js(step.code, step.timeoutMs);
  const problems = [];
  if (step.error) { if (!step.error.test(result.text)) problems.push(`missing error ${step.error}`); }
  else if (result.isError) problems.push(`error: ${result.error ?? result.text.split("\n").filter(l => l.startsWith("Error")).join(" ")}`);
  for (const pattern of step.expect ?? []) if (!pattern.test(result.text)) problems.push(`missing ${pattern}`);
  for (const pattern of step.reject ?? []) if (pattern.test(result.text)) problems.push(`unexpected ${pattern}`);
  const checked = problems.length ? null : await step.check?.(result.text);
  if (checked) problems.push(checked);
  if (step.images && result.images.length < step.images) problems.push(`expected ${step.images} image(s), got ${result.images.length}`);
  const ms = Date.now() - t0;
  if (problems.length) {
    failed++;
    console.log(`✘ ${step.name} (${ms} ms)\n  ${problems.join("\n  ")}\n  --- output ---\n${result.text.split("\n").slice(-25).map(l => `  | ${l}`).join("\n")}`);
  } else {
    console.log(`✔ ${step.name} (${ms} ms, ${result.text.length} chars)`);
  }
  step.cleanup?.(result.text);
  if (show) console.log(result.text.split("\n").map(l => `  | ${l}`).join("\n"));
}

server.stdin.end();
await new Promise(resolve => server.on("exit", resolve));
site.close();
// Every js call left one line in the call log, without code or page content.
if (!only) {
  const logged = readFileSync(path.join(NOTES, "log/calls.jsonl"), "utf8").trim().split("\n").map(line => JSON.parse(line));
  const good = logged.length >= steps.length - 4 && logged.every(entry => entry.ms >= 0 && entry.outChars >= 0 && entry.code === undefined) && logged.some(entry => entry.hosts?.[0]?.startsWith("127.0.0.1"));
  console.log(`${good ? "✔" : "✘"} call log (${logged.length} lines)`);
  if (!good) failed++;
}
rmSync(NOTES, { recursive: true, force: true });
// Give focus back to the app that was in front before the visible-tab step.
if (/^0x[\da-f]+$/i.test(frontWindow)) execFileSync("hyprctl", ["dispatch", `hl.dsp.focus({ window = "address:${frontWindow}" })`]);
if (frontApp) execFileSync("osascript", ["-e", `tell application ${JSON.stringify(frontApp)} to activate`]);
console.log(`${failed ? `${failed} failed` : "all passed"} in ${((Date.now() - started) / 1000).toFixed(1)} s`);
process.exit(failed ? 1 : 0);
