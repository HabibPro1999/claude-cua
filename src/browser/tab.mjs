// The `Tab` object returned by cua.createBrowserTab() / cua.getTab(): observation,
// indexed and coordinate input, navigation, dialogs, and Playwright-style locators.
// Everything goes through CDP commands relayed by the Chrome extension.

import { writeFileSync } from "node:fs";
import { renderTreeDiff } from "../diff.mjs";
import { withHints } from "../hints.mjs";
import { ElementRegistry, renderAXTree, searchAXTree } from "./axtree.mjs";
import { modifierMask, parseChord } from "./keys.mjs";
import * as scripts from "./page-scripts.mjs";
import { maskSecrets } from "../secrets.mjs";

const GROUP = "claude-cua";
const MAX_SHOT_EDGE = 1440;
const DEFAULT_LOCATOR_TIMEOUT_MS = 5_000;
// One state stays well under the host's limit for a tool result (about 25k tokens).
const MAX_STATE_CHARS = 32_000;
const MAX_TEXT_CHARS = 20_000;
// The accessibility tree is reused while the page reports no change, for at most this
// long: a few changes (a value set by a script) leave no trace the page can report.
const AX_CACHE_MS = 3_000;
// Requests that decide what the page shows next. Images, fonts, media, pings and
// long-lived streams (WebSocket, EventSource) are not waited for.
const TRACKED_REQUESTS = new Set(["Document", "XHR", "Fetch", "Script", "Stylesheet"]);
// A request older than this is a long poll or a stream, not something to wait for.
const REQUEST_SETTLE_MS = 5_000;
const STOPPED = /^This js call was stopped/;
const MAX_LOGGED_REQUESTS = 400;
// The page's alert, confirm and prompt are answered for the agent this long after it last
// touched the tab; then the browser's own dialogs are back, also when the server was killed.
const DIALOG_HOLD_MS = 30_000;
const DIALOG_RENEW_MS = 10_000;
// What tab.requests() lists unless a type is asked for: the page's data and documents.
const DATA_REQUESTS = new Set(["xhr", "fetch", "document"]);
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const isRegExp = value => Object.prototype.toString.call(value) === "[object RegExp]";
const isLocator = value => Boolean(value && value[LOCATOR]);
const LOCATOR = Symbol("locator");
// An element reference is its backend node id (a number) in the page's own process, or
// "<session id>:<backend node id>" for an element in a frame of another site, which
// Chrome runs as a separate target with its own node ids.
const sessionOf = ref => (typeof ref === "string" ? ref.slice(0, ref.lastIndexOf(":")) : undefined);
const backendOf = ref => (typeof ref === "string" ? Number(ref.slice(ref.lastIndexOf(":") + 1)) : ref);
const refIn = (sessionId, backendNodeId) => (sessionId ? `${sessionId}:${backendNodeId}` : backendNodeId);
// Same-process frames read per tree; a page with more is mostly ads and trackers.
const MAX_FRAMES = 30;
const DIRECTIONS = { u: "up", d: "down", l: "left", r: "right", up: "up", down: "down", left: "left", right: "right" };
const BUTTONS = { left: "left", l: "left", right: "right", r: "right", middle: "middle", m: "middle" };
const BUTTON_BITS = { left: 1, right: 2, middle: 4 };
// Playwright/ARIA role names to the role names Chrome reports.
const ROLE_ALIASES = {
  img: ["image", "img"], image: ["image", "img"], option: ["option", "MenuListOption", "ListBoxOption"],
  textbox: ["textbox", "searchbox", "TextField"], searchbox: ["searchbox"], text: ["StaticText"],
};

/** Width and height of a PNG or JPEG. */
export function imageSize(bytes) {
  if (bytes.length > 24 && bytes[0] === 0x89 && bytes.toString("ascii", 1, 4) === "PNG") return { width: bytes.readUInt32BE(16), height: bytes.readUInt32BE(20) };
  if (bytes[0] === 0xff && bytes[1] === 0xd8) {
    let offset = 2;
    while (offset + 9 < bytes.length) {
      if (bytes[offset] !== 0xff) { offset++; continue; }
      const marker = bytes[offset + 1];
      const length = bytes.readUInt16BE(offset + 2);
      if (marker >= 0xc0 && marker <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(marker)) return { width: bytes.readUInt16BE(offset + 7), height: bytes.readUInt16BE(offset + 5) };
      offset += 2 + length;
    }
  }
  return null;
}

function stripTags(html) {
  return html.replace(/<(br|\/p|\/div|\/li|\/h[1-6])\s*\/?>/gi, "\n").replace(/<[^>]+>/g, "").replace(/&nbsp;/g, " ").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
}

// Wrong names the model tends to try (mostly Playwright's) and what to use instead.
const TAB_HINTS = {
  screenshot: "tab.getScreenshot()", snapshot: "tab.getAXState()", getState: "tab.getAXState()", content: "tab.evaluate(() => document.documentElement.outerHTML)",
  innerText: "tab.getText()", textContent: "tab.getText()", innerHTML: "tab.getMarkdown() or tab.evaluate(() => document.body.innerHTML)", waitForTimeout: "cua.sleep(ms)", waitForSelector: "tab.locator(css).waitFor()",
  waitForRequest: "tab.waitForResponse(url) or tab.requests()", network: "tab.requests()", networkLog: "tab.requests()", getRequests: "tab.requests()", waitForEvent: "tab.waitForPopup(action), tab.waitForDownload(action) or tab.waitForResponse(url)", waitFor: "tab.waitForText(text), tab.waitForFunction(fn) or locator.waitFor()",
  search: "tab.find(text)", findText: "tab.find(text)", getContent: "tab.getMarkdown()", text: "tab.getText()", markdown: "tab.getMarkdown()", table: "tab.getTable()",
  waitForNavigation: "tab.waitForURL(matcher) or tab.waitForLoadState()", fill: "tab.locator(css).fill(value) or tab.setValue(target, value)",
  type: "tab.typeText(target, text)", press: "tab.pressKey(target, key)", keyboard: "tab.pressKey(target, key) or tab.typeText(target, text)",
  mouse: "tab.click(target) or tab.drag(from, to)", goBack: "tab.back()", goForward: "tab.forward()", bringToFront: "tab.activate()",
  $: "tab.locator(css)", $$: "tab.locator(css).all()", querySelector: "tab.locator(css)", querySelectorAll: "tab.locator(css).all()",
  getByAltText: "tab.locator('[alt=\"…\"]')", getByTitle: "tab.locator('[title=\"…\"]')", selectOption: "tab.setValue(target, option) or locator.selectOption(option)",
  setInputFiles: "tab.uploadFiles(target, paths)", dblclick: "tab.click(target, { clickCount: 2 })",
};
const LOCATOR_HINTS = {
  screenshot: "locator.getScreenshot()", text: "locator.getText()", snapshot: "locator.getAXState()", ariaSnapshot: "locator.getAXState()", isHidden: "!(await locator.isVisible())", isDisabled: "!(await locator.isEnabled())", clear: "locator.fill(\"\")",
  tap: "locator.click()", innerHTML: "locator.evaluate(el => el.innerHTML)", getByAltText: "locator.locator('[alt=\"…\"]')", getByTitle: "locator.locator('[title=\"…\"]')",
  allInnerTexts: "locator.getText()", allTextContents: "locator.getText()", and: "locator.filter({ hasText })", or: "two locators",
  uploadFiles: "locator.setInputFiles(paths)", setValue: "locator.fill(value)", typeText: "locator.type(text)", pressKey: "locator.press(key)",
};

// Wait options take timeoutMs; Playwright's name, timeout, is accepted too.
const timeoutOf = (options, fallback) => options?.timeoutMs ?? options?.timeout ?? fallback;

const showMatcher = value => (isRegExp(value) ? String(value) : JSON.stringify(value));

// A string or RegExp as page-function arguments: [needle, "regex" | "exact" | "includes", flags].
// The g and y flags make RegExp.test() remember its position, so they are dropped.
function matcherArgs(value, exact) {
  if (isRegExp(value)) return [value.source, "regex", value.flags.replace(/[gy]/g, "")];
  return [String(value), exact ? "exact" : "includes", ""];
}

function describeSteps(steps) {
  return `tab${steps.map(step => {
    switch (step.kind) {
      case "css": return `.locator(${JSON.stringify(step.css)})`;
      case "role": return `.getByRole(${JSON.stringify(step.role)}${step.name !== undefined ? `, { name: ${showMatcher(step.name)} }` : ""})`;
      case "text": return `.getByText(${showMatcher(step.text)})`;
      case "label": return `.getByLabel(${showMatcher(step.text)})`;
      case "placeholder": return `.getByPlaceholder(${showMatcher(step.text)})`;
      case "testId": return `.getByTestId(${JSON.stringify(step.id)})`;
      case "nth": return `.nth(${step.index})`;
      case "filter": return `.filter({ ${[["hasText", step.hasText], ["hasNotText", step.hasNotText]].filter(([, value]) => value !== undefined).map(([key, value]) => `${key}: ${showMatcher(value)}`).join(", ")} })`;
      default: return "";
    }
  }).join("")}`;
}

/**
 * @param {object} deps
 * @param {number} deps.id  Chrome tab id
 * @param {object} deps.bridge  kernel bridge (request, onEvent)
 * @param {{ write: Function, emitImage: Function }} deps.io
 * @param {() => void} deps.onClose
 * @param {string} [deps.profile]  Chrome profile label, shown in the state header
 * @param {(url: string) => void} [deps.onObserve]  called with the page URL before a state is shown
 * @param {(action: Function | undefined, options: object) => Promise<object>} [deps.openPopup]  binds a tab that an action opens
 */
export function createTab({ id, bridge, io, onClose, profile, onObserve, openPopup }) {
  const browserCall = (method, params = {}, timeoutMs) => bridge.request("browser", method, params, timeoutMs);
  const cdpRaw = (method, params = {}, timeoutMs) => browserCall("executeCdp", { tabId: id, method, commandParams: params }, timeoutMs);

  const registry = new ElementRegistry();
  const state = {
    closed: false, url: "", mainFrameId: null, navigating: false, dialog: null, logs: [],
    lastTree: null, settledFor: "read", filledAt: 0, lastActionAt: 0, actionSeq: 0, busySince: null, busyWaited: false, shotRatio: 1, shotOrigin: [0, 0], dpr: null, ready: null,
    // Dialogs from before this binding belong to an earlier one.
    dialogsSeen: Date.now(), dialogsHeldAt: 0, dialogScript: null,
    requests: new Map(), lastNetworkAt: 0, axCache: null,
    // The last requests of the page, by request id, oldest first.
    net: new Map(),
    // Frames of another site run in their own process: target id (= frame id) → { sessionId, url }.
    sessions: new Map(),
  };
  // Waits end at once when the js call is stopped.
  const pause = ms => (bridge.sleep ? bridge.sleep(ms) : sleep(ms));

  const pushLog = (level, text) => {
    state.logs.push({ level, text: String(text ?? ""), time: new Date().toISOString() });
    if (state.logs.length > 300) state.logs.splice(0, state.logs.length - 300);
  };

  const unsubscribe = bridge.onEvent(event => {
    if (event.method === "cua.attached" && event.params?.tabId === id) { state.ready = null; state.requests.clear(); state.sessions.clear(); return; }
    if (event.method !== "onCDPEvent" || event.params?.source?.tabId !== id) return;
    const params = event.params.params ?? {};
    if (event.params.method === "Target.attachedToTarget") {
      if (params.targetInfo?.type === "iframe") state.sessions.set(params.targetInfo.targetId, { sessionId: params.sessionId, url: params.targetInfo.url ?? "" });
      state.axCache = null;
      return;
    }
    if (event.params.method === "Target.detachedFromTarget") {
      for (const [targetId, entry] of state.sessions) if (entry.sessionId === params.sessionId) state.sessions.delete(targetId);
      state.axCache = null;
      return;
    }
    // Other events of a child session (a frame of another site) are not the page's own.
    if (event.params.source.sessionId) return;
    const isMain = frameId => !state.mainFrameId || frameId === state.mainFrameId;
    switch (event.params.method) {
      case "Page.frameStartedNavigating":
        if (isMain(params.frameId) && !/samedocument/i.test(params.navigationType ?? "")) state.navigating = true;
        break;
      case "Page.frameStartedLoading":
        if (isMain(params.frameId)) state.navigating = true;
        break;
      case "Page.frameNavigated":
        if (!params.frame?.parentId) {
          state.mainFrameId = params.frame.id;
          state.url = params.frame.url;
          state.lastTree = null;
          state.axCache = null;
          state.requests.clear();
          registry.reset();
        }
        break;
      case "Page.navigatedWithinDocument":
        if (isMain(params.frameId)) state.url = params.url;
        break;
      case "Page.domContentEventFired":
      case "Page.loadEventFired":
        state.navigating = false;
        break;
      case "Page.frameStoppedLoading":
        if (isMain(params.frameId)) state.navigating = false;
        break;
      case "Page.javascriptDialogOpening":
        state.dialog = { type: params.type, message: params.message, defaultPrompt: params.defaultPrompt ?? "" };
        break;
      case "Page.javascriptDialogClosed":
        state.dialog = null;
        break;
      case "Runtime.consoleAPICalled":
        pushLog(params.type, (params.args ?? []).map(arg => arg.value ?? arg.description ?? arg.unserializableValue ?? "").join(" "));
        break;
      case "Runtime.exceptionThrown":
        pushLog("error", params.exceptionDetails?.exception?.description ?? params.exceptionDetails?.text);
        break;
      case "Inspector.detached":
        state.ready = null;
        break;
      case "Network.requestWillBeSent":
        // A redirect reports the same request id again; the entry then describes the last hop.
        state.net.delete(params.requestId);
        state.net.set(params.requestId, { id: params.requestId, method: params.request?.method ?? "GET", url: params.request?.url ?? "", type: String(params.type ?? "Other").toLowerCase(), startedAt: Date.now() });
        if (state.net.size > MAX_LOGGED_REQUESTS) state.net.delete(state.net.keys().next().value);
        if (TRACKED_REQUESTS.has(params.type) && isMain(params.frameId)) {
          state.requests.set(params.requestId, Date.now());
          state.lastNetworkAt = Date.now();
          if (state.requests.size > 500) state.requests.delete(state.requests.keys().next().value);
        }
        break;
      case "Network.responseReceived": {
        const entry = state.net.get(params.requestId);
        if (entry) Object.assign(entry, { status: params.response?.status, mime: params.response?.mimeType ?? "", url: params.response?.url || entry.url });
        break;
      }
      case "Network.loadingFinished":
      case "Network.loadingFailed": {
        const entry = state.net.get(params.requestId);
        if (entry) Object.assign(entry, { endedAt: Date.now(), ...(event.params.method === "Network.loadingFailed" ? { failed: true } : {}) });
        if (state.requests.delete(params.requestId)) state.lastNetworkAt = Date.now();
        break;
      }
      default:
    }
  });

  function assertOpen() {
    if (state.closed) throw new Error(`Tab ${id} is closed. Use cua.listTabs() and cua.getTab() or cua.createBrowserTab().`);
  }

  async function cdp(method, params = {}, timeoutMs) {
    assertOpen();
    return cdpRaw(method, params, timeoutMs);
  }

  // A command in the page's own session, or in the session of a frame of another site.
  async function cdpIn(sessionId, method, params = {}, timeoutMs) {
    if (!sessionId) return cdp(method, params, timeoutMs);
    assertOpen();
    return browserCall("executeCdp", { tabId: id, sessionId, method, commandParams: params }, timeoutMs);
  }
  const nodeCdp = (ref, method, params = {}, timeoutMs) => cdpIn(sessionOf(ref), method, { ...params, backendNodeId: backendOf(ref) }, timeoutMs);

  // The frames of another site, each with the <iframe> element that holds it.
  async function frameSessions() {
    const entries = [...state.sessions].map(([targetId, entry]) => ({ targetId, ...entry }));
    await Promise.all(entries.map(async entry => {
      entry.owner = (await cdp("DOM.getFrameOwner", { frameId: entry.targetId }).catch(() => null))?.backendNodeId;
    }));
    return entries.filter(entry => entry.owner !== undefined);
  }

  // The session of the frame that an <iframe> element holds, when it is of another site.
  async function sessionHeldBy(ref) {
    if (typeof ref !== "number" || !state.sessions.size) return undefined;
    return (await frameSessions()).find(entry => entry.owner === ref)?.sessionId;
  }

  // Where a frame of another site starts in the page's viewport, in CSS pixels.
  async function frameOrigin(sessionId) {
    if (!sessionId) return [0, 0];
    const entry = (await frameSessions()).find(candidate => candidate.sessionId === sessionId);
    if (!entry) throw new Error("That element is in a frame that is gone. Call getAXState() for fresh indices.");
    const { model } = await cdp("DOM.getBoxModel", { backendNodeId: entry.owner });
    return [model.content[0], model.content[1]];
  }

  async function ready() {
    assertOpen();
    state.ready ??= (async () => {
      state.dialogsHeldAt = 0;
      state.dialogScript = null;
      // The first command attaches the debugger; the rest do not depend on each other.
      await cdpRaw("Page.enable");
      const [{ frameTree }] = await Promise.all([
        cdpRaw("Page.getFrameTree"),
        cdpRaw("Runtime.enable"),
        cdpRaw("DOM.enable").catch(() => {}),
        // Request starts and ends, so an observation can wait for data the page is loading.
        cdpRaw("Network.enable").catch(() => {}),
        // Agent tabs are background tabs: report focus (some pages gate input on it) and
        // keep Chrome from freezing the page while the agent works in it.
        cdpRaw("Emulation.setFocusEmulationEnabled", { enabled: true }).catch(() => {}),
        cdpRaw("Page.setWebLifecycleState", { state: "active" }).catch(() => {}),
        // Frames of another site are separate targets; attach to them through this session.
        // An earlier binding of this tab may have attached already, and Chrome reports a
        // frame only when it attaches: turn it off and on to be told about each frame again.
        cdpRaw("Target.setAutoAttach", { autoAttach: false, waitForDebuggerOnStart: false, flatten: true }).catch(() => {})
          .then(() => { state.sessions.clear(); return cdpRaw("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: false, flatten: true }); }).catch(() => {}),
        holdDialogs(),
      ]);
      state.mainFrameId = frameTree.frame.id;
      state.url = frameTree.frame.url;
    })();
    try {
      await state.ready;
    } catch (error) {
      state.ready = null;
      throw error;
    }
    await holdDialogs();
  }

  // Answer the page's dialogs for the agent for a while longer (see dialogShim), in this
  // document and in the ones it loads next. Waits only when the last time ran out.
  async function holdDialogs() {
    const age = Date.now() - state.dialogsHeldAt;
    if (state.dialog || age < DIALOG_RENEW_MS) return;
    state.dialogsHeldAt = Date.now();
    const source = scripts.dialogShim(Date.now() + DIALOG_HOLD_MS);
    const renewed = Promise.all([
      cdpRaw("Page.addScriptToEvaluateOnNewDocument", { source }).catch(() => null),
      cdpRaw("Runtime.evaluate", { expression: source }, 5_000).catch(() => {}),
    ]).then(([added]) => {
      const old = state.dialogScript;
      state.dialogScript = added?.identifier ?? null;
      if (old) return cdpRaw("Page.removeScriptToEvaluateOnNewDocument", { identifier: old }).catch(() => {});
    });
    if (age > DIALOG_HOLD_MS - DIALOG_RENEW_MS) await renewed;
  }

  function guardDialog() {
    if (state.dialog) throw new Error(`A JavaScript ${state.dialog.type} dialog is open (${JSON.stringify(state.dialog.message)}). Call tab.acceptDialog() or tab.dismissDialog() first.`);
  }

  function acted({ filledAt = 0 } = {}) {
    // Requests that an earlier settle already waited for are not waited for again.
    if (state.busyWaited) state.busySince = null;
    state.busyWaited = false;
    state.settledFor = null;
    state.filledAt = filledAt;
    state.lastActionAt = Date.now();
    state.actionSeq++;
    // Requests from about the time of the action on are taken to be its result.
    state.busySince ??= Date.now() - 1_000;
  }

  // A request of the main frame, started at or after `since`, is in flight and young
  // enough to be worth waiting for (an old one is a long poll or a stream).
  function networkBusy({ since = 0, maxAgeMs = REQUEST_SETTLE_MS } = {}) {
    const now = Date.now();
    for (const [requestId, startedAt] of state.requests) {
      if (now - startedAt > 60_000) state.requests.delete(requestId);
      else if (startedAt >= since && now - startedAt < maxAgeMs) return true;
    }
    return false;
  }

  // After an action, wait for the navigation and the requests it started, and for a quiet
  // DOM. `use` says what comes next:
  // - "read": the page is shown or a value is returned, and nobody looks a second time. The
  //   page gets 150 ms to start something, then the DOM must be quiet for about 240 ms.
  // - "act": another action on a locator, which looks for its element until it is there. A
  //   page that asked the network for nothing gets 60 ms, and must be quiet for 80 ms.
  // A read after an "act" settle still waits for the rest of its own time.
  async function settle(use = "read") {
    if (state.settledFor === "read" || state.settledFor === use) return;
    const { actionSeq, lastActionAt } = state;
    const acting = use === "act";
    const since = state.busySince ?? 0;
    const grace = lastActionAt + (acting ? 60 : 150) - Date.now();
    if (grace > 0) await sleep(grace);
    const deadline = Date.now() + 15_000;
    while (state.navigating && !state.dialog && Date.now() < deadline) await sleep(50);
    state.navigating = false;
    // Quiet: no request in flight and the mutation count unchanged for two polls in a row.
    // A busy DOM is given 2.5 s; a request in flight extends that to 6 s.
    const started = Date.now();
    let last = null;
    let stable = 0;
    while (!state.dialog) {
      const busy = networkBusy({ since });
      if (Date.now() - started >= (busy ? 6_000 : 2_500)) break;
      const count = await evaluateValue(scripts.MUTATION_COUNT, { awaitPromise: false }).catch(() => null);
      if (count === null || count < 0) break;
      stable = count === last && !busy ? stable + 1 : 0;
      if (stable >= 2) break;
      last = count;
      await sleep(acting && state.lastNetworkAt < since ? 40 : 120);
    }
    if (state.actionSeq === actionSeq) { state.settledFor = use; state.busyWaited = true; }
  }

  // Filling a text field is over when the call returns: the page's own handlers have run.
  // Unless they asked the network for something, the next action need not wait at all.
  async function onlyFilled() {
    if (!state.filledAt || state.settledFor !== null) return false;
    const grace = state.lastActionAt + 25 - Date.now();
    if (grace > 0) await sleep(grace);
    return !state.navigating && !state.dialog && state.lastNetworkAt < state.filledAt;
  }

  // Repeat a check until it returns a truthy value. An error from the check (the page
  // is navigating, the element is not there yet) counts as "not yet".
  async function poll(check, { timeoutMs, intervalMs = 100, what }) {
    const deadline = Date.now() + timeoutMs;
    let lastError = null;
    for (let delay = intervalMs; ; delay = Math.min(delay * 1.5, Math.max(intervalMs, 500))) {
      if (!state.closed) void holdDialogs();
      try {
        const value = await check();
        if (value) return value;
        lastError = null;
      } catch (error) {
        if (state.closed || STOPPED.test(error.message)) throw error;
        lastError = error;
      }
      const left = deadline - Date.now();
      if (left <= 0) throw new Error(`${what} within ${timeoutMs} ms${lastError ? ` (last error: ${lastError.message})` : ""}. Pass a longer { timeoutMs }, with a js timeout_ms above it.`);
      await pause(Math.min(delay, left));
    }
  }

  // The accessibility tree, reused while the page reports no change since it was read.
  async function axNodes() {
    const stamp = state.dialog ? null : await evaluateValue(scripts.CHANGE_STAMP, { awaitPromise: false }).catch(() => null);
    const cache = state.axCache;
    if (cache && stamp !== null && cache.stamp === stamp && cache.seq === state.actionSeq && Date.now() - cache.at < AX_CACHE_MS) return cache.nodes;
    const seq = state.actionSeq;
    const read = (commandParams, sessionId) => browserCall("executeCdp", {
      tabId: id, sessionId, method: "Accessibility.getFullAXTree", commandParams, compact: sessionId ? { prefix: `${sessionId}:` } : true,
    }, 30_000).then(result => result.nodes);
    // Same-process frames, parents before children, each with its <iframe> element.
    const sameProcess = async () => {
      const { frameTree } = await cdp("Page.getFrameTree");
      const list = [];
      const walk = node => { for (const child of node.childFrames ?? []) { if (list.length < MAX_FRAMES) list.push(child.frame.id); walk(child); } };
      walk(frameTree);
      return Promise.all(list.map(async frameId => {
        const [frame, owner] = await Promise.all([read({ frameId }).catch(() => null), cdp("DOM.getFrameOwner", { frameId }).catch(() => null)]);
        return frame && owner ? { nodes: frame, owner: owner.backendNodeId } : null;
      }));
    };
    const otherSites = async () => Promise.all((await frameSessions()).map(async entry => {
      const frame = await read({}, entry.sessionId).catch(() => null);
      return frame ? { nodes: frame, owner: entry.owner } : null;
    }));
    const [nodes, local, remote] = await Promise.all([read({}), sameProcess().catch(() => []), otherSites().catch(() => [])]);
    // Hang each frame's tree under the <iframe> element that holds it. A frame whose
    // element is not in the tree (hidden) is left out.
    const byBackend = new Map(nodes.map(node => [node.backendDOMNodeId, node]));
    let frames = 0;
    for (const frame of [...local, ...remote]) {
      const owner = frame && byBackend.get(frame.owner);
      const root = frame?.nodes.find(node => node.parentId === undefined);
      if (!owner || owner.ignored || !root) continue;
      owner.childIds = [root.nodeId];
      root.parentId = owner.nodeId;
      root.frameRoot = true;
      for (const node of frame.nodes) { nodes.push(node); if (node.backendDOMNodeId !== undefined) byBackend.set(node.backendDOMNodeId, node); }
      frames++;
    }
    // The stamp was read before the tree, so a change during the read makes the next call read again.
    // It counts changes of the page's own document only, so a tree with frames is kept for a shorter time.
    state.axCache = stamp === null ? null : { nodes, stamp, seq, at: frames ? Date.now() - AX_CACHE_MS + 1_000 : Date.now() };
    return nodes;
  }

  // Where each laid-out element is relative to the viewport, and which elements start a
  // pointer cursor (clickable even without a role).
  async function layout() {
    const metrics = await cdp("Page.getLayoutMetrics");
    const vv = metrics.cssVisualViewport ?? metrics.visualViewport;
    const snapshot = await browserCall("executeCdp", {
      tabId: id, method: "DOMSnapshot.captureSnapshot", commandParams: { computedStyles: ["cursor"] }, compact: { cssContentWidth: metrics.cssContentSize?.width ?? 0 },
    }, 30_000);
    const [left, top, right, bottom] = [vv.pageX, vv.pageY, vv.pageX + vv.clientWidth, vv.pageY + vv.clientHeight];
    const where = new Map();
    snapshot.backendIds.forEach((backend, i) => {
      const [x, y, width, height] = snapshot.boxes.slice(i * 4, i * 4 + 4);
      where.set(backend, width <= 0 || height <= 0 ? "out" : y >= bottom ? "below" : y + height <= top ? "above" : x >= right || x + width <= left ? "out" : "in");
    });
    return { position: backend => where.get(backend), clickable: new Set(snapshot.pointers) };
  }

  async function evaluateValue(expression, { awaitPromise = true } = {}) {
    guardDialog();
    const result = await cdp("Runtime.evaluate", { expression, awaitPromise, returnByValue: true, userGesture: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text ?? "evaluation failed");
    return result.result?.value;
  }

  function nodeError(error) {
    if (/No node|Could not find node|does not belong to the document|Node is detached|Session with given id not found/i.test(error.message)) return new Error("That element no longer exists in the page. Call getAXState() for fresh indices, or use a locator.");
    return error;
  }

  // Call a page function with `this` bound to a DOM node. objectArgs are remote object ids
  // passed before the plain values.
  async function callOn(ref, functionDeclaration, args = [], { returnByValue = true, objectArgs = [] } = {}) {
    guardDialog();
    const sessionId = sessionOf(ref);
    try {
      const { object } = await nodeCdp(ref, "DOM.resolveNode", { objectGroup: GROUP });
      const callArgs = [...objectArgs.map(objectId => ({ objectId })), ...args.map(value => ({ value }))];
      const result = await cdpIn(sessionId, "Runtime.callFunctionOn", { functionDeclaration, objectId: object.objectId, arguments: callArgs, returnByValue, awaitPromise: true, userGesture: true, objectGroup: GROUP });
      if (result.exceptionDetails) throw new Error((result.exceptionDetails.exception?.description ?? result.exceptionDetails.text ?? "page function failed").split("\n")[0]);
      return returnByValue ? result.result?.value : result.result;
    } catch (error) {
      throw nodeError(error);
    } finally {
      void cdpIn(sessionId, "Runtime.releaseObjectGroup", { objectGroup: GROUP }).catch(() => {});
    }
  }

  // An expression in the document of a frame of another site.
  async function evaluateIn(sessionId, expression) {
    const result = await cdpIn(sessionId, "Runtime.evaluate", { expression, awaitPromise: false, returnByValue: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text ?? "evaluation failed");
    return result.result?.value;
  }

  // The box of an element in the page's viewport, in CSS pixels, wherever its frame is.
  async function nodeRect(ref) {
    const { quads } = await nodeCdp(ref, "DOM.getContentQuads");
    if (!quads?.length) return null;
    const [dx, dy] = await frameOrigin(sessionOf(ref));
    const xs = quads.flatMap(q => [q[0], q[2], q[4], q[6]]);
    const ys = quads.flatMap(q => [q[1], q[3], q[5], q[7]]);
    return { x: Math.min(...xs) + dx, y: Math.min(...ys) + dy, width: Math.max(...xs) - Math.min(...xs), height: Math.max(...ys) - Math.min(...ys) };
  }

  async function viewport() {
    const metrics = await cdp("Page.getLayoutMetrics");
    return metrics.cssVisualViewport ?? metrics.visualViewport;
  }

  // ---- targets: index, [x, y] screenshot coordinates, or a locator ----

  function backendForIndex(index) {
    if (!Number.isInteger(index)) throw new Error(`Expected an element index (integer), a locator, or [x, y]; got ${JSON.stringify(index)}`);
    const backend = registry.backendFor(index);
    if (backend === undefined) throw new Error(`Unknown element index ${index} for tab ${id}. Use an index from this tab's latest getAXState(); indices reset when the page navigates.`);
    return backend;
  }

  async function backendFor(target) {
    if (isLocator(target)) return target[LOCATOR].one();
    return backendForIndex(target);
  }

  function toCss([x, y]) {
    if (typeof x !== "number" || typeof y !== "number") throw new Error("Coordinates must be [x, y] numbers in the latest screenshot's pixel space");
    return [state.shotOrigin[0] + x / state.shotRatio, state.shotOrigin[1] + y / state.shotRatio];
  }

  async function nodePoint(ref, { scroll = true } = {}) {
    if (scroll) await nodeCdp(ref, "DOM.scrollIntoViewIfNeeded").catch(() => {});
    let quads;
    try {
      ({ quads } = await nodeCdp(ref, "DOM.getContentQuads"));
    } catch (error) {
      // An element without layout (display: contents, display: none) has no quads to compute.
      if (!/content quads/i.test(error.message)) throw nodeError(error);
    }
    if (!quads?.length) throw Object.assign(new Error("The element has no visible box (hidden, collapsed, or zero size). Observe again or use another element."), { code: "NO_BOX" });
    const [vv, [dx, dy]] = await Promise.all([viewport(), frameOrigin(sessionOf(ref))]);
    const centers = quads.map(q => [(q[0] + q[2] + q[4] + q[6]) / 4 + dx, (q[1] + q[3] + q[5] + q[7]) / 4 + dy]);
    const inside = centers.find(([x, y]) => x >= 0 && y >= 0 && x <= vv.clientWidth && y <= vv.clientHeight) ?? centers[0];
    return [Math.min(Math.max(inside[0], 1), vv.clientWidth - 1), Math.min(Math.max(inside[1], 1), vv.clientHeight - 1)];
  }

  async function pointFor(target, options) {
    if (Array.isArray(target)) return toCss(target);
    return nodePoint(await backendFor(target), options);
  }

  /** A target that refers to a DOM node already resolved to its backend id. */
  function nodeTarget(backendNodeId) {
    return { [LOCATOR]: { one: async () => backendNodeId } };
  }

  // Resolve a target to a viewport point and, when known, its DOM node. An element
  // without a box (an <option> of a closed select, content of a closed <details>, a
  // display: none element) is `boxless`: no pointer can reach it, only DOM events.
  async function locate(target, { scroll = true } = {}) {
    if (Array.isArray(target)) return { point: toCss(target), backend: null };
    const backend = await backendFor(target);
    try {
      return { point: await nodePoint(backend, { scroll }), backend };
    } catch (error) {
      if (error.code !== "NO_BOX") throw error;
      return { point: [0, 0], backend, boxless: true };
    }
  }

  async function backendAtPoint([x, y]) {
    const hit = await cdp("DOM.getNodeForLocation", { x: Math.round(x), y: Math.round(y), ignorePointerEventsNone: true });
    if (!hit?.backendNodeId) throw new Error(`No element at (${Math.round(x)}, ${Math.round(y)})`);
    return hit.backendNodeId;
  }

  // Agent tabs are background tabs. A hidden tab renders no frames, so Chrome does not
  // deliver CDP mouse input to it; keyboard input, text insertion, and screenshots still work.
  async function isHidden() {
    if (state.dialog) return false;
    const visibility = await evaluateValue("document.visibilityState", { awaitPromise: false }).catch(() => "visible");
    return visibility === "hidden";
  }

  async function clickTarget(target, options = {}) {
    guardDialog();
    const button = BUTTONS[options.mouseButton ?? "left"];
    if (!button) throw new Error(`mouseButton must be left, right, or middle; got ${JSON.stringify(options.mouseButton)}`);
    const { point, backend, boxless } = await locate(target);
    if (!boxless && !(await isHidden())) return clickAt(point, options);
    if (boxless && button === "left" && await callOn(backend, scripts.CHOOSE_OPTION)) return acted();
    const node = backend ?? await backendAtPoint(point);
    await untilDialog(callOn(node, scripts.DOM_POINTER, ["click", point[0], point[1], button, options.clickCount ?? 1, modifierMask(options.key)]));
    acted();
  }

  async function hoverTarget(target) {
    guardDialog();
    const { point, backend, boxless } = await locate(target);
    if (boxless || await isHidden()) await callOn(backend ?? await backendAtPoint(point), scripts.DOM_POINTER, ["hover", point[0], point[1], "left", 0, 0]);
    else await mouse("mouseMoved", point[0], point[1]);
    acted();
  }

  // ---- low-level input ----

  // A modal JavaScript dialog blocks the renderer, so an input event that opens one
  // gets no reply until the dialog closes. Return as soon as the dialog is reported.
  async function untilDialog(promise) {
    promise.catch(() => {}); // abandoned when a dialog opens; otherwise awaited below
    for (;;) {
      const outcome = await Promise.race([promise.then(() => "done"), sleep(50).then(() => "tick")]);
      if (outcome === "done" || state.dialog) return;
    }
  }

  async function mouse(type, x, y, extra = {}) {
    await untilDialog(cdp("Input.dispatchMouseEvent", { type, x, y, ...extra }));
  }

  async function clickAt([x, y], { mouseButton = "left", clickCount = 1, key, durationMs = 0 } = {}) {
    guardDialog();
    const button = BUTTONS[mouseButton];
    if (!button) throw new Error(`mouseButton must be left, right, or middle; got ${JSON.stringify(mouseButton)}`);
    const modifiers = modifierMask(key);
    await browserCall("moveMouse", { tabId: id, x, y, waitForArrival: false }).catch(() => {});
    // Chrome answers a move with the next frame, which can take half a second in a covered
    // window. The press that follows is handled after the move either way.
    void cdp("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, modifiers }).catch(() => {});
    for (let count = 1; count <= clickCount; count++) {
      await mouse("mousePressed", x, y, { button, buttons: BUTTON_BITS[button], clickCount: count, modifiers });
      if (durationMs > 0) await sleep(durationMs);
      await mouse("mouseReleased", x, y, { button, buttons: 0, clickCount: count, modifiers });
    }
    acted();
  }

  async function pressChord(chord, durationMs = 0) {
    const { down, up } = parseChord(chord);
    await untilDialog(cdp("Input.dispatchKeyEvent", down));
    if (durationMs > 0) await sleep(durationMs);
    if (!state.dialog) await untilDialog(cdp("Input.dispatchKeyEvent", up));
  }

  // Where the focus is: the page's own session, or that of the frame of another site.
  async function focusedSession() {
    if (!state.sessions.size) return undefined;
    const { result } = await cdp("Runtime.evaluate", { expression: scripts.FOCUSED_ELEMENT, objectGroup: GROUP });
    if (!result?.objectId) return undefined;
    const { node } = await cdp("DOM.describeNode", { objectId: result.objectId });
    return sessionHeldBy(node.backendNodeId);
  }

  async function focusTarget(target) {
    if (target === null || target === undefined) return;
    if (Array.isArray(target)) return clickTarget(target);
    const backend = await backendFor(target);
    try {
      await nodeCdp(backend, "DOM.focus");
    } catch {
      await clickTarget(nodeTarget(backend));
    }
  }

  // The key for "\n" in typed text. Plain Return sends the message in a chat composer,
  // so in a multi-line editor (textarea, contenteditable) a newline is shift+Return.
  // In a single-line field it is Return, which submits.
  async function newlineChord(text, newline) {
    if (!String(text).includes("\n")) return null;
    if (newline === "enter") return "Return";
    if (newline === "shift+enter") return "shift+Return";
    if (newline !== undefined) throw new Error(`newline must be "enter" or "shift+enter"; got ${JSON.stringify(newline)}`);
    const multiline = await evaluateIn(await focusedSession().catch(() => undefined), scripts.FOCUS_IS_MULTILINE).catch(() => false);
    return multiline ? "shift+Return" : "Return";
  }

  async function insertText(text, newline) {
    const chord = await newlineChord(text, newline);
    const lines = String(text).split("\n");
    for (let i = 0; i < lines.length; i++) {
      if (i > 0) await pressChord(chord);
      if (lines[i]) await cdp("Input.insertText", { text: lines[i] });
    }
  }

  async function typePerKey(text, delayMs, newline) {
    const chord = await newlineChord(text, newline);
    for (const char of String(text)) {
      if (char === "\n") await pressChord(chord);
      else if (char === "\t") await pressChord("Tab");
      else {
        await cdp("Input.dispatchKeyEvent", { type: "keyDown", key: char, text: char, unmodifiedText: char });
        await cdp("Input.dispatchKeyEvent", { type: "keyUp", key: char });
      }
      if (delayMs) await sleep(delayMs);
    }
  }

  async function uploadToNode(backendNodeId, paths) {
    const files = (Array.isArray(paths) ? paths : [paths]).map(String);
    const info = await callOn(backendNodeId, scripts.ELEMENT_INFO);
    const notAllowed = error => /not allowed/i.test(error?.message ?? "")
      ? new Error("File upload is blocked by Chrome: open chrome://extensions, click Details under \"Open Browser Use\", and turn on \"Allow access to file URLs\". Then retry.")
      : error;
    if (info?.isFileInput) {
      try {
        await nodeCdp(backendNodeId, "DOM.setFileInputFiles", { files });
        acted();
        return;
      } catch (error) {
        // The chooser flow below needs the same permission, so stop here with the fix.
        if (/not allowed/i.test(error.message)) throw notAllowed(error);
      }
    }
    const chooser = browserCall("waitForFileChooser", { tabId: id, timeoutMs: 10_000 }, 15_000);
    await clickTarget(nodeTarget(backendNodeId));
    const opened = await chooser;
    const fileChooserId = opened?.fileChooserId ?? opened?.id;
    if (!fileChooserId) throw new Error(`No file chooser opened after clicking the element (${JSON.stringify(opened)})`);
    await browserCall("setFileChooserFiles", { fileChooserId, files }).catch(error => { throw notAllowed(error); });
    acted();
  }

  async function waitForLoad(waitUntil = "domcontentloaded", timeoutMs = 30_000) {
    const started = Date.now();
    const deadline = started + timeoutMs;
    while (Date.now() < deadline) {
      if (state.dialog) return "dialog";
      if (!state.navigating || Date.now() - started > 500) {
        const readyState = await evaluateValue("document.readyState", { awaitPromise: false }).catch(() => null);
        if (readyState === "complete" || (waitUntil === "domcontentloaded" && readyState === "interactive")) {
          if (!state.navigating || Date.now() - started > 1_500) { state.navigating = false; return "loaded"; }
        }
      }
      await sleep(100);
    }
    return "timeout";
  }

  // ---- observation ----

  async function header() {
    let title = "";
    let url = state.url;
    let visibility = "visible";
    let dialogs = [];
    if (!state.dialog) {
      const info = await evaluateValue(`[document.title, location.href, document.visibilityState, (window.__claudeCuaDialogs?.log ?? []).filter(d => d.time > ${state.dialogsSeen})]`, { awaitPromise: false }).catch(() => null);
      if (info) [title, url, visibility, dialogs] = info;
    }
    state.shownUrl = url;
    const lines = [`Tab ${id} ${JSON.stringify(title)} ${url}${visibility === "hidden" ? " (background tab)" : ""}${profile ? ` [profile: ${profile}]` : ""}`];
    for (const dialog of dialogs) {
      state.dialogsSeen = Math.max(state.dialogsSeen, dialog.time);
      lines.push(`Dialog: ${dialog.type} ${JSON.stringify(dialog.message)} → ${dialog.accepted ? "accepted" : "dismissed"}${dialog.accepted || dialog.type === "alert" ? "" : " (to accept, call tab.handleNextDialog({ accept: true }) and repeat the action)"}`);
    }
    if (state.dialog) lines.push(`⚠ JavaScript ${state.dialog.type} dialog is open: ${JSON.stringify(state.dialog.message)}. Use tab.acceptDialog() or tab.dismissDialog().`);
    return lines.join("\n");
  }

  async function axState(options = {}) {
    await ready();
    await settle();
    const scoped = options.root !== undefined && options.root !== null;
    const narrowed = scoped || Boolean(options.viewport) || Boolean(options.interactive);
    const root = scoped ? await backendFor(options.root) : undefined;
    const [nodes, view] = await Promise.all([axNodes(), options.viewport || options.interactive ? layout() : null]);
    const tree = renderAXTree(nodes, registry, {
      maxNodes: options.maxNodes, maxChars: options.maxChars ?? MAX_STATE_CHARS, textLimit: options.textLimit, root,
      interactive: Boolean(options.interactive), position: options.viewport ? view.position : undefined, clickable: view?.clickable,
      secrets: Boolean(options.secrets),
    });
    if (!tree.found) throw new Error("That element is not in the accessibility tree (it is hidden, or it was removed). Use a visible ancestor, or getText().");
    const lines = [await header()];
    if (scoped) lines.push(`(only the subtree of ${await callOn(root, scripts.DESCRIBE).catch(() => "that element")})`);
    if (options.interactive) lines.push("(only elements you can operate, under their headings and landmarks; text is left out)");
    if (tree.text) lines.push(tree.text);
    else if (narrowed) lines.push("(nothing to show in this view)");
    if (options.viewport) lines.push(`(only the viewport; not shown: ${tree.above} above, ${tree.below} below. Scroll, or search the whole page with tab.find(text).)`);
    if (tree.truncated) lines.push(`… ${tree.truncated} more lines not shown. Narrow the view with getAXState({ viewport: true }), { interactive: true } or { root: locator }, search with tab.find(text), or raise { maxChars, maxNodes }.`);
    const full = lines.join("\n");
    if (options.emit === false) return full;
    onObserve?.(state.shownUrl);
    // A narrowed view is shown whole and is not the base of a later diff. A diff is
    // relative to the last full state the model was shown, so a state read with
    // emit: false does not become that base either.
    if (narrowed) {
      io.write(full, "cua.state");
      return full;
    }
    const diff = state.lastTree !== null && !options.disableDiffing ? renderTreeDiff(state.lastTree, full) : null;
    state.lastTree = full;
    io.write(diff ?? full, "cua.state");
    return full;
  }

  async function find(query, options = {}) {
    await ready();
    await settle();
    if (query === undefined && !options.role) throw new Error("tab.find expects text or a RegExp, for example tab.find(\"save\") or tab.find(/total/i, { role: \"row\" })");
    const scoped = options.root !== undefined && options.root !== null;
    const { total, matches } = searchAXTree(await axNodes(), registry, query, {
      roles: options.role ? new Set(ROLE_ALIASES[options.role] ?? [options.role]) : undefined, limit: options.limit ?? 25, root: scoped ? await backendFor(options.root) : undefined, secrets: Boolean(options.secrets),
    });
    if (options.emit !== false) {
      const what = `${query === undefined ? "" : showMatcher(query)}${options.role ? `${query === undefined ? "" : " "}{ role: ${JSON.stringify(options.role)} }` : ""}`;
      onObserve?.(state.url);
      io.write(total === 0
        ? `No element matches ${what} in tab ${id}. The tree holds the main frame only; try another word, tab.getText(), or a screenshot.`
        : [`${total} ${total === 1 ? "match" : "matches"} for ${what} in tab ${id}${total > matches.length ? ` (first ${matches.length} shown; narrow the text or pass { role } or { limit })` : ""}:`,
          ...matches.map(match => `${match.index === null ? "" : `[${match.index}] `}${match.line}${match.path.length ? `   (in ${match.path.join(" > ")})` : ""}`)].join("\n"), "cua.state");
    }
    return matches;
  }

  // (target?, options?) of the read methods: the target is an element index or a locator.
  function targetAndOptions(args) {
    const [first, second] = args;
    if (first === undefined || first === null) return [null, second ?? {}];
    if (isLocator(first) || Number.isInteger(first)) return [first, second ?? {}];
    if (typeof first === "object" && !Array.isArray(first)) return [null, first];
    throw new Error(`Expected an element index, a locator, or options; got ${JSON.stringify(first)}`);
  }

  // Run a page function on an element, or on the page when there is no target.
  async function inPage(target, functionDeclaration, args) {
    const expression = `(${functionDeclaration}).apply(null, ${JSON.stringify(args)})`;
    if (target === null) return evaluateValue(expression, { awaitPromise: false });
    const ref = await backendFor(target);
    // The <iframe> element of a frame of another site stands for that frame's document.
    const held = await sessionHeldBy(ref);
    return held ? evaluateIn(held, expression) : callOn(ref, functionDeclaration, args);
  }

  // Text of the whole page: the page's own text (with its same-origin frames), with the
  // text of each frame of another site put where the page text marks that frame. A
  // frame the page text does not mark is hidden, and stays out.
  async function pageText(format, offset, maxChars, withLinks) {
    const sessions = state.sessions.size ? await frameSessions() : [];
    if (!sessions.length) return evaluateValue(`(${scripts.READ_TEXT}).apply(null, ${JSON.stringify([format, offset, maxChars, withLinks])})`, { awaitPromise: false });
    const whole = `(${scripts.READ_TEXT}).apply(null, ${JSON.stringify([format, 0, 2_000_000, withLinks])})`;
    const [main, ...frames] = await Promise.all([
      evaluateValue(whole, { awaitPromise: false }),
      ...sessions.map(async entry => {
        const [mark, content] = await Promise.all([callOn(entry.owner, scripts.FRAME_MARK), evaluateIn(entry.sessionId, whole)]);
        return { mark, text: content.text };
      }).map(promise => promise.catch(() => null)),
    ]);
    let text = main.text;
    for (const frame of frames) {
      const at = frame?.text ? text.indexOf(frame.mark) : -1;
      if (at >= 0) text = `${text.slice(0, at + frame.mark.length)}\n${frame.text}\n[end of frame]${text.slice(at + frame.mark.length)}`;
    }
    return { text: text.slice(offset, offset + maxChars), total: text.length };
  }

  async function readText(format, args) {
    await ready();
    await settle();
    const [target, options] = targetAndOptions(args);
    const offset = Math.max(0, Number(options.offset) || 0);
    const readArgs = [format, offset, options.maxChars ?? MAX_TEXT_CHARS, options.links !== false];
    const read = target === null ? await pageText(...readArgs) : await inPage(target, scripts.READ_TEXT, readArgs);
    const [text, total] = [options.secrets ? read.text : maskSecrets(read.text), read.total];
    const end = offset + read.text.length;
    if (options.emit !== false) {
      onObserve?.(state.url);
      io.write(end < total ? `${text}\n… ${total - end} more characters (${total} in all). Continue with { offset: ${end} }, or pass a locator to read one part.` : text || "(no text)", "cua.text");
    }
    return text;
  }

  async function readTable(args) {
    await ready();
    await settle();
    const [target, options] = targetAndOptions(args);
    const table = await inPage(target, scripts.READ_TABLE, [options.maxRows ?? 100]);
    if (!options.secrets) { table.headers = table.headers.map(maskSecrets); table.rows = table.rows.map(row => row.map(maskSecrets)); }
    if (options.emit !== false) {
      const columns = Math.max(table.headers.length, ...table.rows.map(row => row.length));
      onObserve?.(state.url);
      io.write([
        `Table${table.caption ? ` ${JSON.stringify(table.caption)}` : ""}: ${table.totalRows} rows × ${columns} columns${table.tables > 1 ? ` (the largest of ${table.tables} tables here; pass a locator for another)` : ""}`,
        ...(table.headers.length ? [table.headers.join(" | ")] : []),
        ...table.rows.map(row => row.join(" | ")),
        ...(table.totalRows > table.rows.length ? [`… ${table.totalRows - table.rows.length} more rows. Pass { maxRows }.`] : []),
      ].join("\n"), "cua.text");
    }
    return { headers: table.headers, rows: table.rows, totalRows: table.totalRows };
  }

  async function screenshot(options = {}) {
    await ready();
    await settle();
    const cropped = options.target !== undefined && options.target !== null;
    const backend = cropped ? await backendFor(options.target) : null;
    if (cropped) await nodeCdp(backend, "DOM.scrollIntoViewIfNeeded").catch(() => {});
    const metrics = await cdp("Page.getLayoutMetrics");
    const vv = metrics.cssVisualViewport ?? metrics.visualViewport;
    const fullPage = Boolean(options.fullPage) && !cropped;
    // The captured rectangle, in CSS pixels of the document.
    let area = { x: vv.pageX, y: vv.pageY, width: vv.clientWidth, height: vv.clientHeight };
    if (fullPage) area = { x: 0, y: 0, width: metrics.cssContentSize.width, height: Math.min(metrics.cssContentSize.height, 12_000) };
    if (cropped) {
      // Quads are in the page's viewport also for an element inside a frame.
      const box = await nodeRect(backend).catch(() => null) ?? (await callOn(backend, scripts.ELEMENT_INFO)).box;
      if (!(box.width > 0 && box.height > 0)) throw new Error("The element has no visible box to capture (hidden, collapsed, or zero size).");
      const padding = options.padding ?? 8;
      const x = Math.max(0, vv.pageX + box.x - padding);
      const y = Math.max(0, vv.pageY + box.y - padding);
      area = { x, y, width: Math.min(box.width + 2 * padding, metrics.cssContentSize.width - x), height: Math.min(box.height + 2 * padding, 12_000) };
    }
    const maxEdge = options.maxEdge ?? MAX_SHOT_EDGE;
    const target = Math.min(1, maxEdge / (fullPage ? area.width : Math.max(area.width, area.height)));
    state.dpr ??= (await evaluateValue("devicePixelRatio", { awaitPromise: false }).catch(() => 1)) || 1;
    const format = options.format === "png" ? "png" : "jpeg";
    const shot = await cdp("Page.captureScreenshot", {
      format,
      ...(format === "jpeg" ? { quality: options.quality ?? 75 } : {}),
      clip: { ...area, scale: target / state.dpr },
      captureBeyondViewport: fullPage || cropped,
    }, 30_000);
    const bytes = Buffer.from(shot.data, "base64");
    const size = imageSize(bytes);
    // Click coordinates are pixels of the latest screenshot, whatever part of the page it shows.
    if (size) {
      state.shotRatio = size.width / area.width;
      state.shotOrigin = [area.x - vv.pageX, area.y - vv.pageY];
    }
    if (options.path) writeFileSync(String(options.path), bytes);
    if (options.emit !== false) await io.emitImage({ bytes, mimeType: `image/${format}` });
    return bytes;
  }

  // ---- locators ----

  async function arrayToBackends(objectId, sessionId, limit = 500) {
    const { result } = await cdpIn(sessionId, "Runtime.getProperties", { objectId, ownProperties: true });
    const items = result.filter(property => /^\d+$/.test(property.name) && property.value?.objectId).slice(0, limit);
    const ids = [];
    // One lookup per element; they do not depend on each other, so they go out together.
    for (let i = 0; i < items.length; i += 50) {
      ids.push(...await Promise.all(items.slice(i, i + 50).map(async property => refIn(sessionId, (await cdpIn(sessionId, "DOM.describeNode", { objectId: property.value.objectId })).node.backendNodeId))));
    }
    return ids;
  }

  // Run a query function on one document or element; the result is element references.
  async function queryIn(sessionId, scope, functionDeclaration, args) {
    try {
      const objectId = scope === null
        ? (await cdpIn(sessionId, "Runtime.evaluate", { expression: "document", objectGroup: GROUP })).result.objectId
        : (await nodeCdp(scope, "DOM.resolveNode", { objectGroup: GROUP })).object.objectId;
      const result = await cdpIn(sessionId, "Runtime.callFunctionOn", { functionDeclaration, objectId, arguments: args.map(value => ({ value })), returnByValue: false, objectGroup: GROUP });
      if (result.exceptionDetails) throw new Error((result.exceptionDetails.exception?.description ?? result.exceptionDetails.text ?? "locator query failed").split("\n")[0]);
      return result.result?.objectId ? await arrayToBackends(result.result.objectId, sessionId) : [];
    } finally {
      void cdpIn(sessionId, "Runtime.releaseObjectGroup", { objectGroup: GROUP }).catch(() => {});
    }
  }

  // The page's own query functions reach shadow roots and same-origin frames. Frames of
  // another site are asked one by one: all of them for a query on the whole page, and
  // the one inside the scope when the scope is its <iframe> element.
  async function queryInPage(scope, functionDeclaration, args) {
    guardDialog();
    if (scope !== null) {
      const held = await sessionHeldBy(scope);
      return held ? queryIn(held, null, functionDeclaration, args) : queryIn(sessionOf(scope), scope, functionDeclaration, args);
    }
    const sessions = state.sessions.size ? await frameSessions() : [];
    const found = await Promise.all([
      queryIn(undefined, null, functionDeclaration, args),
      ...sessions.map(entry => queryIn(entry.sessionId, null, functionDeclaration, args).catch(() => [])),
    ]);
    return found.flat();
  }

  function nameMatches(name, wanted, exact) {
    if (wanted === undefined) return true;
    const text = String(name ?? "").replace(/\s+/g, " ").trim();
    if (isRegExp(wanted)) return new RegExp(wanted.source, wanted.flags).test(text);
    return exact ? text === String(wanted) : text.toLowerCase().includes(String(wanted).toLowerCase());
  }

  // Role queries filter the full accessibility tree. (Accessibility.queryAXTree waits
  // for a rendered frame, which a background tab never produces.)
  async function queryRole(scope, step) {
    const roles = new Set(ROLE_ALIASES[step.role] ?? [step.role]);
    const nodes = await axNodes();
    const byId = new Map(nodes.map(node => [node.nodeId, node]));
    const matches = nodes.filter(node => {
      if (node.ignored || !node.backendDOMNodeId || !roles.has(node.role?.value)) return false;
      if (!nameMatches(node.name?.value, step.name, step.exact)) return false;
      const props = Object.fromEntries((node.properties ?? []).map(p => [p.name, p.value?.value]));
      if (step.checked !== undefined && (props.checked === "true" || props.checked === true) !== step.checked) return false;
      if (step.level !== undefined && props.level !== step.level) return false;
      if (step.expanded !== undefined && Boolean(props.expanded) !== step.expanded) return false;
      if (step.disabled !== undefined && Boolean(props.disabled) !== step.disabled) return false;
      return true;
    });
    if (scope === null) return matches.map(node => node.backendDOMNodeId);
    const scopeNode = nodes.find(node => node.backendDOMNodeId === scope);
    if (scopeNode) {
      const inside = node => { for (let cur = byId.get(node.parentId); cur; cur = byId.get(cur.parentId)) if (cur === scopeNode) return true; return false; };
      return matches.filter(inside).map(node => node.backendDOMNodeId);
    }
    // The scope element is not in the accessibility tree: test DOM containment instead.
    const kept = [];
    for (const node of matches) {
      if (sessionOf(node.backendDOMNodeId) !== sessionOf(scope)) continue;
      const { object } = await nodeCdp(node.backendDOMNodeId, "DOM.resolveNode", { objectGroup: GROUP });
      if (await callOn(scope, "function (other) { return this.contains(other); }", [], { returnByValue: true, objectArgs: [object.objectId] })) kept.push(node.backendDOMNodeId);
    }
    return kept;
  }

  async function runStep(step, scope) {
    if (step.kind === "role") return queryRole(scope, step);
    const query = PAGE_QUERIES[step.kind]?.(step);
    if (!query) throw new Error(`unknown locator step ${step.kind}`);
    return queryInPage(scope, ...query);
  }

  const PAGE_QUERIES = {
    css: step => [scripts.QUERY_CSS, [step.css]],
    text: step => [scripts.FIND_TEXT, [...matcherArgs(step.text, step.exact), false]],
    label: step => [scripts.FIND_LABEL, matcherArgs(step.text, step.exact)],
    placeholder: step => [scripts.QUERY_ATTRIBUTE, ["placeholder", ...matcherArgs(step.text, step.exact)]],
    testId: step => [scripts.QUERY_ATTRIBUTE, ["data-testid", String(step.id), "exact", ""]],
  };

  // The number of matches. When the last step is a query the page can run, the page
  // counts them itself: no element is sent back, and there is no cap.
  async function countAll(steps) {
    const last = steps.at(-1);
    const query = last && PAGE_QUERIES[last.kind]?.(last);
    if (!query) return (await resolveAll(steps)).length;
    await ready();
    guardDialog();
    const [functionDeclaration, args] = [scripts.countOf(query[0]), query[1]];
    if (steps.length === 1) {
      const expression = `(${functionDeclaration}).apply(document, ${JSON.stringify(args)})`;
      const sessions = state.sessions.size ? await frameSessions() : [];
      const counts = await Promise.all([evaluateValue(expression, { awaitPromise: false }), ...sessions.map(entry => evaluateIn(entry.sessionId, expression).catch(() => 0))]);
      return counts.reduce((sum, count) => sum + (Number(count) || 0), 0);
    }
    let total = 0;
    for (const scope of await resolveAll(steps.slice(0, -1))) total += await callOn(scope, functionDeclaration, args);
    return total;
  }

  async function resolveAll(steps) {
    await ready();
    let current = [null];
    for (const step of steps) {
      if (step.kind === "nth") {
        const list = current.filter(item => item !== null);
        const picked = step.index < 0 ? list[list.length + step.index] : list[step.index];
        current = picked === undefined ? [] : [picked];
        continue;
      }
      if (step.kind === "filter") {
        const kept = [];
        for (const backend of current) {
          if (backend === null) continue;
          let keep = true;
          if (step.hasText !== undefined) keep &&= await callOn(backend, scripts.FILTER_TEXT, [...matcherArgs(step.hasText), true]);
          if (keep && step.hasNotText !== undefined) keep &&= await callOn(backend, scripts.FILTER_TEXT, [...matcherArgs(step.hasNotText), false]);
          if (keep) kept.push(backend);
        }
        current = kept;
        continue;
      }
      const next = [];
      for (const scope of current) next.push(...await runStep(step, scope));
      current = [...new Set(next)];
    }
    return current.filter(item => item !== null);
  }

  async function describeNodes(backends) {
    return Promise.all(backends.map(backend => callOn(backend, scripts.DESCRIBE).catch(() => "<detached>")));
  }

  // `use`: what the element is for (see settle).
  async function resolveOne(steps, options = {}, use = "read") {
    const { visible = true } = options;
    const timeoutMs = timeoutOf(options, DEFAULT_LOCATOR_TIMEOUT_MS);
    const deadline = Date.now() + timeoutMs;
    let found = [];
    for (let delay = 50; ; delay = Math.min(delay * 2, 400)) {
      if (use !== "act" || delay > 50 || !(await onlyFilled())) await settle(use);
      found = await resolveAll(steps);
      if (found.length > 1) {
        const described = await describeNodes(found.slice(0, 5));
        throw new Error(`${describeSteps(steps)} matched ${found.length} elements: ${described.join(", ")}${found.length > 5 ? ", …" : ""}. Narrow it with a name, .filter({ hasText }), .first(), or .nth(i).`);
      }
      if (found.length === 1 && (!visible || (await callOn(found[0], scripts.ELEMENT_INFO)).visible)) return found[0];
      if (Date.now() >= deadline) break;
      await sleep(delay);
    }
    throw new Error(`${describeSteps(steps)} ${found.length ? "matched an element that is not visible" : "matched no elements"} within ${timeoutMs} ms.`);
  }

  function makeLocator(steps) {
    const add = step => makeLocator([...steps, step]);
    const one = options => resolveOne(steps, options, "act");
    const read = options => resolveOne(steps, options, "read");
    const info = async options => callOn(await read({ ...options, visible: false }), scripts.ELEMENT_INFO);
    // Set a text field. The page has reacted when the call returns (see onlyFilled).
    const setText = async (value, options) => {
      const ref = await one(options);
      const filledAt = Date.now();
      await callOn(ref, scripts.SET_VALUE, [String(value)]);
      acted({ filledAt });
    };
    const locator = {
      [LOCATOR]: { steps, one },
      locator: css => add({ kind: "css", css: String(css) }),
      getByRole: (role, options = {}) => add({ kind: "role", role: String(role), ...options }),
      getByText: (text, options = {}) => add({ kind: "text", text, exact: Boolean(options.exact) }),
      getByLabel: (text, options = {}) => add({ kind: "label", text, exact: Boolean(options.exact) }),
      getByPlaceholder: (text, options = {}) => add({ kind: "placeholder", text, exact: Boolean(options.exact) }),
      getByTestId: testId => add({ kind: "testId", id: testId }),
      filter: ({ hasText, hasNotText } = {}) => add({ kind: "filter", hasText, hasNotText }),
      nth: index => add({ kind: "nth", index }),
      first: () => add({ kind: "nth", index: 0 }),
      last: () => add({ kind: "nth", index: -1 }),

      async count() { return countAll(steps); },
      async all() { return (await resolveAll(steps)).map((_, index) => add({ kind: "nth", index })); },
      async describe() { return describeNodes(await resolveAll(steps)); },
      async index(options) { return registry.indexFor(await one(options)); },
      async innerText(options) { return (await info(options)).text; },
      async textContent(options) { return callOn(await read({ ...options, visible: false }), "function () { return this.textContent; }"); },
      async inputValue(options) { return (await info(options)).value; },
      async getAttribute(name, options) { return callOn(await read({ ...options, visible: false }), "function (name) { return this.getAttribute(name); }", [name]); },
      async isVisible() { const found = await resolveAll(steps); return found.length > 0 && (await callOn(found[0], scripts.ELEMENT_INFO)).visible; },
      async isEnabled(options) { return (await info(options)).enabled; },
      async isChecked(options) { return Boolean((await info(options)).checked); },
      // In the page's viewport, also for an element inside a frame.
      async boundingBox(options) { const ref = await read({ ...options, visible: false }); return await nodeRect(ref).catch(() => null) ?? (await callOn(ref, scripts.ELEMENT_INFO)).box; },
      async evaluate(fn, arg, options) { return callOn(await read({ ...options, visible: false }), `function (arg) { return (${fn.toString()})(this, arg); }`, [arg]); },
      getAXState: (options = {}) => axState({ ...options, root: locator }),
      getText: (options = {}) => readText("text", [locator, options]),
      getMarkdown: (options = {}) => readText("markdown", [locator, options]),
      getTable: (options = {}) => readTable([locator, options]),
      getScreenshot: (options = {}) => screenshot({ ...options, target: locator }),
      find: (query, options = {}) => find(query, { ...options, root: locator }),

      async click(options = {}) { await clickTarget(nodeTarget(await one(options)), options); },
      async dblclick(options = {}) { await clickTarget(nodeTarget(await one(options)), { ...options, clickCount: 2 }); },
      async hover(options = {}) { await hoverTarget(nodeTarget(await one(options))); },
      async focus(options) { await nodeCdp(await one(options), "DOM.focus"); acted(); },
      async scrollIntoView(options) { await nodeCdp(await one({ ...options, visible: false }), "DOM.scrollIntoViewIfNeeded"); acted(); },
      fill: setText,
      async selectOption(value, options) { const result = await callOn(await one(options), scripts.SET_VALUE, [String(value)]); acted(); return result; },
      async check(options) { await callOn(await one(options), scripts.SET_VALUE, ["true"]); acted(); },
      async uncheck(options) { await callOn(await one(options), scripts.SET_VALUE, ["false"]); acted(); },
      async setChecked(checked, options) { await callOn(await one(options), scripts.SET_VALUE, [checked ? "true" : "false"]); acted(); },
      async press(key, options) { await focusTarget(locator); await pressChord(key, options?.durationMs); acted(); },
      async pressSequentially(text, options = {}) { await focusTarget(locator); await typePerKey(text, options.delayMs ?? 0, options.newline); acted(); },
      async type(text, options = {}) { await focusTarget(locator); await insertText(text, options.newline); acted(); },
      async setInputFiles(paths, options) { await uploadToNode(await one({ ...options, visible: false }), paths); },
      async waitFor(options = {}) {
        const wanted = options.state ?? "visible";
        if (!["visible", "hidden", "attached", "detached"].includes(wanted)) throw new Error(`waitFor state must be "visible", "hidden", "attached", or "detached"; got ${JSON.stringify(wanted)}`);
        await poll(async () => {
          await settle();
          const found = await resolveAll(steps);
          const visible = found.length > 0 && (await callOn(found[0], scripts.ELEMENT_INFO).catch(() => ({ visible: false }))).visible;
          return wanted === "attached" ? found.length > 0 : wanted === "detached" ? found.length === 0 : wanted === "hidden" ? !visible : visible;
        }, { timeoutMs: timeoutOf(options, 10_000), intervalMs: 150, what: `${describeSteps(steps)} did not become ${wanted}` });
      },
      toString: () => describeSteps(steps),
    };
    return withHints(Object.freeze(locator), "locator", LOCATOR_HINTS, "browser");
  }

  // ---- public object ----

  const root = makeLocator([]);
  const tab = {
    get id() { return id; },
    get browserId() { return "chrome"; },
    get dialog() { return state.dialog ? { ...state.dialog } : null; },

    getAXState: (options = {}) => axState(options),
    getScreenshot: (options = {}) => screenshot(options),
    find: (query, options = {}) => find(query, options),
    getText: (...args) => readText("text", args),
    getMarkdown: (...args) => readText("markdown", args),
    getTable: (...args) => readTable(args),
    async getAXStateAndScreenshot(options = {}) {
      const stateText = await axState(options);
      return { state: stateText, screenshot: await screenshot(options) };
    },
    async url() { await ready(); return state.dialog ? state.url : evaluateValue("location.href", { awaitPromise: false }); },
    async title() { await ready(); return evaluateValue("document.title", { awaitPromise: false }); },

    async click(target, options = {}) { await ready(); await clickTarget(target, options); },
    async hover(target) { await ready(); await hoverTarget(target); },
    async drag(from, to, options = {}) {
      await ready();
      guardDialog();
      if (await isHidden()) throw new Error("drag needs real mouse input, and this tab is in the background. Call await tab.activate() first (it brings the tab to the front), then drag.");
      const [x1, y1] = await pointFor(from);
      const [x2, y2] = await pointFor(to, { scroll: false });
      const steps = options.steps ?? 12;
      await mouse("mouseMoved", x1, y1);
      await mouse("mousePressed", x1, y1, { button: "left", buttons: 1, clickCount: 1 });
      for (let i = 1; i <= steps; i++) await mouse("mouseMoved", x1 + ((x2 - x1) * i) / steps, y1 + ((y2 - y1) * i) / steps, { buttons: 1 });
      await mouse("mouseReleased", x2, y2, { button: "left", buttons: 0, clickCount: 1 });
      acted();
    },
    async scroll(target, direction, pages = 1) {
      await ready();
      guardDialog();
      const dir = DIRECTIONS[direction];
      if (!dir) throw new Error(`scroll direction must be up, down, left, or right; got ${JSON.stringify(direction)}`);
      const vv = await viewport();
      const backend = target === null || target === undefined || Array.isArray(target) ? null : await backendFor(target);
      const point = backend !== null ? await nodePoint(backend, { scroll: false })
        : Array.isArray(target) ? toCss(target) : [vv.clientWidth / 2, vv.clientHeight / 2];
      const amount = typeof pages === "object" && pages?.pixels ? pages.pixels : (Number(pages) || 1) * (dir === "up" || dir === "down" ? vv.clientHeight : vv.clientWidth) * 0.85;
      const deltaY = dir === "down" ? amount : dir === "up" ? -amount : 0;
      const deltaX = dir === "right" ? amount : dir === "left" ? -amount : 0;
      if (await isHidden()) {
        const args = [deltaX, deltaY, point[0], point[1]];
        if (backend !== null) await callOn(backend, scripts.DOM_SCROLL, args);
        else await evaluateValue(`(${scripts.DOM_SCROLL}).apply(null, ${JSON.stringify(args)})`, { awaitPromise: false });
      } else {
        // Wheel scrolling is animated: return once the offsets stop changing (at most ~1 s).
        const position = () => evaluateValue(`(${scripts.SCROLL_POSITION})(${point[0]}, ${point[1]})`, { awaitPromise: false }).catch(() => null);
        const start = await position();
        await mouse("mouseWheel", point[0], point[1], { deltaX, deltaY });
        let last = start;
        for (let i = 0; i < 20; i++) {
          await sleep(50);
          const now = await position();
          if (now !== start && now === last) break;
          last = now;
        }
      }
      acted();
    },
    async typeText(target, text, options = {}) {
      await ready();
      guardDialog();
      await focusTarget(target);
      if (options.perKey) await typePerKey(text, options.delayMs ?? 0, options.newline);
      else await insertText(text, options.newline);
      acted();
    },
    async pressKey(target, key, options = {}) {
      await ready();
      guardDialog();
      await focusTarget(target);
      for (const chord of Array.isArray(key) ? key : [key]) await pressChord(chord, options.durationMs);
      acted();
    },
    async paste(target, text, options = {}) {
      await ready();
      guardDialog();
      const format = options.format ?? "text";
      if (!["text", "md", "html"].includes(format)) throw new Error("paste format must be \"text\", \"md\", or \"html\"");
      await focusTarget(target);
      const html = format === "html" ? String(text) : null;
      // The paste event must be sent in the frame that has the focus.
      const outcome = await evaluateIn(await focusedSession(), `(${scripts.PASTE})(${JSON.stringify(html ? stripTags(html) : String(text))}, ${JSON.stringify(html)})`);
      acted();
      if (outcome === "ignored") throw new Error("Nothing was pasted: the focused element takes no text. Pass the field as the target (an index or a locator), or click into the editor first.");
    },
    async setValue(target, value) {
      await ready();
      const result = await callOn(await backendFor(target), scripts.SET_VALUE, [String(value)]);
      acted();
      return result;
    },
    async selectText(target, text, options = {}) {
      await ready();
      const result = await callOn(await backendFor(target), scripts.SELECT_TEXT, [String(text), options.prefix ?? "", options.suffix ?? "", options.selectionType ?? "text"]);
      acted();
      return result;
    },
    async performSecondaryAction(target, action) {
      await ready();
      const backend = await backendFor(target);
      switch (String(action).toLowerCase().replace(/[\s_-]/g, "")) {
        case "focus": await nodeCdp(backend, "DOM.focus"); break;
        case "blur": await callOn(backend, "function () { this.blur?.(); }"); break;
        case "hover": await hoverTarget(nodeTarget(backend)); break;
        case "scrollintoview": await nodeCdp(backend, "DOM.scrollIntoViewIfNeeded"); break;
        case "rightclick": case "contextmenu": case "showmenu": await clickTarget(nodeTarget(backend), { mouseButton: "right" }); break;
        case "doubleclick": await clickTarget(nodeTarget(backend), { clickCount: 2 }); break;
        case "check": await callOn(backend, scripts.SET_VALUE, ["true"]); break;
        case "uncheck": await callOn(backend, scripts.SET_VALUE, ["false"]); break;
        case "expand": case "collapse": {
          const { nodes } = await nodeCdp(backend, "Accessibility.getPartialAXTree", { fetchRelatives: false });
          const expanded = (nodes?.[0]?.properties ?? []).find(p => p.name === "expanded")?.value?.value;
          if (Boolean(expanded) !== (action.toLowerCase() === "expand")) await clickTarget(nodeTarget(backend));
          break;
        }
        default:
          throw new Error(`Unsupported browser action "${action}". Supported: focus, blur, hover, scrollIntoView, rightClick, doubleClick, check, uncheck, expand, collapse.`);
      }
      acted();
    },
    async uploadFiles(target, paths) { await ready(); await uploadToNode(await backendFor(target), paths); },

    async goto(url, options = {}) {
      await ready();
      guardDialog();
      state.navigating = true;
      state.busySince = Date.now();
      state.busyWaited = false;
      const result = await cdp("Page.navigate", { url: String(url) }, timeoutOf(options, 30_000));
      if (result.errorText) { state.navigating = false; throw new Error(`Navigation to ${url} failed: ${result.errorText}`); }
      if (!result.loaderId) state.navigating = false; // same-document (fragment) navigation
      const status = await waitForLoad(options.waitUntil, timeoutOf(options, 30_000));
      acted();
      return { url: String(url), status };
    },
    async back(options = {}) { return historyStep(-1, options); },
    async forward(options = {}) { return historyStep(1, options); },
    async reload(options = {}) {
      await ready();
      state.navigating = true;
      state.busySince = Date.now();
      state.busyWaited = false;
      await cdp("Page.reload", { ignoreCache: Boolean(options.ignoreCache) });
      const status = await waitForLoad(options.waitUntil, timeoutOf(options, 30_000));
      acted();
      return { status };
    },
    async activate() { await ready(); await cdp("Page.bringToFront"); },
    async close() {
      if (state.closed) return;
      await cdpRaw("Page.close").catch(() => {});
      await browserCall("forgetTab", { tabId: id }).catch(() => {});
      state.closed = true;
      unsubscribe();
      onClose?.();
    },

    async evaluate(fnOrExpression, arg) {
      await ready();
      const expression = typeof fnOrExpression === "function" ? `(${fnOrExpression.toString()})(${arg === undefined ? "" : JSON.stringify(arg)})` : String(fnOrExpression);
      return evaluateValue(expression);
    },
    async waitForLoadState(stateName = "load", options = {}) { await ready(); return waitForLoad(stateName, timeoutOf(options, 30_000)); },
    async waitForURL(matcher, options = {}) {
      await ready();
      let href = "";
      return poll(async () => {
        href = await evaluateValue("location.href", { awaitPromise: false });
        const ok = typeof matcher === "function" ? matcher(href) : isRegExp(matcher) ? new RegExp(matcher.source, matcher.flags).test(href) : href === matcher || href.includes(String(matcher));
        return ok ? href : null;
      }, { timeoutMs: timeoutOf(options, 15_000), intervalMs: 150, what: `The URL did not match ${String(matcher)} (now ${href})` });
    },
    /** Wait until a page function returns a truthy value, and return it. */
    async waitForFunction(fnOrExpression, ...rest) {
      await ready();
      // Playwright's order is (fn, arg, options). A function that takes no argument has no
      // use for one, so its second argument is the options.
      const takesArg = rest.length > 1 || (typeof fnOrExpression === "function" && fnOrExpression.length > 0);
      const [arg, options = {}] = takesArg ? rest : [undefined, rest[0]];
      const expression = typeof fnOrExpression === "function" ? `(${fnOrExpression.toString()})(${arg === undefined ? "" : JSON.stringify(arg)})` : String(fnOrExpression);
      const value = await poll(() => evaluateValue(expression), { timeoutMs: timeoutOf(options, 15_000), intervalMs: options.intervalMs, what: "The page function did not return a truthy value" });
      acted();
      return value;
    },
    /** Wait until the page's visible text contains a text (or stops containing it, with gone: true). */
    async waitForText(text, options = {}) {
      await ready();
      const args = matcherArgs(text, false);
      const gone = Boolean(options.gone);
      const value = await poll(async () => {
        const expression = `(${scripts.FIND_IN_TEXT}).apply(null, ${JSON.stringify(args)})`;
        let hit = await evaluateValue(expression, { awaitPromise: false });
        for (const sessionId of hit === null ? [...state.sessions.values()].map(entry => entry.sessionId) : []) hit ??= await evaluateIn(sessionId, expression).catch(() => null);
        return gone ? hit === null : hit;
      }, { timeoutMs: timeoutOf(options, 15_000), intervalMs: options.intervalMs, what: `The text ${showMatcher(text)} did not ${gone ? "go away" : "appear"}` });
      acted();
      return value;
    },
    /** Wait until the page has made no request for idleMs (data requests of the main frame; streams and long polls do not count). */
    async waitForNetworkIdle(options = {}) {
      await ready();
      const idleMs = options.idleMs ?? 500;
      await poll(() => {
        const quietFor = Date.now() - Math.max(state.lastNetworkAt, state.lastActionAt);
        return !networkBusy({ maxAgeMs: 10_000 }) && quietFor >= idleMs;
      }, { timeoutMs: timeoutOf(options, 15_000), intervalMs: 50, what: "The page did not stop making requests" });
      acted();
    },
    consoleLogs({ clear = false, level } = {}) {
      const logs = state.logs.filter(entry => !level || entry.level === level);
      if (clear) state.logs.length = 0;
      return logs;
    },
    /** Decide the next alert/confirm/prompt in this page (dialogs are dismissed by default). */
    async handleNextDialog({ accept = true, promptText } = {}) {
      await ready();
      await evaluateValue(`(window.__claudeCuaDialogs?.next.push(${JSON.stringify({ accept: Boolean(accept), promptText })}), true)`, { awaitPromise: false });
    },
    async dialogs() {
      await ready();
      return evaluateValue("(window.__claudeCuaDialogs?.log ?? []).slice()", { awaitPromise: false });
    },
    async acceptDialog(promptText) {
      if (!state.dialog) throw new Error("No JavaScript dialog is open");
      await cdp("Page.handleJavaScriptDialog", { accept: true, ...(promptText !== undefined ? { promptText: String(promptText) } : {}) });
      state.dialog = null;
      acted();
    },
    async dismissDialog() {
      if (!state.dialog) throw new Error("No JavaScript dialog is open");
      await cdp("Page.handleJavaScriptDialog", { accept: false });
      state.dialog = null;
      acted();
    },
    async markDeliverable() { await browserCall("keepTab", { tabId: id, status: "deliverable" }); },
    async markHandoff() { await browserCall("keepTab", { tabId: id, status: "handoff" }); },
    async unmark() { await browserCall("keepTab", { tabId: id, status: null }); },
    /**
     * Wait for a download that an action starts, until the file is complete.
     * tab.waitForDownload(() => tab.click(5)) → { downloadId, path }; path is null when the download failed.
     */
    async waitForDownload(action, options) {
      if (typeof action !== "function") [action, options] = [undefined, action];
      const timeoutMs = timeoutOf(options, 30_000);
      const started = browserCall("waitForDownload", { tabId: id, timeoutMs }, timeoutMs + 5_000);
      started.catch(() => {});
      if (action) await action();
      const { downloadId } = await started;
      const { path = null } = await browserCall("downloadPath", { tabId: id, downloadId, timeoutMs }, timeoutMs + 5_000).catch(() => ({}));
      return { downloadId, path };
    },
    /** Wait for a tab that an action opens (a link with a new-tab target, window.open), and bind it. */
    async waitForPopup(action, options) {
      if (typeof action !== "function") [action, options] = [undefined, action];
      if (!openPopup) throw new Error("tab.waitForPopup is not available here; use cua.listTabs() and cua.getTab(id).");
      return openPopup(action, options ?? {});
    },
    /**
     * The page's last requests, oldest first. By default data requests and documents;
     * { type: "all" } or a type name ("script", "image", …) for others.
     */
    requests(options = {}) {
      const types = options.type === undefined ? DATA_REQUESTS : options.type === "all" ? null : new Set([options.type].flat().map(type => String(type).toLowerCase()));
      const matches = requestMatcher(options.url);
      const list = [...state.net.values()].filter(entry => (!types || types.has(entry.type)) && matches(entry.url)
        && (options.failed === undefined || Boolean(entry.failed || entry.status >= 400) === Boolean(options.failed)));
      const shown = list.slice(-(options.limit ?? 30)).map(describeRequest);
      if (options.emit !== false) {
        io.write(shown.length
          ? [`${list.length} request${list.length === 1 ? "" : "s"} in tab ${id}${list.length > shown.length ? ` (last ${shown.length} shown)` : ""}; read one with tab.responseBody(id):`,
            ...shown.map(entry => `${entry.id}  ${entry.method} ${entry.status ?? (entry.failed ? "failed" : "…")} ${entry.type}${entry.ms === undefined ? "" : ` ${entry.ms}ms`}  ${entry.url.length > 200 ? `${entry.url.slice(0, 200)}…` : entry.url}`)].join("\n")
          : `No ${options.type === undefined ? "data " : ""}requests match in tab ${id} (the log starts when the tab is bound and holds the last ${MAX_LOGGED_REQUESTS}).`, "cua.state");
      }
      return shown;
    },
    /** The body of a logged response: parsed when it is JSON, else text. */
    async responseBody(request) {
      await ready();
      const requestId = typeof request === "object" && request !== null ? request.id : request;
      const entry = state.net.get(String(requestId));
      if (!entry) throw new Error(`No logged request ${JSON.stringify(requestId)}. Use an id from tab.requests().`);
      return readBody(entry);
    },
    /**
     * Wait for the next response whose URL matches (a part of the URL, a RegExp, or a
     * function), from now on. Pass the action that causes it, so the wait starts first:
     * tab.waitForResponse("/api/orders", () => tab.click(5)) → { url, status, method, body }.
     */
    async waitForResponse(matcher, action, options) {
      if (typeof action !== "function") [action, options] = [undefined, action];
      await ready();
      const since = Date.now();
      const matches = requestMatcher(matcher);
      if (action) await action();
      const entry = await poll(() => [...state.net.values()].find(candidate => candidate.startedAt >= since - 50 && candidate.endedAt !== undefined && matches(candidate.url)),
        { timeoutMs: timeoutOf(options, 15_000), intervalMs: 50, what: `No response matched ${typeof matcher === "function" ? "the function" : showMatcher(matcher)}` });
      acted();
      return { ...describeRequest(entry), body: options?.body === false || entry.failed ? undefined : await readBody(entry).catch(() => undefined) };
    },
    async cdp(method, params = {}, options = {}) { await ready(); return options.sessionId ? browserCall("executeCdp", { tabId: id, sessionId: options.sessionId, method, commandParams: params }) : cdp(method, params); },

    locator: root.locator,
    getByRole: root.getByRole,
    getByText: root.getByText,
    getByLabel: root.getByLabel,
    getByPlaceholder: root.getByPlaceholder,
    getByTestId: root.getByTestId,
    toString: () => `Tab ${id}`,
    [Symbol.for("nodejs.util.inspect.custom")]: () => `Tab ${id}`,
  };

  function requestMatcher(matcher) {
    if (matcher === undefined || matcher === null) return () => true;
    if (typeof matcher === "function") return url => Boolean(matcher(url));
    if (isRegExp(matcher)) { const regex = new RegExp(matcher.source, matcher.flags.replace(/[gy]/g, "")); return url => regex.test(url); }
    return url => url.includes(String(matcher));
  }

  function describeRequest(entry) {
    return { id: entry.id, method: entry.method, url: entry.url, type: entry.type, status: entry.status, ...(entry.endedAt ? { ms: entry.endedAt - entry.startedAt } : {}), ...(entry.failed ? { failed: true } : {}) };
  }

  async function readBody(entry) {
    let result;
    try {
      result = await cdp("Network.getResponseBody", { requestId: entry.id });
    } catch (error) {
      throw new Error(`The body of ${entry.url.slice(0, 120)} is not available${entry.endedAt ? " any more (Chrome keeps bodies for a short time; the page left, or the response had none)" : " yet (the response is still loading)"}.`);
    }
    const text = result.base64Encoded ? Buffer.from(result.body, "base64").toString("utf8") : result.body;
    if (/json/i.test(entry.mime ?? "")) { try { return JSON.parse(text); } catch { /* not JSON after all */ } }
    return text;
  }

  async function historyStep(delta, options) {
    await ready();
    guardDialog();
    const { currentIndex, entries } = await cdp("Page.getNavigationHistory");
    const entry = entries[currentIndex + delta];
    if (!entry) throw new Error(`No ${delta < 0 ? "previous" : "next"} history entry`);
    state.navigating = true;
    state.busySince = Date.now();
    state.busyWaited = false;
    await cdp("Page.navigateToHistoryEntry", { entryId: entry.id });
    const status = await waitForLoad(options.waitUntil, timeoutOf(options, 30_000));
    acted();
    return { url: entry.url, status };
  }

  return withHints(Object.freeze(tab), "tab", TAB_HINTS, "browser");
}
