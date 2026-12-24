// Render Chrome's accessibility tree (CDP Accessibility.getFullAXTree) as compact,
// indexed text. Indices come from an ElementRegistry keyed by backendDOMNodeId, so
// an element keeps its index across observations until the document changes.
//
// The same walk serves the narrower views: a subtree (root), only what is in the
// viewport (position), only what can be operated (interactive), and a search.

import { maskFieldValue, maskSecrets } from "../secrets.mjs";

const TRANSPARENT_ROLES = new Set(["generic", "none", "presentation", "LayoutTable", "LayoutTableRow", "LayoutTableCell", "Section", "div", "ListMarker"]);
const SKIPPED_ROLES = new Set(["InlineTextBox", "LineBreak"]);
const TEXT_ROLE = "StaticText";
const BOOLEAN_STATES = ["focused", "disabled", "required", "invalid", "readonly", "selected", "modal", "multiselectable", "busy"];
const MAX_INDENT = 24;
const INTERACTIVE_ROLES = new Set([
  "button", "link", "textbox", "searchbox", "combobox", "checkbox", "radio", "switch", "slider", "spinbutton", "menuitem", "menuitemcheckbox",
  "menuitemradio", "tab", "option", "treeitem", "listbox", "MenuListOption", "ListBoxOption", "TextField", "PopUpButton", "DisclosureTriangle",
  "ToggleButton", "ColorWell", "Date", "DateTime", "InputTime",
]);
// Structure that says where an element is. A narrowed view keeps these lines above what it shows.
const CONTEXT_ROLES = new Set([
  "dialog", "alertdialog", "navigation", "main", "banner", "contentinfo", "complementary", "form", "search", "region", "menu", "menubar",
  "toolbar", "tablist", "tabpanel", "table", "grid", "row", "listitem", "article", "group", "radiogroup", "tree",
]);

const ITEM_ROLES = new Set(["row", "listitem", "article", "group"]);

export class ElementRegistry {
  constructor() { this.reset(); }

  reset() {
    this.byBackend = new Map();
    this.byIndex = new Map();
    this.next = 1;
  }

  indexFor(backendNodeId) {
    let index = this.byBackend.get(backendNodeId);
    if (index === undefined) {
      index = this.next++;
      this.byBackend.set(backendNodeId, index);
      this.byIndex.set(index, backendNodeId);
    }
    return index;
  }

  backendFor(index) {
    return this.byIndex.get(index);
  }
}

function value(field) {
  const v = field?.value;
  return v === undefined || v === null ? "" : String(v);
}

function clip(text, limit) {
  const flat = text.replace(/\s+/g, " ").trim();
  return flat.length > limit ? `${flat.slice(0, limit)}…` : flat;
}

function quote(text) {
  return JSON.stringify(text);
}

function properties(node) {
  const out = {};
  for (const property of node.properties ?? []) out[property.name] = property.value?.value;
  return out;
}

function shortUrl(url) {
  if (!url || url.startsWith("javascript:")) return "";
  try {
    const parsed = new URL(url);
    const text = `${parsed.host}${parsed.pathname === "/" ? "" : parsed.pathname}${parsed.search}`;
    return text.length > 80 ? `${text.slice(0, 80)}…` : text;
  } catch {
    return url.slice(0, 80);
  }
}

/**
 * @param {Array<object>} nodes  result.nodes of Accessibility.getFullAXTree (full or compact form)
 * @param {ElementRegistry} registry
 * @param {object} [options]
 * @param {number} [options.maxNodes]  most lines to render
 * @param {number} [options.maxChars]  most characters to render
 * @param {number} [options.textLimit]  most characters of one name or text
 * @param {number} [options.root]  backendDOMNodeId: render only this element's subtree
 * @param {boolean} [options.interactive]  only elements that can be operated, under their headings and landmarks
 * @param {(backendNodeId: number) => "in" | "above" | "below" | "out" | undefined} [options.position]
 *   where an element is relative to the viewport; with it, only elements in the viewport are rendered
 * @param {Set<number>} [options.clickable]  elements with a pointer cursor; rendered even without a role
 * @param {boolean} [options.collect]  also return one entry per line
 * @returns {{ text: string, lines: number, truncated: number, above: number, below: number, found: boolean,
 *   entries?: Array<{ index: number | null, depth: number, role: string, name: string, line: string }> }}
 */
export function renderAXTree(nodes, registry, { maxNodes = 1200, maxChars = Infinity, textLimit = 300, root: rootBackend, interactive = false, position, clickable, collect = false, secrets = false } = {}) {
  const byId = new Map(nodes.map(node => [node.nodeId, node]));
  const top = nodes.find(node => !node.parentId) ?? nodes[0];
  const root = rootBackend === undefined ? top : nodes.find(node => node.backendDOMNodeId === rootBackend);
  const lines = [];
  const entries = collect ? [] : null;
  let chars = 0;
  let truncated = 0;
  let above = 0;
  let below = 0;
  const filtered = interactive || Boolean(position);

  const children = node => (node.childIds ?? []).map(id => byId.get(id)).filter(Boolean);
  const role = node => value(node.role);
  const isClickable = node => Boolean(clickable && node.backendDOMNodeId !== undefined && clickable.has(node.backendDOMNodeId));
  const isTransparent = node => {
    if (isClickable(node)) return false;
    // The document of a frame: the frame's own line stands for it.
    if (node.ignored || node.frameRoot) return true;
    const r = role(node);
    return TRANSPARENT_ROLES.has(r) && !value(node.name) && !value(node.value);
  };
  const isOperable = node => {
    const r = role(node);
    if (r === "RootWebArea" || r === "Iframe") return false;
    if (INTERACTIVE_ROLES.has(r) || r === "heading" || isClickable(node)) return true;
    // A focusable wrapper without a role is usually a scroll area, not a control.
    return !TRANSPARENT_ROLES.has(r) && properties(node).focusable === true;
  };

  // Children as they will be rendered: transparent wrappers are flattened away.
  function visibleChildren(node) {
    const out = [];
    for (const child of children(node)) {
      if (SKIPPED_ROLES.has(role(child))) continue;
      // The whitespace between two inline elements is a text node of its own.
      if (role(child) === TEXT_ROLE && !value(child.name).trim()) continue;
      if (isTransparent(child)) out.push(...visibleChildren(child));
      else out.push(child);
    }
    return out;
  }

  // In a narrowed view: which nodes are shown themselves, and which have a shown descendant.
  const shown = new Map();
  const holds = new Map();
  function mark(node, parentInView) {
    let inView = true;
    if (position) {
      const where = node.backendDOMNodeId === undefined ? undefined : position(node.backendDOMNodeId);
      inView = where === undefined ? parentInView : where === "in";
      if (!inView && !isTransparent(node) && role(node) !== TEXT_ROLE && !SKIPPED_ROLES.has(role(node))) {
        if (where === "above") above++;
        else if (where === "below") below++;
      }
    }
    let any = false;
    for (const child of children(node)) if (mark(child, inView)) any = true;
    const self = inView && !node.ignored && (!interactive || isOperable(node));
    shown.set(node.nodeId, self);
    holds.set(node.nodeId, any);
    return self || any;
  }

  function describe(node, inlineText) {
    const r = role(node);
    const props = properties(node);
    const name = clip(value(node.name), textLimit);
    const label = isClickable(node) && (node.ignored || TRANSPARENT_ROLES.has(r)) ? "clickable" : r;
    let line = r === TEXT_ROLE ? `text ${quote(name)}` : label;
    if (r !== TEXT_ROLE && name) line += ` ${quote(name)}`;
    if (inlineText) line += `: ${clip(inlineText, textLimit)}`;
    const nodeValue = clip(secrets ? value(node.value) : maskFieldValue(value(node.value)), textLimit);
    if (nodeValue && nodeValue !== name) line += ` value=${quote(nodeValue)}`;
    const description = clip(value(node.description), 120);
    if (description && description !== name) line += ` desc=${quote(description)}`;
    if (props.level !== undefined) line += ` level=${props.level}`;
    if (props.checked !== undefined && props.checked !== "false") line += props.checked === "mixed" ? " mixed" : " checked";
    else if (props.checked === "false") line += " unchecked";
    if (props.pressed !== undefined && props.pressed !== "false") line += " pressed";
    if (props.expanded !== undefined) line += props.expanded ? " expanded" : " collapsed";
    for (const state of BOOLEAN_STATES) if (props[state] === true || props[state] === "true") line += ` ${state}`;
    if (props.hasPopup && props.hasPopup !== "false") line += ` haspopup=${props.hasPopup}`;
    if (r === "link" && props.url) {
      const url = shortUrl(String(props.url));
      if (url) line += ` → ${url}`;
    }
    if (r === "Iframe" && !(node.childIds ?? []).length) line += " (frame content not shown)";
    return secrets ? line : maskSecrets(line);
  }

  // The text under a node that its controls do not already say, for a context line
  // that has no name of its own.
  function snippet(node, limit = 80) {
    let text = "";
    const visit = current => {
      for (const child of children(current)) {
        if (text.length > limit) return;
        if (role(child) === TEXT_ROLE) text += `${value(child.name)} `;
        else if (!isOperable(child)) visit(child);
      }
    };
    visit(node);
    return clip(text, limit);
  }

  function emit(node, depth, inlineText) {
    const index = node.backendDOMNodeId ? registry.indexFor(node.backendDOMNodeId) : null;
    const described = describe(node, inlineText);
    const line = `${"  ".repeat(Math.min(depth, MAX_INDENT))}${index === null ? "" : `[${index}] `}${described}`;
    // Once the budget is reached nothing more is added, so the output has no gaps.
    if (truncated || lines.length >= maxNodes || chars + line.length + 1 > maxChars) { truncated++; return; }
    chars += line.length + 1;
    lines.push(line);
    entries?.push({ index, depth, role: role(node), name: value(node.name), line: described });
  }

  function walk(node, depth) {
    const kids = visibleChildren(node);
    if (filtered && !shown.get(node.nodeId)) {
      if (!holds.get(node.nodeId)) return;
      // An unnamed row or list item is told apart from its siblings by its text. Without
      // such text its line says nothing, and its children move up.
      const isItem = ITEM_ROLES.has(role(node)) && !value(node.name);
      const text = isItem ? snippet(node) : "";
      const isContext = CONTEXT_ROLES.has(role(node)) && (!isItem || Boolean(text) || !interactive);
      if (isContext) emit(node, depth, text);
      for (const kid of kids) walk(kid, isContext ? depth + 1 : depth);
      return;
    }
    // A node whose rendered children are all text gets the text inline.
    let inlineText = "";
    let renderKids = kids;
    if (kids.length && kids.every(kid => role(kid) === TEXT_ROLE && !(kid.childIds ?? []).some(id => byId.has(id) && !SKIPPED_ROLES.has(role(byId.get(id)))))) {
      const joined = kids.map(kid => value(kid.name)).join(" ").replace(/\s+/g, " ").trim();
      // The name often is the text with other spacing ("Issues (659)" and "Issues ( 659 )").
      const [name, text] = [value(node.name), joined].map(part => part.replace(/\s+/g, ""));
      if (!name || !(name.includes(text) || text.includes(name))) inlineText = joined;
      renderKids = [];
    }
    emit(node, depth, inlineText);
    for (const kid of renderKids) walk(kid, depth + 1);
  }

  if (root) {
    if (filtered) mark(root, true);
    if (isTransparent(root)) for (const kid of visibleChildren(root)) walk(kid, 0);
    else walk(root, 0);
  }
  return { text: lines.join("\n"), lines: lines.length, truncated, above, below, found: Boolean(root), ...(entries ? { entries } : {}) };
}

/**
 * Lines of the tree that match a query, each with the landmarks it is in.
 * @param {string | RegExp | undefined} query  text in the line (case-insensitive), or a RegExp
 * @param {{ roles?: Set<string>, limit?: number, textLimit?: number, root?: number }} [options]  root: search only that element's subtree
 * @returns {{ total: number, matches: Array<{ index: number | null, role: string, name: string, line: string, path: string[] }> }}
 */
export function searchAXTree(nodes, registry, query, { roles, limit = 25, textLimit = 200, root, secrets = false } = {}) {
  const { entries } = renderAXTree(nodes, registry, { maxNodes: Infinity, textLimit, collect: true, root, secrets });
  const isRegExp = Object.prototype.toString.call(query) === "[object RegExp]";
  const regex = isRegExp ? new RegExp(query.source, query.flags.replace(/[gy]/g, "")) : null;
  const needle = isRegExp || query === undefined || query === null ? "" : String(query).toLowerCase();
  const hit = line => (regex ? regex.test(line) : line.toLowerCase().includes(needle));
  const matches = [];
  const stack = [];
  const matched = new Set();
  let total = 0;
  for (const entry of entries) {
    stack.length = entry.depth;
    stack[entry.depth] = entry;
    if (roles && !roles.has(entry.role)) continue;
    if (!hit(entry.line)) continue;
    // Text that only repeats its matching parent is one match, not two.
    if (entry.role === TEXT_ROLE && matched.has(stack[entry.depth - 1])) continue;
    matched.add(entry);
    total++;
    if (matches.length >= limit) continue;
    const path = stack.slice(0, entry.depth).filter(ancestor => ancestor && CONTEXT_ROLES.has(ancestor.role)).slice(-2)
      .map(ancestor => `${ancestor.role}${ancestor.name ? ` ${quote(clip(ancestor.name, 40))}` : ""}`);
    matches.push({ index: entry.index, role: entry.role, name: entry.name, line: entry.line, path });
  }
  return { total, matches };
}
