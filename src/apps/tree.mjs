// The app runtime's window state on Linux: one tab-indented line per AT-SPI element, such as
//   "\t\t4 push button Save Secondary Actions: click Frame: {x: 0, y: 64, width: 90, height: 34}"
// A browser window is 100,000 characters of it, mostly frames, default actions and
// unnamed panels. This module keeps what the model reads and acts on, and answers from the
// rest (where an element is, what scrolls it). Element indices are the runtime's own.

const ROLES = [
  "alert", "application", "article", "block quote", "canvas", "caption", "check box", "check menu item", "column header", "combo box", "dialog",
  "document email", "document frame", "document web", "document", "embedded", "entry", "figure", "file chooser", "filler", "footer", "form", "frame", "group box", "grouping", "group", "heading", "icon",
  "image", "info bar", "internal frame", "label", "landmark", "layered pane", "link", "list box", "list item", "list", "math", "menu bar", "menu item", "menu", "notification", "option pane", "page tab list",
  "page tab", "panel", "paragraph", "password text", "popup menu", "progress bar", "push button", "push button menu", "button", "radio button", "radio menu item", "root pane", "row header", "scroll bar", "scroll pane",
  "section", "separator", "slider", "spin button", "split pane", "static", "status bar", "switch", "table cell", "table column header", "table row header", "table row", "table", "terminal", "text",
  "toggle button", "tool bar", "tool tip", "tree item", "tree table", "tree", "unknown", "video", "viewport", "window",
].sort((a, b) => b.length - a.length);
const ELEMENT = new RegExp(`^(\\t*)(\\d+) (${ROLES.join("|")}|\\S+)(?: (.*))?$`);
const FRAME = / ?Frame: \{x: (-?[\d.]+), y: (-?[\d.]+), width: ([\d.]+), height: ([\d.]+)\}$/;
const ACTIONS = /,? ?Secondary Actions: (.*)$/;
const STATES = /(?:^| )((?:\((?:busy|checked|collapsed|disabled|expanded|focused|invalid|mixed|pressed|read-only|required|selected)\) ?)+)$/;

// Containers that say nothing by themselves.
const WRAPPERS = new Set(["filler", "group", "grouping", "group box", "layered pane", "panel", "root pane", "scroll pane", "section", "split pane", "static", "unknown", "viewport"]);
const TEXTS = new Set(["label", "static"]);
const CONTROLS = new Set([
  "check box", "check menu item", "combo box", "entry", "link", "menu item", "page tab", "password text", "push button", "push button menu", "button", "radio button", "radio menu item", "slider", "spin button",
  "switch", "terminal", "text", "toggle button", "tree item",
]);
// Structure that says where a control is. The controls view keeps these when they have a name.
const CONTEXT = new Set([
  "alert", "article", "dialog", "document frame", "document web", "file chooser", "form", "group box", "internal frame", "landmark", "list box", "list item", "menu", "menu bar", "notification", "page tab list", "popup menu",
  "status bar", "table", "table row", "tool bar", "tree", "window",
]);
// What a click does already, and what Chromium lists on every element.
const PRESSES = new Set(["activate", "check", "click", "jump", "open", "press", "toggle", "uncheck"]);
const IMPLIED = new Set([...PRESSES, "clickAncestor", "doDefault", "showContextMenu", "scrollBackward", "scrollDown", "scrollForward", "scrollLeft", "scrollRight", "scrollUp"]);

const squash = text => text.replace(/\s+/g, "");

/**
 * @typedef {{ index: number, role: string, name: string, states: string, actions: string[], frame: number[] | null, parent: Node | null, children: Node[] }} Node
 *   `name` holds what follows the role: the title and the value; `states`, for example "(collapsed)". `frame` is x, y, width, height.
 * @returns {{ header: string[], nodes: Node[], roots: Node[], footer: string[] }}
 */
export function parseTree(state) {
  const [header, nodes, roots, footer, open] = [[], [], [], [], []];
  for (const line of state.split("\n")) {
    const match = ELEMENT.exec(line);
    if (!match) { (nodes.length ? footer : header).push(line); continue; }
    let rest = match[4] ?? "";
    const frame = FRAME.exec(rest);
    if (frame) rest = rest.slice(0, frame.index);
    const actions = ACTIONS.exec(rest);
    if (actions) rest = rest.slice(0, actions.index);
    const states = STATES.exec(rest);
    if (states) rest = rest.slice(0, states.index);
    const depth = match[1].length;
    while (open.length && open.at(-1).depth >= depth) open.pop();
    const parent = open.at(-1)?.node ?? null;
    const node = {
      index: Number(match[2]), role: match[3], states: states ? states[1].trim() : "", parent, children: [], frame: frame ? frame.slice(1).map(Number) : null,
      // U+FFFC stands for an embedded object; "___object_1___" is a GTK builder id.
      name: rest.replace(/\uFFFC/g, "").replace(/^___object_\d+___/, "").trim(), actions: actions ? actions[1].split(/, ?/).map(action => action.trim()).filter(Boolean) : [],
    };
    nodes.push(node);
    (parent?.children ?? roots).push(node);
    open.push({ depth, node });
  }
  return { header, nodes, roots, footer };
}

const pressable = node => node.actions.some(action => PRESSES.has(action));
const isControl = node => CONTROLS.has(node.role) || pressable(node);

/**
 * The state without frames, implied actions and unnamed wrappers; text that only repeats
 * its parent's name is left out too.
 * @param {string} state
 * @param {{ interactive?: boolean }} [options]  interactive: only the controls, under the named structure they are in
 */
export function compactTree(state, { interactive = false } = {}) {
  const { header, roots, footer } = parseTree(state);
  const lines = [];

  // Children as they are shown: an unnamed wrapper that does nothing gives way to its own.
  const visible = node => node.children.flatMap(child => (WRAPPERS.has(child.role) && !child.name && !child.states && !child.actions.some(action => PRESSES.has(action) || !IMPLIED.has(action)) ? visible(child) : [child]));
  const extra = node => node.actions.filter(action => !IMPLIED.has(action));
  const show = (node, depth, text = "") => {
    const actions = extra(node);
    lines.push(`${"  ".repeat(Math.min(depth, 16))}${node.index} ${node.role}${node.name ? ` ${node.name}` : ""}${text ? `: ${text}` : ""}${node.states ? ` ${node.states}` : ""}${actions.length ? `, Secondary Actions: ${actions.join(", ")}` : ""}`);
  };
  const plain = node => TEXTS.has(node.role) && !node.children.length && !pressable(node);

  function full(node, depth) {
    let kids = visible(node);
    let text = "";
    if (kids.length && kids.every(plain)) {
      const joined = kids.map(kid => kid.name).filter(Boolean).join(" ");
      if (!node.name) [text, kids] = [joined, []];
      else if (squash(node.name).includes(squash(joined))) kids = [];
    }
    show(node, depth, text);
    for (const kid of kids) full(kid, depth + 1);
  }

  const holdsControl = node => node.children.some(child => isControl(child) || holdsControl(child));
  // The first words inside a control that has no name of its own.
  const words = node => {
    let text = "";
    const visit = current => { for (const child of current.children) { if (text.length > 80) return; if (child.name) text += `${child.name} `; else visit(child); } };
    visit(node);
    return text.trim().length > 80 ? `${text.trim().slice(0, 80)}…` : text.trim();
  };
  function controls(node, depth) {
    // A clickable area around other controls says no more than they do.
    const own = isControl(node) && (CONTROLS.has(node.role) || Boolean(node.name) || !holdsControl(node));
    const text = own && !node.name ? words(node) : "";
    if (own && (CONTROLS.has(node.role) || node.name || text)) { show(node, depth, text); depth++; }
    else if (node.role === "heading" && node.name) show(node, depth);
    else if (CONTEXT.has(node.role) && node.name && holdsControl(node)) { show(node, depth); depth++; }
    for (const child of node.children) controls(child, depth);
  }

  for (const root of roots) (interactive ? controls : full)(root, 0);
  return [...header, ...(interactive ? ["(only the controls, under the structure they are in; text is left out)"] : []), ...lines, ...footer].join("\n").trimEnd();
}

const find = (nodes, index) => nodes.find(node => node.index === Number(index));

const FIELDS = new Set(["entry", "password text", "text", "combo box"]);

/**
 * How to work with a text field. Chromium and Electron offer the action "activate", which
 * puts the focus in the field, and take no value from outside. In a GTK entry the action of
 * the same name presses Enter.
 * @returns {null | "focus" | "value"}  null: not a text field
 */
export function fieldAccess(state, index) {
  const { nodes, roots } = parseTree(state);
  const node = find(nodes, index);
  if (!node || !FIELDS.has(node.role)) return null;
  const chromium = Boolean(roots[0]?.actions.includes("showContextMenu"));
  if (chromium) return node.actions.includes("activate") ? "focus" : null;
  return node.role === "combo box" ? null : "value";
}

function inWebContent(node) {
  for (let current = node; current; current = current.parent) if (current.role === "document web") return true;
  return false;
}

/**
 * The middle of the part of an element that shows, in window pixels, or null when the
 * state does not tell (the frames are not relative to this window) or nothing of it shows.
 * Chromium gives the frames of web content in screen pixels: `scale` is the monitor's.
 */
export function elementPoint(state, index, [width, height], scale = 1) {
  const { nodes, roots } = parseTree(state);
  const node = find(nodes, index);
  const root = roots[0]?.frame;
  if (!node?.frame || !root || Math.abs(root[2] - width) > 2 || Math.abs(root[3] - height) > 2) return null;
  let [left, top, right, bottom] = [root[0], root[1], root[0] + root[2], root[1] + root[3]];
  for (let current = node; current; current = current.parent) {
    // Only what scrolls clips; a menu can lie outside the element that opened it.
    if (!current.frame || (current !== node && !["scroll pane", "viewport", "document web"].includes(current.role))) continue;
    const web = scale !== 1 && inWebContent(current);
    const [x, y, w, h] = web ? current.frame.map(value => value / scale) : current.frame;
    [left, top, right, bottom] = [Math.max(left, x), Math.max(top, y), Math.min(right, x + w), Math.min(bottom, y + h)];
  }
  return right - left >= 1 && bottom - top >= 1 ? { x: (left + right) / 2 - root[0], y: (top + bottom) / 2 - root[1] } : null;
}

const SCROLL_ACTIONS = { up: "scrollUp", down: "scrollDown", left: "scrollLeft", right: "scrollRight" };

/**
 * How to scroll at an element without a pointer: an action that the element or one around
 * it offers (Chromium), or the scroll bar of the pane it is in (GTK, Qt).
 * @returns {{ index: number, action: string } | { index: number, value: number, page: number } | null}
 */
export function scrollWith(state, index, direction) {
  const { nodes } = parseTree(state);
  const vertical = direction === "up" || direction === "down";
  for (let node = find(nodes, index); node; node = node.parent) {
    if (node.actions.includes(SCROLL_ACTIONS[direction])) return { index: node.index, action: SCROLL_ACTIONS[direction] };
    const bar = [node, ...node.children].find(child => child.role === "scroll bar" && child.frame && (child.frame[3] >= child.frame[2]) === vertical);
    const value = Number(/Value: (-?[\d.]+)/.exec(bar?.name ?? "")?.[1]);
    if (bar && Number.isFinite(value)) return { index: bar.index, value, page: bar.frame[vertical ? 3 : 2] };
  }
  return null;
}
