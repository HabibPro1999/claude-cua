// What the model is shown: narrowed accessibility trees, search, layout from a DOM
// snapshot, app state search, and the output rules of the REPL session.

import assert from "node:assert/strict";
import { test } from "node:test";
import { searchLines } from "../../src/apps/app.mjs";
import { compactSnapshot } from "../../src/backends/browser.mjs";
import { ElementRegistry, renderAXTree, searchAXTree } from "../../src/browser/axtree.mjs";
import { PersistentJavaScriptSession } from "../../src/repl/session.mjs";

const node = (nodeId, parentId, role, name, childIds = [], extra = {}) => ({
  nodeId: String(nodeId), ...(parentId ? { parentId: String(parentId) } : {}), role: { value: role }, ...(name === null ? {} : { name: { value: name } }),
  childIds: childIds.map(String), backendDOMNodeId: 100 + nodeId, ...extra,
});
const focusable = { properties: [{ name: "focusable", value: { value: true } }] };

// A page with a dialog, a list of two cards, and a clickable <div> without a role.
const PAGE = [
  node(1, null, "RootWebArea", "Shop", [2, 5, 14]),
  node(2, 1, "dialog", "Cookies", [3, 4]),
  node(3, 2, "StaticText", "We use cookies"),
  node(4, 2, "button", "Accept", [], focusable),
  node(5, 1, "list", null, [6, 10]),
  node(6, 5, "listitem", null, [7, 8, 9]),
  node(7, 6, "StaticText", "Red shoes"),
  node(8, 6, "StaticText", "   "),
  node(9, 6, "button", "Buy", [], focusable),
  node(10, 5, "listitem", null, [11, 12]),
  node(11, 10, "StaticText", "Blue hat"),
  node(12, 10, "button", "Buy", [], focusable),
  node(14, 1, "generic", null, [15]),
  node(15, 14, "StaticText", "Open cart"),
];

test("a full state skips text that is only whitespace", () => {
  const { text } = renderAXTree(PAGE, new ElementRegistry());
  assert.doesNotMatch(text, /text ""/);
  assert.match(text, /listitem\n {6}\[\d+\] text "Red shoes"\n {6}\[\d+\] button "Buy"/);
});

test("root renders one element's subtree with the indices of the full tree", () => {
  const registry = new ElementRegistry();
  const full = renderAXTree(PAGE, registry).text;
  const scoped = renderAXTree(PAGE, registry, { root: 102 });
  assert.equal(scoped.text, '[2] dialog "Cookies"\n  [3] text "We use cookies"\n  [4] button "Accept"');
  assert.ok(full.includes('[4] button "Accept"'));
  assert.equal(renderAXTree(PAGE, registry, { root: 999 }).found, false);
});

test("interactive keeps controls under their landmarks, names unnamed items by their text, and shows clickable elements", () => {
  const { text } = renderAXTree(PAGE, new ElementRegistry(), { interactive: true, clickable: new Set([114]) });
  assert.equal(text, [
    '[1] dialog "Cookies"',
    '  [2] button "Accept"',
    "[3] listitem: Red shoes",
    '  [4] button "Buy"',
    "[5] listitem: Blue hat",
    '  [6] button "Buy"',
    "[7] clickable: Open cart",
  ].join("\n"));
});

test("position keeps what is in the viewport and counts the rest above and below", () => {
  const where = { 102: "above", 103: "above", 104: "above", 106: "in", 107: "in", 109: "in", 110: "below", 111: "below", 112: "below", 114: "below", 115: "below" };
  const result = renderAXTree(PAGE, new ElementRegistry(), { position: backend => where[backend] });
  assert.match(result.text, /RootWebArea "Shop"\n {2}\[\d+\] list\n {4}\[\d+\] listitem\n {6}\[\d+\] text "Red shoes"\n {6}\[\d+\] button "Buy"$/);
  assert.equal(result.above, 2); // the dialog and its button; text is not counted
  assert.equal(result.below, 2); // the second list item and its button
});

test("a state stops at maxChars without gaps and counts what it left out", () => {
  const all = renderAXTree(PAGE, new ElementRegistry());
  const cut = renderAXTree(PAGE, new ElementRegistry(), { maxChars: 80 });
  assert.ok(cut.text.length <= 80);
  assert.ok(all.text.startsWith(cut.text));
  assert.equal(cut.lines + cut.truncated, all.lines);
});

test("search returns matching lines with their landmarks, by text, RegExp, and role", () => {
  const registry = new ElementRegistry();
  const buy = searchAXTree(PAGE, registry, "buy");
  assert.equal(buy.total, 2);
  assert.deepEqual(buy.matches.map(match => match.path), [["listitem"], ["listitem"]]);
  assert.equal(registry.backendFor(buy.matches[1].index), 112);
  const cookies = searchAXTree(PAGE, registry, /cookies/i);
  // The dialog matches by name and its text matches too; the button does not.
  assert.deepEqual(cookies.matches.map(match => match.role), ["dialog"]);
  assert.deepEqual(searchAXTree(PAGE, registry, undefined, { roles: new Set(["button"]) }).matches.map(match => match.name), ["Accept", "Buy", "Buy"]);
  const limited = searchAXTree(PAGE, registry, "b", { limit: 1 });
  assert.equal(limited.matches.length, 1);
  assert.ok(limited.total > 1);
  assert.equal(searchAXTree(PAGE, registry, "buy", { root: 110 }).total, 1);
});

test("a DOM snapshot becomes boxes in CSS pixels and the elements where a pointer cursor starts", () => {
  const snapshot = {
    strings: ["auto", "pointer"],
    documents: [{
      contentWidth: 2000,
      nodes: { backendNodeId: [1, 2, 3, 4], parentIndex: [-1, 0, 1, 2], nodeType: [9, 1, 1, 3] },
      layout: { nodeIndex: [0, 1, 2, 3], bounds: [[0, 0, 2000, 4000], [0, 100, 400, 200], [0, 100, 400, 40], [10, 110, 80, 20]], styles: [[0], [1], [1], [1]] },
    }],
  };
  const layout = compactSnapshot(snapshot, 1000);
  assert.deepEqual(layout.backendIds, [1, 2, 3, 4]);
  assert.deepEqual(layout.boxes.slice(4, 8), [0, 50, 200, 100]);
  // Node 2 starts the pointer cursor; its child element and the text only inherit it.
  assert.deepEqual(layout.pointers, [2]);
  assert.deepEqual(compactSnapshot({}, 1000), { backendIds: [], boxes: [], pointers: [] });
});

test("app state search returns element lines with the elements they are inside", () => {
  const state = [
    "App=com.apple.Notes (pid 1)",
    "Window: \"Notes\", App: Notes.",
    "0 standard window Notes, Secondary Actions: Raise",
    "\t1 toolbar",
    "\t\t2 button Save ID: save",
    "\t3 scroll area",
    "\t\t4 text Save the whales",
  ].join("\n");
  const { total, matches } = searchLines(state, "save");
  assert.equal(total, 2);
  assert.deepEqual(matches[0], { index: 2, line: "2 button Save ID: save", path: ["0 standard window Notes", "1 toolbar"] });
  assert.equal(searchLines(state, /whales$/).matches[0].index, 4);
  assert.equal(searchLines(state, "notes").total, 1); // header lines are not elements
});

test("text an observation printed is not printed again; other repeats are", async () => {
  const long = "state line\n".repeat(40);
  const session = new PersistentJavaScriptSession({ createGlobals: io => ({ observe: () => { io.write(long, "cua.state"); return long; } }) });
  const first = await session.run("nodeRepl.write(observe()); nodeRepl.write(observe().slice(0, 300)); nodeRepl.write('short'); nodeRepl.write('short');");
  assert.deepEqual(first.content.map(item => item.text.length), [long.length, long.length, 5, 5]);
  const second = await session.run(`nodeRepl.write(${JSON.stringify(long)}); nodeRepl.write(${JSON.stringify(long)});`);
  assert.equal(second.content.length, 2);
});

test("output above the cap is cut with a hint, not left to the host", async () => {
  const session = new PersistentJavaScriptSession({ createGlobals: () => ({}) });
  const { content } = await session.run("nodeRepl.write('a'.repeat(50000)); nodeRepl.write('b'.repeat(50000));");
  assert.equal(content[0].text.length, 50_000);
  assert.match(content[1].text, /^b{10000}\n… output truncated \(40000 more characters\)/);
});

test("keys, tokens and URL passwords are masked; ordinary text is not", async () => {
  const { maskSecrets, looksLikeToken, maskFieldValue } = await import("../../src/secrets.mjs");
  const key = `re_${"Ab12".repeat(8)}`;
  assert.equal(maskSecrets(`API key ${key} created`), "API key ‹secret hidden: 35 characters› created");
  assert.equal(maskSecrets("postgres://app:s3cretpass@db.internal:5432/main"), "postgres://app:‹secret hidden: 10 characters›@db.internal:5432/main");
  assert.match(maskSecrets("-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----"), /^‹secret hidden: \d+ characters›$/);
  for (const plain of ["Deploy succeeded for 3f2a9c1: fix login", "https://example.com/a/very/long/path/with/1234567890/segments/in/it", "The quick brown fox jumps over the lazy dog 42 times"]) assert.equal(maskSecrets(plain), plain);
  assert.equal(looksLikeToken("f3A9".repeat(10)), true);
  assert.equal(looksLikeToken("/Users/someone/projects/app2/config/settings.json"), false);
  assert.equal(looksLikeToken("https://example.com/callback/1234567890abcdef1234"), false);
  assert.equal(looksLikeToken("a short value 1"), false);
  assert.match(maskFieldValue("f3A9".repeat(10)), /secret hidden: 40 characters; read it with locator\.inputValue\(\)/);

  const nodes = [
    { nodeId: "1", role: { value: "RootWebArea" }, childIds: ["2", "3"] },
    { nodeId: "2", parentId: "1", backendDOMNodeId: 2, role: { value: "textbox" }, name: { value: "Value" }, value: { value: "f3A9".repeat(10) } },
    { nodeId: "3", parentId: "1", backendDOMNodeId: 3, role: { value: "StaticText" }, name: { value: `token ${key}` } },
  ];
  const masked = renderAXTree(nodes, new ElementRegistry()).text;
  assert.match(masked, /textbox "Value" value="‹secret hidden: 40 characters/);
  assert.doesNotMatch(masked, /f3A9f3A9|re_Ab12/);
  assert.match(renderAXTree(nodes, new ElementRegistry(), { secrets: true }).text, /f3A9f3A9[^]*re_Ab12/);
});

test("a frame's tree hangs under its frame element, and a session prefix keeps ids apart", async () => {
  const { compactAXNodes } = await import("../../src/backends/browser.mjs");
  const child = compactAXNodes([
    { nodeId: "2", role: { value: "RootWebArea" }, backendDOMNodeId: 2, childIds: ["5"] },
    { nodeId: "5", parentId: "2", role: { value: "button" }, backendDOMNodeId: 5, name: { value: "Pay" } },
  ], "S1:");
  assert.deepEqual(child.map(node => [node.nodeId, node.parentId, node.backendDOMNodeId, node.childIds]), [["S1:2", undefined, "S1:2", ["S1:5"]], ["S1:5", "S1:2", "S1:5", undefined]]);
  const nodes = [
    { nodeId: "1", role: { value: "RootWebArea" }, backendDOMNodeId: 1, childIds: ["5"] },
    { nodeId: "5", parentId: "1", role: { value: "Iframe" }, backendDOMNodeId: 5, name: { value: "Card" }, childIds: ["S1:2"] },
    ...child,
  ];
  nodes[2].parentId = "5";
  nodes[2].frameRoot = true;
  const registry = new ElementRegistry();
  const text = renderAXTree(nodes, registry).text;
  assert.match(text, /\[\d+\] Iframe "Card"\n\s+\[\d+\] button "Pay"/);
  assert.doesNotMatch(text, /frame content not shown|RootWebArea[^\n]*\n\s+\[\d+\] Iframe "Card"\n\s+\[\d+\] RootWebArea/);
  // The index of the button resolves to the reference inside the frame's session.
  assert.equal(registry.backendFor(Number(/\[(\d+)\] button "Pay"/.exec(text)[1])), "S1:5");
});

test("the call log holds numbers and names, not code or page content", async () => {
  const { describeCall, summarizeCalls, formatSummary } = await import("../../src/calllog.mjs");
  const code = 'await tab.click([10, 20]); await cua.sleep(3000); await cua.sleep(1_500); await tab.evaluate(() => 1); await tab.waitForText("Done"); await tab.getAXState();';
  const result = { isError: false, content: [{ type: "text", text: 'Tab 7 "Billing" https://dashboard.example.com/billing\n[1] button "Pay"' }, { type: "image", data: "", mimeType: "image/png" }] };
  const entry = describeCall({ code, result, ms: 5200, timeoutMs: 60000, session: "s1", now: new Date("2026-12-09T10:00:00Z") });
  assert.deepEqual({ ...entry, ts: undefined }, {
    ts: undefined, session: "s1", ms: 5200, timeoutMs: 60000, codeChars: code.length, outChars: result.content[0].text.length, images: 1,
    sleeps: 2, sleepMs: 4500, evaluates: 1, coordClicks: 1, waits: 1, states: 1, screenshots: 0, hosts: ["dashboard.example.com"],
  });
  assert.equal(JSON.stringify(entry).includes("Pay"), false);
  const failed = describeCall({ code: "x", result: { isError: true, content: [{ type: "text", text: "Error: tab.getByRole(\"button\") matched no elements within 5000 ms." }] }, ms: 5000, session: "s1" });
  assert.match(failed.error, /^Error: tab\.getByRole/);
  const summary = summarizeCalls([entry, failed]);
  assert.equal(summary.calls, 2);
  assert.equal(summary.errors, 1);
  assert.equal(summary.sleepSeconds, 5);
  assert.match(formatSummary(summary, { file: "calls.jsonl" }), /2 js calls in 1 sessions[^]*Sleeping: 1 calls \(50%\)[^]*Sites: dashboard\.example\.com \(1\)/);
});
