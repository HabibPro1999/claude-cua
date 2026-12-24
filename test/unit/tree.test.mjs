// The compact view of an app window's accessibility tree (Linux).
import assert from "node:assert/strict";
import { test } from "node:test";
import { capState } from "../../src/apps/app.mjs";
import { compactTree, elementPoint, parseTree } from "../../src/apps/tree.mjs";

const frame = (x, y, width, height) => ` Frame: {x: ${x}, y: ${y}, width: ${width}, height: ${height}}`;
const STATE = [
  "Hyprland plain [background] 600x400", "App=python3 (pid 7)", 'Window: "Report", App: python3.',
  `\t0 frame Report Secondary Actions: doDefault, showContextMenu${frame(0, 0, 600, 400)}`,
  `\t\t1 panel  Secondary Actions: doDefault, showContextMenu${frame(0, 0, 600, 400)}`,
  `\t\t\t2 push button Save Secondary Actions: press, showContextMenu${frame(0, 0, 90, 30)}`,
  `\t\t\t\t3 static Save Secondary Actions: clickAncestor, showContextMenu${frame(5, 5, 40, 20)}`,
  `\t\t\t4 mystery`,
  `\t\t\t5 combo box Plan (collapsed) Secondary Actions: open, showContextMenu${frame(0, 40, 90, 30)}`,
  `\t\t\t6 section  Secondary Actions: click, showContextMenu${frame(0, 80, 90, 30)}`,
  `\t\t\t\t7 static Open Secondary Actions: clickAncestor${frame(0, 80, 40, 30)}`,
  `\t\t\t\t8 static card Secondary Actions: clickAncestor${frame(40, 80, 40, 30)}`,
  `\t\t\t9 slider Volume Value: 40 Secondary Actions: click, decrement, increment${frame(0, 120, 90, 30)}`,
  `\t\t\t10 scroll pane ${frame(0, 160, 600, 100)}`,
  `\t\t\t\t11 list ${frame(0, 160, 600, 900)}`,
  `\t\t\t\t\t12 list item  (selected)${frame(0, 160, 600, 40)}`,
  `\t\t\t\t\t\t13 label Row 1${frame(0, 160, 600, 40)}`,
  `\t\t\t\t\t14 list item ${frame(0, 600, 600, 40)}`,
  `\t\t\t\t\t\t15 label Row 2${frame(0, 600, 600, 40)}`,
  "", "The focused UI element is push button Save.",
].join("\n");

test("frames, implied actions, unnamed wrappers and repeated text are left out; indices stay the runtime's", () => {
  const text = compactTree(STATE);
  assert.equal(text, [
    "Hyprland plain [background] 600x400", "App=python3 (pid 7)", 'Window: "Report", App: python3.',
    "0 frame Report", "  2 push button Save", "  4 mystery", "  5 combo box Plan (collapsed)", "  6 section: Open card", "  9 slider Volume Value: 40, Secondary Actions: decrement, increment",
    "  11 list", "    12 list item: Row 1 (selected)", "    14 list item: Row 2",
    "", "The focused UI element is push button Save.",
  ].join("\n"));
  assert.ok(text.length < STATE.length / 3);
});

test("the controls view keeps what can be operated, with its text", () => {
  const lines = compactTree(STATE, { interactive: true }).split("\n").slice(4);
  assert.deepEqual(lines, ["2 push button Save", "5 combo box Plan (collapsed)", "6 section: Open card", "9 slider Volume Value: 40, Secondary Actions: decrement, increment", "", "The focused UI element is push button Save."]);
});

test("every element that is not shown is a wrapper or a text that is shown elsewhere", () => {
  const shown = compactTree(STATE);
  for (const node of parseTree(STATE).nodes) if (node.name) assert.ok(shown.includes(node.name.split(" ")[0]), node.name);
});

test("a point is the middle of what shows of an element, in the window's own pixels", () => {
  assert.deepEqual(elementPoint(STATE, 2, [600, 400]), { x: 45, y: 15 });
  assert.deepEqual(elementPoint(STATE, "11", [600, 400]), { x: 300, y: 210 });
  assert.equal(elementPoint(STATE, 14, [600, 400]), null); // scrolled out of its pane
  assert.equal(elementPoint(STATE, 2, [900, 400]), null); // frames of another window
  assert.equal(elementPoint(STATE, 4, [600, 400]), null); // no frame
  // On a monitor with scale 2, web content is in screen pixels and the window is not.
  const web = [`\t0 frame Page${frame(0, 0, 600, 400)}`, `\t\t1 document web Page${frame(0, 0, 1200, 800)}`, `\t\t\t2 push button Go${frame(100, 700, 100, 40)}`].join("\n");
  assert.deepEqual(elementPoint(web, 2, [600, 400], 2), { x: 75, y: 360 });
});

test("a long state is cut at a line and says how to go on", () => {
  const state = Array.from({ length: 100 }, (_, i) => `${i} button Number ${i}`).join("\n");
  const cut = capState(state, 500);
  assert.ok(cut.length < 800);
  assert.match(cut, /\n… \d+ more lines not shown\. .*app\.find\(text\)/);
  assert.equal(cut.split("\n").length - 1 + Number(/… (\d+)/.exec(cut)[1]), 100);
  assert.equal(capState(state, 100_000), state);
});
