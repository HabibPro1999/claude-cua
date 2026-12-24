import assert from "node:assert/strict";
import { test } from "node:test";
import { parseListApps } from "../../src/apps/app.mjs";
import { ElementRegistry, renderAXTree } from "../../src/browser/axtree.mjs";
import { parseChord } from "../../src/browser/keys.mjs";
import { imageSize } from "../../src/browser/tab.mjs";
import { renderTreeDiff } from "../../src/diff.mjs";

test("diff shows only changed lines with context", () => {
  const before = Array.from({ length: 40 }, (_, i) => `[${i}] button "B${i}"`).join("\n");
  const after = before.replace('[20] button "B20"', '[20] button "B20" disabled');
  const diff = renderTreeDiff(before, after);
  assert.match(diff, /1 removed, 1 added/);
  assert.match(diff, /- \[20\] button "B20"\n\+ \[20\] button "B20" disabled/);
  assert.doesNotMatch(diff, /\[5\]/);
});

test("diff falls back to the full tree when most lines change", () => {
  const before = Array.from({ length: 20 }, (_, i) => `${i} button X${i}`).join("\n");
  const after = Array.from({ length: 20 }, (_, i) => `${i + 2} button X${i}`).join("\n");
  assert.equal(renderTreeDiff(before, after), null);
});

test("diff reports identical trees", () => {
  assert.equal(renderTreeDiff("a\nb", "a\nb"), "(no changes since the last state)");
});

test("key chords map to CDP key events", () => {
  const enter = parseChord("Return");
  assert.equal(enter.down.key, "Enter");
  assert.equal(enter.down.text, "\r");
  const selectAll = parseChord("cmd+a", { mac: true });
  assert.equal(selectAll.down.modifiers, 4);
  assert.deepEqual(selectAll.down.commands, ["selectAll"]);
  assert.equal(selectAll.down.text, undefined);
  assert.equal(parseChord("shift+a").down.key, "A");
  assert.equal(parseChord("ctrl++").down.key, "+");
  assert.equal(parseChord("KP_0").down.code, "Numpad0");
  assert.throws(() => parseChord("hyper+x"), /Unknown modifier/);
});

test("AX tree rendering flattens wrappers, inlines text, and keeps indices stable", () => {
  const nodes = [
    { nodeId: "1", role: { value: "RootWebArea" }, name: { value: "Page" }, childIds: ["2"], backendDOMNodeId: 10 },
    { nodeId: "2", parentId: "1", role: { value: "generic" }, childIds: ["3", "5"], backendDOMNodeId: 11 },
    { nodeId: "3", parentId: "2", role: { value: "paragraph" }, childIds: ["4"], backendDOMNodeId: 12 },
    { nodeId: "4", parentId: "3", role: { value: "StaticText" }, name: { value: "Hello  world" }, backendDOMNodeId: 13 },
    { nodeId: "5", parentId: "2", role: { value: "checkbox" }, name: { value: "Agree" }, properties: [{ name: "checked", value: { value: "true" } }], backendDOMNodeId: 14 },
  ];
  const registry = new ElementRegistry();
  const first = renderAXTree(nodes, registry).text;
  assert.equal(first, '[1] RootWebArea "Page"\n  [2] paragraph: Hello world\n  [3] checkbox "Agree" checked');
  // A new node before the others gets a new index; existing ones keep theirs.
  const second = renderAXTree([
    nodes[0],
    { ...nodes[1], childIds: ["6", "3", "5"] },
    { nodeId: "6", parentId: "2", role: { value: "button" }, name: { value: "New" }, backendDOMNodeId: 15 },
    nodes[2], nodes[3], nodes[4],
  ], registry).text;
  assert.match(second, /\[4\] button "New"\n {2}\[2\] paragraph/);
});

test("list_apps text parses into app records", () => {
  const apps = parseListApps("Calculator — com.apple.calculator [running, uses=4]\nNotes — com.apple.Notes [last-used=2026-10-01]");
  assert.deepEqual(apps[0], { id: "com.apple.calculator", displayName: "Calculator", isRunning: true, useCount: 4 });
  assert.equal(apps[1].lastUsedDate, "2026-10-01");
});

test("image size reads PNG and JPEG headers", () => {
  const png = Buffer.alloc(32);
  png.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], 0);
  png.writeUInt32BE(640, 16);
  png.writeUInt32BE(480, 20);
  assert.deepEqual(imageSize(png), { width: 640, height: 480 });
  const jpeg = Buffer.from([0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x01, 0xe0, 0x02, 0x80, 0x03, 0, 0, 0, 0, 0, 0, 0, 0]);
  assert.deepEqual(imageSize(jpeg), { width: 640, height: 480 });
});

test("menu and window names are matched loosely, and only when the match is clear", async () => {
  const { pickName, processRef } = await import("../../src/apps/system-events.mjs");
  const names = ["-", "Basic", "Scientific", "Settings…", "Show History", "Show Sidebar"];
  assert.equal(pickName(names, "Scientific"), "Scientific");
  assert.equal(pickName(names, "settings"), "Settings…");
  assert.equal(pickName(names, "Settings..."), "Settings…");
  assert.equal(pickName(names, "Sci"), "Scientific");
  assert.equal(pickName(names, "Show"), null);
  assert.equal(pickName(names, "-"), null);
  assert.equal(processRef({ name: 'My "App"' }), '(first application process whose name is "My \\"App\\"")');
  assert.equal(processRef({ bundleId: "com.apple.calculator" }), '(first application process whose bundle identifier is "com.apple.calculator")');
});
