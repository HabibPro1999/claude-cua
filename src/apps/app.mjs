// App binding: the `App` object returned by cua.getApp(). It drives one desktop app
// through the native runtime's tools and adds tree diffs, a settle wait, and paste.

import { writeFileSync } from "node:fs";
import { renderTreeDiff } from "../diff.mjs";
import { withHints } from "../hints.mjs";
import { maskSecrets } from "../secrets.mjs";
import { isHyprland } from "./wayland.mjs";
import { compactTree } from "./tree.mjs";
import { withPasteboard } from "./pasteboard.mjs";
import { clickMenu, menuItems, processRef, raiseWindow, windowNames } from "./system-events.mjs";

const SETTLE_MS = 350;
// One state stays well under the host's limit for a tool result (about 25k tokens).
const MAX_STATE_CHARS = 32_000;
const linux = process.platform === "linux";
const DIRECTIONS = { u: "up", d: "down", l: "left", r: "right", up: "up", down: "down", left: "left", right: "right" };

const APP_HINTS = {
  screenshot: "app.getScreenshot()", snapshot: "app.getAXState()", getState: "app.getAXState()", type: "app.typeText(text)", press: "app.pressKey(key)",
  fill: "app.setValue(index, value)", hover: "app.click(index) (apps have no hover)", doubleClick: "app.click(index, { clickCount: 2 })", dblclick: "app.click(index, { clickCount: 2 })",
  rightClick: "app.click(index, { mouseButton: \"right\" })", evaluate: "app.getAXState() (apps run no JavaScript)", getByRole: "an element index from app.getAXState()",
  getByText: "app.find(text)", search: "app.find(text)", waitFor: "app.waitForText(text)", waitForSelector: "app.waitForText(text)",
  clickMenu: "app.menu(\"File\", \"Save\")", selectMenu: "app.menu(\"File\", \"Save\")", menuBar: "app.menuItems()", getMenu: "app.menuItems(\"File\")", listWindows: "app.windows()", getWindows: "app.windows()", selectWindow: "app.focusWindow(title)", activateWindow: "app.focusWindow(title)", locator: "an element index from app.getAXState()", activate: isHyprland ? "app.focusWindow(title)" : "app.getAXState() (it starts the app)",
};

// Key names the runtime does not know, mapped to the ones it does.
const KEY_ALIASES = { arrowup: "Up", arrowdown: "Down", arrowleft: "Left", arrowright: "Right" };
// xdotool names of punctuation keys. The runtime has no punctuation keys at all.
const PUNCTUATION_NAMES = {
  comma: ",", period: ".", minus: "-", equal: "=", slash: "/", backslash: "\\", semicolon: ";", apostrophe: "'", grave: "`",
  bracketleft: "[", bracketright: "]", plus: "+",
};

/**
 * A key chord for the native runtime's press_key.
 * @returns {{ key: string } | { text: string }}  `text`: a punctuation character, which the runtime can only type
 */
export function appKey(chord) {
  const text = String(chord).trim();
  // "+" alone and a trailing "++" mean the plus key.
  const parts = text === "+" ? ["plus"] : text.replace(/\+\+$/, "+plus").split("+");
  const name = parts.pop();
  const literal = PUNCTUATION_NAMES[name.toLowerCase()] ?? (name.length === 1 && !/[a-z0-9]/i.test(name) ? name : null);
  if (literal === null) return { key: [...parts, KEY_ALIASES[name.toLowerCase()] ?? name].join("+") };
  if (parts.length === 0) return { text: literal };
  throw new Error(`The app runtime cannot press ${JSON.stringify(literal)} with modifiers ("${chord}"): it has no punctuation keys. Run the menu command instead: app.menu("<Menu>", "<Item>"), for example app.menu("<App name>", "Settings…"); app.menuItems("<Menu>") lists a menu.`);
}

export function toolText(result) {
  return (result?.content ?? []).filter(item => item?.type === "text").map(item => item.text ?? "").filter(Boolean).join("\n");
}

export function toolImages(result) {
  return (result?.content ?? []).filter(item => item?.type === "image" && typeof item.data === "string");
}

// parseListApps is adapted from open-computer-use, MIT License, Copyright (c) 2026 Leo.
// The runtime's list_apps returns lines like "Calculator — com.apple.calculator [running, uses=4]".
export function parseListApps(text) {
  if (!text.trim() || /^No running top-level apps are visible/u.test(text.trim())) return [];
  return text.split(/\r?\n/).map(line => {
    const trimmed = line.trim();
    const match = /^(.*?)\s+(?:—|--)\s+(.+?)\s+\[([^\]]*)\]$/u.exec(trimmed);
    if (!match) return { id: trimmed, displayName: trimmed };
    const app = { id: match[2], displayName: match[1] };
    for (const marker of match[3].split(/,\s*/)) {
      if (marker === "running") app.isRunning = true;
      else if (marker.startsWith("last-used=")) app.lastUsedDate = marker.slice("last-used=".length);
      else if (marker.startsWith("uses=")) {
        const useCount = Number.parseInt(marker.slice("uses=".length), 10);
        if (Number.isSafeInteger(useCount)) app.useCount = useCount;
      }
    }
    return app;
  }).filter(app => app.id);
}

/**
 * Lines of an app state that match a query. The state is an indented tree, so the lines
 * a match is nested in are the nearest lines above it with a smaller indent.
 * @returns {{ total: number, matches: Array<{ index: number | null, line: string, path: string[] }> }}
 */
export function searchLines(state, query, limit = 25) {
  const isRegExp = Object.prototype.toString.call(query) === "[object RegExp]";
  const regex = isRegExp ? new RegExp(query.source, query.flags.replace(/[gy]/g, "")) : null;
  const needle = isRegExp ? "" : String(query ?? "").toLowerCase();
  const lines = state.split("\n");
  const indent = line => line.length - line.trimStart().length;
  const short = line => { const text = line.trim().replace(/,? ?Secondary Actions:.*$/, ""); return text.length > 50 ? `${text.slice(0, 50)}…` : text; };
  const matches = [];
  let total = 0;
  lines.forEach((line, at) => {
    const text = line.trim();
    // Element lines start with their index; the header lines above the tree do not.
    if (!/^\d+ /.test(text) || !(regex ? regex.test(text) : text.toLowerCase().includes(needle))) return;
    total++;
    if (matches.length >= limit) return;
    const path = [];
    for (let i = at - 1, level = indent(line); i >= 0 && level > 0 && path.length < 2; i--) {
      if (lines[i].trim() && indent(lines[i]) < level) { level = indent(lines[i]); if (/^\d+ /.test(lines[i].trim())) path.unshift(short(lines[i])); }
    }
    matches.push({ index: Number(/^\d+/.exec(text)[0]), line: text, path });
  });
  return { total, matches };
}

const snapshotOptions = ({ textLimit, maxTreeNodes, maxTreeDepth, windowPlacement }) => ({ textLimit, maxTreeNodes, maxTreeDepth, windowPlacement });

function snapshotArgs(options = {}) {
  const args = {};
  if (options.textLimit !== undefined) args.text_limit = options.textLimit;
  if (options.maxTreeNodes !== undefined) args.max_tree_nodes = options.maxTreeNodes;
  if (options.maxTreeDepth !== undefined) args.max_tree_depth = options.maxTreeDepth;
  if (options.windowPlacement !== undefined) args.window_placement = options.windowPlacement;
  return args;
}

/** What is printed of a state: whole lines up to the budget. */
export function capState(text, maxChars = MAX_STATE_CHARS) {
  if (text.length <= maxChars) return text;
  const end = Math.max(0, text.lastIndexOf("\n", maxChars));
  const left = text.slice(end + 1).split("\n").length;
  return `${text.slice(0, end)}\n… ${left} more lines not shown. Search the whole window with app.find(text), ${linux ? "show only the controls with getAXState({ interactive: true }), " : ""}or raise { maxChars }.`;
}

function elementIndex(value, method) {
  if (!Number.isInteger(value) || value < 0) throw new Error(`${method} expects an element index from the latest getAXState(), got ${JSON.stringify(value)}`);
  return String(value);
}

/**
 * @param {object} deps
 * @param {string} deps.app  name, bundle id, or path
 * @param {(tool: string, args: object) => Promise<any>} deps.call  native tool call; throws on isError
 * @param {{ write: Function, emitImage: Function }} deps.io
 * @param {(ms: number) => Promise<void>} [deps.sleep]  a sleep that ends when the js call is stopped
 */
export function createApp({ app, call, io, sleep = ms => new Promise(resolve => setTimeout(resolve, ms)) }) {
  let lastTree = null;
  let lastActionAt = 0;

  async function settle() {
    const wait = lastActionAt + SETTLE_MS - Date.now();
    if (wait > 0) await new Promise(resolve => setTimeout(resolve, wait));
  }

  async function act(tool, args) {
    try {
      return await call(tool, { app, ...args });
    } finally {
      lastActionAt = Date.now();
    }
  }

  // A diff is relative to the last state the model was shown, so a state read with
  // emit: false does not become the base of the next diff.
  function present(text, options) {
    if (options.emit === false) return;
    const shown = capState(text, options.maxChars);
    // The controls alone are shown whole, and are not the base of a later diff.
    if (options.interactive) return io.write(shown, "cua.state");
    const diff = lastTree !== null && !options.disableDiffing ? renderTreeDiff(lastTree, shown) : null;
    lastTree = shown;
    io.write(diff ?? shown, "cua.state");
  }

  // The state as text: compact on Linux (see compactTree), with keys and tokens masked.
  async function readState(options = {}) {
    if (options.interactive && !linux) throw new Error("getAXState({ interactive: true }) is available for Linux apps. Use app.find(text) to search a large window.");
    const result = await call("get_app_state", { app, ...snapshotArgs(options) });
    const raw = toolText(result);
    const text = linux && !options.raw ? compactTree(raw, { interactive: Boolean(options.interactive) }) : raw;
    noteProcess(raw);
    return { result, text: options.secrets ? text : maskSecrets(text) };
  }

  // tab.typeText(target, text) and tab.pressKey(target, key) take a target first. Accept
  // that shape here too: a null target means the focused element, and an element index
  // or [x, y] is clicked first to focus it.
  async function afterTarget(args) {
    if (args.length < 2 || !(typeof args[1] === "string" || Array.isArray(args[1]))) return args;
    const [target, ...rest] = args;
    if (target !== null && target !== undefined) await binding.click(target);
    return rest;
  }

  // How System Events finds this app: by the name in the state's header ("…, App: Notes.").
  let processName = null;
  const noteProcess = text => { processName = /^Window: .*, App: (.+)\.$/m.exec(text)?.[1] ?? processName; return text; };
  async function systemProcess() {
    if (process.platform !== "darwin") throw new Error("System Events is macOS-only. On Omarchy use app.find(), app.click() or app.pressKey() for menu commands.");
    if (!processName) noteProcess(toolText(await call("get_app_state", { app, text_limit: 1, max_tree_nodes: 1 })));
    if (processName) return processRef({ name: processName });
    return /^[\w-]+(\.[\w-]+)+$/.test(app) && !app.endsWith(".app") ? processRef({ bundleId: app }) : processRef({ name: app.split("/").pop().replace(/\.app$/i, "") });
  }
  const pathOf = args => (Array.isArray(args[0]) ? args[0] : args).map(String);

  const binding = {
    get id() { return app; },

    async getAXState(options = {}) {
      await settle();
      const { text } = await readState(options);
      present(text, options);
      return text;
    },

    /** Run a menu command: app.menu("View", "Scientific"), app.menu("File", "Export To", "PDF…"). */
    async menu(...args) {
      const path = pathOf(args);
      if (path.length < 2) throw new Error("app.menu expects the menu and the item, for example app.menu(\"File\", \"Save\"). app.menuItems(\"File\") lists a menu.");
      try { return await clickMenu(await systemProcess(), path); } finally { lastActionAt = Date.now(); }
    },

    /** The menus of the menu bar, or the items of one menu or submenu ("-" is a separator). */
    async menuItems(...args) {
      const path = pathOf(args);
      const names = await menuItems(await systemProcess(), path);
      io.write(`${path.length ? `Menu ${path.join(" > ")}` : "Menu bar"} of ${processName ?? app}: ${names.join(", ") || "(empty)"}`, "cua.state");
      return names;
    },

    /** Titles of the app's windows. The state shows one window: the front one. */
    async windows(options = {}) {
      const names = isHyprland ? await call("windows", { app }) : await windowNames(await systemProcess());
      if (options.emit !== false) io.write(`Windows of ${processName ?? app}: ${names.map(name => JSON.stringify(name)).join(", ") || "(none)"}`, "cua.state");
      return names;
    },

    /** Put another window of the app in front of its windows, so that the state shows it. */
    async focusWindow(title) {
      try {
        if (isHyprland) return await call("focus_window", { app, title: String(title) });
        return await raiseWindow(await systemProcess(), title);
      } finally { lastActionAt = Date.now(); lastTree = null; }
    },

    /** Wait until the state holds a text (or matches a RegExp), or until it is gone. Returns the line. */
    async waitForText(query, options = {}) {
      const timeoutMs = options.timeoutMs ?? options.timeout ?? 15_000;
      const deadline = Date.now() + timeoutMs;
      const shown = Object.prototype.toString.call(query) === "[object RegExp]" ? String(query) : JSON.stringify(query);
      for (;;) {
        const { text } = await readState({ ...snapshotOptions(options), secrets: true });
        const hit = searchLines(text, query, 1).matches[0]?.line ?? null;
        if (options.gone ? hit === null : hit !== null) return options.gone ? true : hit;
        const left = deadline - Date.now();
        if (left <= 0) throw new Error(`The text ${shown} did not ${options.gone ? "go away" : "appear"} in ${app} within ${timeoutMs} ms. Pass a longer { timeoutMs }, with a js timeout_ms above it.`);
        await sleep(Math.min(options.intervalMs ?? 500, left));
      }
    },

    async getScreenshot(options = {}) {
      await settle();
      const result = isHyprland ? await call("screenshot", { app }) : await call("get_app_state", { app, ...snapshotArgs(options), text_limit: 1 });
      const image = toolImages(result)[0];
      if (!image) throw new Error(`Screenshot unavailable for ${app}. Run claude-cua doctor.`);
      const bytes = Buffer.from(image.data, "base64");
      if (options.path) writeFileSync(String(options.path), bytes);
      if (options.emit !== false) await io.emitImage({ bytes, mimeType: image.mimeType ?? "image/png" });
      return bytes;
    },

    async getAXStateAndScreenshot(options = {}) {
      await settle();
      const { result, text: state } = await readState(options);
      present(state, options);
      if (isHyprland) return { state, screenshot: await binding.getScreenshot(options) };
      const image = toolImages(result)[0];
      if (!image) return { state };
      const screenshot = Buffer.from(image.data, "base64");
      if (options.emit !== false) await io.emitImage({ bytes: screenshot, mimeType: image.mimeType ?? "image/png" });
      return { state, screenshot };
    },

    /** Lines of the state that contain a text (or match a RegExp), each with the elements it is inside. */
    async find(query, options = {}) {
      await settle();
      const { text } = await readState({ ...snapshotOptions(options), secrets: options.secrets });
      const { total, matches } = searchLines(text, query, options.limit ?? 25);
      if (options.emit !== false) {
        const shown = Object.prototype.toString.call(query) === "[object RegExp]" ? String(query) : JSON.stringify(query);
        io.write(total === 0
          ? `No element matches ${shown} in ${app}. Try another word, a larger { textLimit }, or a screenshot.`
          : [`${total} ${total === 1 ? "match" : "matches"} for ${shown} in ${app}${total > matches.length ? ` (first ${matches.length} shown)` : ""}:`,
            ...matches.map(match => `${match.line}${match.path.length ? `   (in ${match.path.join(" > ")})` : ""}`)].join("\n"), "cua.state");
      }
      return matches;
    },

    async click(target, options = {}) {
      const args = Array.isArray(target) ? { x: target[0], y: target[1] } : { element_index: elementIndex(target, "click") };
      if (options.mouseButton !== undefined) args.mouse_button = { l: "left", r: "right", m: "middle" }[options.mouseButton] ?? options.mouseButton;
      if (options.clickCount !== undefined) args.click_count = options.clickCount;
      if (options.clickMethod !== undefined) args.click_method = options.clickMethod;
      await act("click", args);
    },

    async drag(from, to) {
      await act("drag", { from_x: from[0], from_y: from[1], to_x: to[0], to_y: to[1] });
    },

    async scroll(target, direction, pages = 1) {
      if (Array.isArray(target)) throw new Error("App scroll needs an element index (for example a scroll area) from getAXState(); coordinate scroll is not supported for apps.");
      const dir = DIRECTIONS[direction];
      if (!dir) throw new Error(`scroll direction must be up, down, left, or right, got ${JSON.stringify(direction)}`);
      await act("scroll", { element_index: elementIndex(target, "scroll"), direction: dir, pages: typeof pages === "number" ? pages : 1 });
    },

    async typeText(...args) {
      const [text, options = {}] = await afterTarget(args);
      await act("type_text", { text: String(text), ...(options.keyMethod ? { key_method: options.keyMethod } : {}) });
    },

    async pressKey(...args) {
      const [key, options = {}] = await afterTarget(args);
      const method = options.keyMethod ? { key_method: options.keyMethod } : {};
      for (const chord of Array.isArray(key) ? key : [key]) {
        const mapped = isHyprland ? { key: String(chord) } : appKey(chord);
        if (mapped.text !== undefined) await act("type_text", { text: mapped.text, ...method });
        else await act("press_key", { key: mapped.key, ...method });
      }
    },

    async setValue(index, value) {
      await act("set_value", { element_index: elementIndex(index, "setValue"), value: String(value) });
    },

    async performSecondaryAction(index, action) {
      await act("perform_secondary_action", { element_index: elementIndex(index, "performSecondaryAction"), action: String(action) });
    },

    async selectText() {
      throw new Error("selectText is not available for native apps. Click the field, then use pressKey (for example Shift+Left) to select.");
    },

    /** Paste through the system pasteboard; the user's pasteboard is restored afterwards. */
    async paste(text, options = {}) {
      const format = options.format ?? "text";
      if (!["text", "md", "html"].includes(format)) throw new Error("paste format must be \"text\", \"md\", or \"html\"");
      if (isHyprland) return act("paste", { text: String(text), format });
      await withPasteboard(String(text), format, () => act("press_key", { key: "super+v", ...(options.keyMethod ? { key_method: options.keyMethod } : {}) }));
    },
  };
  return withHints(Object.freeze(binding), "app", APP_HINTS, "apps");
}
