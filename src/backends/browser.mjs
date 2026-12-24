// Browser backend: talks to the Open Browser Use native hosts, which relay to the
// Chrome extension that controls the user's real Chrome profiles.
//
// Each Chrome profile with the extension turned on starts its own native host, and
// each host listens on its own socket in the socket directory. This backend keeps one
// connection per host and routes every tab call to the profile that owns the tab.
//
// Wire format (same as the open-browser-use SDK): each frame is a 4-byte length in
// host byte order followed by a UTF-8 JSON-RPC message. Every request carries the
// session id, which is how the extension groups and cleans up this session's tabs.

import { mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { endianness, homedir } from "node:os";
import path from "node:path";
import { RELEASE_DIALOGS } from "../browser/page-scripts.mjs";
import { installedProfiles, matchProfiles, profileLabel, resolveProfile, DISABLE_EXTERNAL_EXTENSION } from "./profiles.mjs";

const HEADER_BYTES = 4;
const DEFAULT_TIMEOUT_MS = 30_000;
const PROBE_TIMEOUT_MS = 2_000;
const LITTLE_ENDIAN = endianness() === "LE";
const NOT_CONNECTED = "Chrome is not connected: no Open Browser Use host is running. Open Chrome with the Open Browser Use extension turned on (run `claude-cua doctor`).";

export function socketDir() {
  return process.env.CLAUDE_CUA_OBU_SOCKET_DIR ?? "/tmp/open-browser-use";
}

export function socketRegistryPath(dir = socketDir()) {
  return path.join(dir, "active.json");
}

/** Socket of the newest host, or null. A host removes the record when it exits, even if older hosts still run. */
export function activeSocket(dir = socketDir()) {
  if (process.env.CLAUDE_CUA_OBU_SOCKET) return process.env.CLAUDE_CUA_OBU_SOCKET;
  try {
    const registry = JSON.parse(readFileSync(socketRegistryPath(dir), "utf8"));
    return typeof registry.socketPath === "string" ? registry.socketPath : null;
  } catch {
    return null;
  }
}

/** Host sockets in the socket directory, newest first. Some can be stale (host gone). */
export function listSockets(dir = socketDir()) {
  if (process.env.CLAUDE_CUA_OBU_SOCKET) return [process.env.CLAUDE_CUA_OBU_SOCKET];
  let names;
  try { names = readdirSync(dir); } catch { return []; }
  const sockets = [];
  for (const name of names) {
    if (!name.endsWith(".sock")) continue;
    const file = path.join(dir, name);
    try { sockets.push({ file, mtime: statSync(file).mtimeMs }); } catch { /* removed meanwhile */ }
  }
  return sockets.sort((a, b) => b.mtime - a.mtime || (a.file < b.file ? 1 : -1)).map(entry => entry.file);
}

function encodeFrame(message) {
  const payload = Buffer.from(JSON.stringify(message), "utf8");
  const frame = Buffer.alloc(HEADER_BYTES + payload.length);
  if (LITTLE_ENDIAN) frame.writeUInt32LE(payload.length, 0);
  else frame.writeUInt32BE(payload.length, 0);
  payload.copy(frame, HEADER_BYTES);
  return frame;
}

// The Network domain is on for every bound tab (the tab waits for requests to finish).
// Only the start and end of a request are needed; the rest is high-volume noise.
const NETWORK_EVENTS = new Set(["Network.requestWillBeSent", "Network.responseReceived", "Network.loadingFinished", "Network.loadingFailed"]);
function dropsEvent(method) {
  return typeof method === "string" && method.startsWith("Network.") && !NETWORK_EVENTS.has(method);
}

// Network events carry headers, timing and post data; the tab needs a few fields.
export function slimEvent(notification) {
  const { method, params } = notification?.params ?? {};
  if (method === "Network.requestWillBeSent") {
    return { ...notification, params: { ...notification.params, params: { requestId: params.requestId, type: params.type, frameId: params.frameId, request: { url: params.request?.url, method: params.request?.method } } } };
  }
  if (method === "Network.responseReceived") {
    return { ...notification, params: { ...notification.params, params: { requestId: params.requestId, type: params.type, response: { url: params.response?.url, status: params.response?.status, mimeType: params.response?.mimeType } } } };
  }
  return notification;
}

const field = entry => (entry?.value === undefined ? undefined : { value: entry.value });

/**
 * An accessibility tree with only what the tab renders and queries: no inline text
 * boxes (a third of all nodes) and no name sources. A large page shrinks about tenfold,
 * which matters because the tree is copied to the worker thread.
 */
export function compactAXNodes(nodes, prefix = "") {
  // A frame of another site has node ids of its own process; the prefix keeps them apart.
  const id = value => (prefix ? `${prefix}${value}` : value);
  const dropped = new Set();
  for (const node of nodes) if (node.role?.value === "InlineTextBox") dropped.add(node.nodeId);
  const out = [];
  for (const node of nodes) {
    if (dropped.has(node.nodeId)) continue;
    const compact = { nodeId: id(node.nodeId), role: { value: node.role?.value } };
    if (node.parentId !== undefined) compact.parentId = id(node.parentId);
    if (node.backendDOMNodeId !== undefined) compact.backendDOMNodeId = id(node.backendDOMNodeId);
    if (node.ignored) compact.ignored = true;
    const childIds = (node.childIds ?? []).filter(childId => !dropped.has(childId)).map(id);
    if (childIds.length) compact.childIds = childIds;
    for (const key of ["name", "value", "description"]) {
      const value = field(node[key]);
      if (value && value.value !== "") compact[key] = value;
    }
    if (node.properties?.length) compact.properties = node.properties.filter(property => property.value?.value !== undefined).map(property => ({ name: property.name, value: { value: property.value.value } }));
    out.push(compact);
  }
  return out;
}

/**
 * Layout of the main document from DOMSnapshot.captureSnapshot({ computedStyles: ["cursor"] }):
 * one box per laid-out node, in CSS pixels of the document, and the elements where a
 * pointer cursor starts (a clickable element that may have no role).
 * @returns {{ backendIds: number[], boxes: number[], pointers: number[] }}  boxes holds x, y, width, height per id
 */
export function compactSnapshot(snapshot, cssContentWidth) {
  const document = snapshot?.documents?.[0];
  if (!document) return { backendIds: [], boxes: [], pointers: [] };
  const { nodes, layout } = document;
  const scale = cssContentWidth > 0 && document.contentWidth > 0 ? document.contentWidth / cssContentWidth : 1;
  const pointer = snapshot.strings.indexOf("pointer");
  const hasPointer = new Uint8Array(nodes.backendNodeId.length);
  const backendIds = [];
  const boxes = [];
  layout.nodeIndex.forEach((nodeIndex, i) => {
    const [x, y, width, height] = layout.bounds[i];
    backendIds.push(nodes.backendNodeId[nodeIndex]);
    boxes.push(x / scale, y / scale, width / scale, height / scale);
    if (pointer >= 0 && layout.styles[i]?.[0] === pointer) hasPointer[nodeIndex] = 1;
  });
  // The cursor is inherited: report an element only when its parent has another cursor.
  const pointers = [];
  hasPointer.forEach((flag, nodeIndex) => {
    if (flag && nodes.nodeType[nodeIndex] === 1 && !hasPointer[nodes.parentIndex[nodeIndex]]) pointers.push(nodes.backendNodeId[nodeIndex]);
  });
  // Same-process frames are further documents. Their boxes are relative to the frame, so
  // only their pointer cursors are used; a frame's elements take the position of its element.
  for (const frame of snapshot.documents.slice(1)) {
    const flags = new Uint8Array(frame.nodes.backendNodeId.length);
    frame.layout.nodeIndex.forEach((nodeIndex, i) => { if (pointer >= 0 && frame.layout.styles[i]?.[0] === pointer) flags[nodeIndex] = 1; });
    flags.forEach((flag, nodeIndex) => {
      if (flag && frame.nodes.nodeType[nodeIndex] === 1 && !flags[frame.nodes.parentIndex[nodeIndex]]) pointers.push(frame.nodes.backendNodeId[nodeIndex]);
    });
  }
  return { backendIds, boxes, pointers };
}

class ObuConnection {
  constructor({ socketPath, sessionId, turnId, onNotification, onClose }) {
    this.socketPath = socketPath;
    this.sessionId = sessionId;
    this.turnId = turnId;
    this.onNotification = onNotification;
    this.onClose = onClose;
    this.pending = new Map();
    this.nextId = 1;
    this.chunks = [];
    this.buffered = 0;
    this.closed = false;
  }

  connect() {
    return new Promise((resolve, reject) => {
      const socket = createConnection(this.socketPath);
      this.socket = socket;
      socket.once("connect", () => resolve(this));
      socket.once("error", error => reject(new Error(`Chrome is not connected (${error.code ?? error.message}). Open Chrome with the Open Browser Use extension enabled.`)));
      socket.on("data", chunk => this.#onData(chunk));
      socket.on("close", () => this.#close(new Error("Chrome connection closed")));
      socket.on("error", error => this.#close(error));
    });
  }

  // Chunks are kept as a list and joined once per frame: joining on every chunk copies a
  // large reply (an accessibility tree can be 20 MB) hundreds of times.
  #onData(chunk) {
    this.chunks.push(chunk);
    this.buffered += chunk.length;
    while (this.buffered >= HEADER_BYTES) {
      if (this.chunks[0].length < HEADER_BYTES) this.chunks = [Buffer.concat(this.chunks)];
      const length = LITTLE_ENDIAN ? this.chunks[0].readUInt32LE(0) : this.chunks[0].readUInt32BE(0);
      if (this.buffered < HEADER_BYTES + length) return;
      const data = this.chunks.length === 1 ? this.chunks[0] : Buffer.concat(this.chunks);
      const payload = data.subarray(HEADER_BYTES, HEADER_BYTES + length);
      const rest = data.subarray(HEADER_BYTES + length);
      this.chunks = rest.length ? [rest] : [];
      this.buffered = rest.length;
      let message;
      try { message = JSON.parse(payload.toString("utf8")); } catch { continue; }
      this.#onMessage(message);
    }
  }

  #onMessage(message) {
    const hasId = typeof message.id === "string" || typeof message.id === "number";
    if (!hasId && typeof message.method === "string") {
      if (!(message.method === "onCDPEvent" && dropsEvent(message.params?.method))) this.onNotification(slimEvent({ method: message.method, params: message.params }));
      return;
    }
    const entry = hasId ? this.pending.get(String(message.id)) : undefined;
    if (!entry) return;
    this.pending.delete(String(message.id));
    clearTimeout(entry.timer);
    if (message.error) entry.reject(new Error(cleanError(message.error)));
    else entry.resolve(message.result ?? null);
  }

  #close(error) {
    if (this.closed) return;
    this.closed = true;
    for (const entry of this.pending.values()) { clearTimeout(entry.timer); entry.reject(error); }
    this.pending.clear();
    this.onClose(error);
  }

  request(method, params = {}, timeoutMs = DEFAULT_TIMEOUT_MS) {
    if (this.closed) return Promise.reject(new Error("Chrome connection closed"));
    const id = String(this.nextId++);
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`Chrome request ${method} timed out after ${timeoutMs} ms`));
      }, timeoutMs);
      this.pending.set(id, { resolve, reject, timer });
      this.socket.write(encodeFrame({ jsonrpc: "2.0", id, method, params: { session_id: this.sessionId, turn_id: this.turnId, ...params } }));
    });
  }

  close() {
    this.closed = true;
    this.socket?.end();
  }
}

// Errors from executeCdp arrive as a JSON string inside the message; unwrap them.
function cleanError(error) {
  let message = String(error?.message ?? "Chrome request failed");
  try {
    const inner = JSON.parse(message);
    if (inner?.message) message = inner.message;
  } catch { /* plain text already */ }
  return message;
}


// Where each session that holds tabs leaves a small file, so that a later session can
// clean up after one whose server was killed before it could close its tabs.
export function defaultStateDir(env = process.env) {
  return env.CLAUDE_CUA_STATE_DIR || path.join(env.XDG_CONFIG_HOME || path.join(homedir(), ".config"), "claude-cua", "sessions");
}
const STALE_FILE_MS = 7 * 86_400_000;

// A claude-cua session id ends with the process id of its MCP server. When that
// process is gone, the session is over and its tabs can be taken.
export function sessionIsOver(sessionId) {
  const pid = /^claude-cua-\d{14}-(\d+)$/.exec(String(sessionId))?.[1];
  if (!pid) return false; // another tool's session: unknown, so treat it as running
  try {
    process.kill(Number(pid), 0);
    return false;
  } catch (error) {
    return error.code === "ESRCH";
  }
}

// Calls that act on one tab; the backend sends them to the profile that owns the tab.
const TAB_METHODS = new Set(["executeCdp", "claimUserTab", "moveMouse", "waitForFileChooser", "waitForDownload", "attach", "detach"]);

export class BrowserBackend {
  #hosts = new Map();       // socket path → { socketPath, connection, info, profile, label, attached, used, namedAs }
  #connecting = new Map();  // socket path → Promise<host | null>
  #discovering = null;
  #tabHost = new Map();     // tab id → socket path
  #ambiguous = new Set();   // tab ids that two browsers both use
  #chooserHost = new Map(); // file chooser id → socket path
  #keep = new Map();
  #recorded = false;
  #swept = false;
  #sessionName = null;

  /**
   * @param {object} options
   * @param {string} options.sessionId
   * @param {(notification: {method: string, params: any}) => void} options.onEvent
   * @param {string} [options.socketDir]  defaults to CLAUDE_CUA_OBU_SOCKET_DIR or /tmp/open-browser-use
   * @param {Array} [options.roots]  Chrome user data directories (tests)
   * @param {string | null} [options.stateDir]  where sessions that hold tabs are recorded; null turns that off
   */
  constructor({ sessionId, onEvent, socketDir: dir, roots, stateDir = defaultStateDir() }) {
    this.stateDir = stateDir;
    this.sessionId = sessionId;
    this.turnId = `turn-${Date.now()}`;
    this.onEvent = onEvent;
    this.socketDir = dir ?? socketDir();
    this.roots = roots;
    this.used = false;
  }

  #connect(socketPath) {
    const open = this.#hosts.get(socketPath);
    if (open && !open.connection.closed) return Promise.resolve(open);
    if (this.#connecting.has(socketPath)) return this.#connecting.get(socketPath);
    const attempt = (async () => {
      const connection = new ObuConnection({
        socketPath,
        sessionId: this.sessionId,
        turnId: this.turnId,
        onNotification: notification => this.onEvent(notification),
        onClose: () => this.#drop(socketPath, connection),
      });
      try {
        await connection.connect();
        const info = await connection.request("getInfo", {}, PROBE_TIMEOUT_MS);
        const profile = resolveProfile(info?.metadata?.extensionInstanceId, { roots: this.roots, ...(info?.metadata?.extensionId ? { extensionId: info.metadata.extensionId } : {}) })
          ?? { displayName: `unknown profile (instance ${String(info?.metadata?.extensionInstanceId ?? "?").slice(0, 8)})` };
        const host = { socketPath, connection, info, profile, label: profileLabel(profile), attached: new Set(), used: false, namedAs: null };
        this.#hosts.set(socketPath, host);
        return host;
      } catch {
        connection.close();
        return null; // stale socket or a host without its extension
      }
    })().finally(() => this.#connecting.delete(socketPath));
    this.#connecting.set(socketPath, attempt);
    return attempt;
  }

  #drop(socketPath, connection) {
    const host = this.#hosts.get(socketPath);
    if (!host || host.connection !== connection) return;
    this.#hosts.delete(socketPath);
    for (const [tabId, owner] of this.#tabHost) if (owner === socketPath) this.#tabHost.delete(tabId);
  }

  /** Connect to every live host (one per profile with the extension turned on), newest first. */
  async #discover() {
    this.#discovering ??= (async () => {
      const paths = listSockets(this.socketDir);
      const hosts = (await Promise.all(paths.map(socketPath => this.#connect(socketPath)))).filter(Boolean);
      if (!hosts.length) throw new Error(NOT_CONNECTED);
      return hosts;
    })().finally(() => { this.#discovering = null; });
    return this.#discovering;
  }

  /** The host for a profile selector; without one, the newest host (the one in active.json). */
  async #hostFor(selector) {
    const hosts = await this.#discover();
    if (selector === undefined || selector === null || selector === "") {
      return hosts.find(host => host.socketPath === activeSocket(this.socketDir)) ?? hosts[0];
    }
    const matches = matchProfiles(selector, hosts.map(host => ({ ...host.profile, host })));
    if (matches.length === 1) return matches[0].host;
    if (matches.length > 1) {
      throw new Error(`${matches.length} connected Chrome profiles match ${JSON.stringify(selector)}; pass the directory instead:\n${matches.map(match => `- ${describeProfile(match)}`).join("\n")}`);
    }
    const installed = matchProfiles(selector, installedProfiles({ roots: this.roots }));
    const connected = `Connected profiles: ${hosts.map(host => host.label).join(", ")}.`;
    if (installed.length === 1 && !installed[0].enabled) {
      throw new Error(`Chrome profile ${profileLabel(installed[0])} has Open Browser Use installed but turned off${installed[0].disableReasons.includes(DISABLE_EXTERNAL_EXTENSION) ? " (Chrome waits for the user to approve it)" : ""}. Ask the user to open chrome://extensions in that profile and turn on Open Browser Use. This is needed once per profile. ${connected}`);
    }
    if (installed.length === 1) {
      throw new Error(`Chrome profile ${profileLabel(installed[0])} has Open Browser Use turned on, but it is not connected. Ask the user to open a window of that profile. ${connected}`);
    }
    throw new Error(`No connected Chrome profile matches ${JSON.stringify(selector)}. ${connected} Install Open Browser Use in other profiles to use them (run \`claude-cua doctor\`).`);
  }

  async #hostForTab(tabId) {
    const id = Number(tabId);
    if (!this.#tabHost.has(id) || !this.#hosts.has(this.#tabHost.get(id))) await this.#collect("getUserTabs");
    if (this.#ambiguous.has(id)) throw new Error(`Tab id ${id} exists in two browsers; claude-cua cannot tell which one you mean.`);
    const host = this.#hosts.get(this.#tabHost.get(id));
    if (!host) throw new Error(`No Chrome tab with id ${id} in any connected profile. Use cua.listTabs() for current ids.`);
    return host;
  }

  #remember(tabs, host) {
    for (const tab of tabs ?? []) {
      if (typeof tab?.id !== "number") continue;
      const owner = this.#tabHost.get(tab.id);
      if (owner && owner !== host.socketPath && this.#hosts.has(owner)) this.#ambiguous.add(tab.id);
      this.#tabHost.set(tab.id, host.socketPath);
    }
  }

  // The extension names this session's tab group per profile, so a profile that joins
  // later gets the name before its first tab.
  async #ensureNamed(host, timeoutMs) {
    if (!this.#sessionName || host.namedAs === this.#sessionName) return;
    await this.#call(host, "nameSession", { name: this.#sessionName }, timeoutMs);
    host.namedAs = this.#sessionName;
  }

  // ---- sessions that ended without closing their tabs ----

  #stateFile(sessionId = this.sessionId) {
    return path.join(this.stateDir, `${sessionId}.json`);
  }

  // Record that this session holds tabs, with the tabs it wants to keep open.
  #record() {
    if (!this.stateDir) return;
    try {
      mkdirSync(this.stateDir, { recursive: true });
      writeFileSync(this.#stateFile(), JSON.stringify({ keep: Object.fromEntries(this.#keep) }));
      this.#recorded = true;
    } catch { /* cleanup after a crash is a help, not a requirement */ }
  }

  /**
   * End the sessions whose server is gone (killed before it could clean up): close the
   * tabs they opened, except the ones they marked to keep, and give back the tabs they
   * took over from the user. Runs once, when this session first takes a tab.
   */
  async sweepEndedSessions() {
    if (!this.stateDir || this.#swept) return [];
    this.#swept = true;
    let files = [];
    try { files = readdirSync(this.stateDir).filter(file => file.endsWith(".json")); } catch { return []; }
    const ended = [];
    for (const file of files) {
      const sessionId = file.slice(0, -5);
      if (sessionId === this.sessionId || !sessionIsOver(sessionId)) continue;
      const full = path.join(this.stateDir, file);
      let keep = {};
      try { keep = JSON.parse(readFileSync(full, "utf8")).keep ?? {}; } catch { /* unreadable: nothing to keep */ }
      let finalized = false;
      for (const host of [...this.#hosts.values()].filter(candidate => !candidate.connection.closed)) {
        const tabs = (await host.connection.request("getTabs", { session_id: sessionId }, 10_000).catch(() => [])) ?? [];
        if (!tabs.length) continue;
        const entries = tabs.filter(tab => keep[tab.id]).map(tab => ({ tabId: tab.id, status: keep[tab.id] }));
        await host.connection.request("finalizeTabs", { session_id: sessionId, keep: entries }, 15_000).then(() => { finalized = true; }, () => {});
      }
      // A session with tabs in a profile that is not connected now is checked again later.
      let old = false;
      try { old = Date.now() - statSync(full).mtimeMs > STALE_FILE_MS; } catch { /* gone */ }
      if (finalized || old) { rmSync(full, { force: true }); if (finalized) ended.push(sessionId); }
    }
    return ended;
  }

  #call(host, method, params = {}, timeoutMs) {
    host.used = true;
    return host.connection.request(method, params, timeoutMs ?? DEFAULT_TIMEOUT_MS);
  }

  // Put a tab into this session's tab group. A tab in the group of another session is
  // taken when that session is over (its server process is gone) or when the caller asks.
  async #claim(host, tabId, { takeover = false } = {}, timeoutMs) {
    await this.#ensureNamed(host, timeoutMs);
    try {
      return await this.#call(host, "claimUserTab", { tabId }, timeoutMs);
    } catch (error) {
      const owner = /already part of browser session (\S+)/.exec(error.message)?.[1];
      if (!owner) throw error;
      if (!takeover && !sessionIsOver(owner)) {
        throw new Error(`Tab ${tabId} is in use by another running session (${owner}). Wait for that session to finish, or take the tab from it with cua.getTab(${tabId}, { takeover: true }).`);
      }
      await this.#release(host, owner);
      return this.#call(host, "claimUserTab", { tabId }, timeoutMs);
    }
  }

  // End another session in this profile without closing anything: every tab of it is
  // kept as a deliverable, which moves the tabs out of that session's group.
  async #release(host, sessionId) {
    const tabs = (await host.connection.request("getTabs", { session_id: sessionId }, 10_000)) ?? [];
    const keep = tabs.filter(tab => typeof tab?.id === "number").map(tab => ({ tabId: tab.id, status: "deliverable" }));
    await host.connection.request("finalizeTabs", { session_id: sessionId, keep }, 15_000);
  }

  /** getUserTabs / getTabs from one profile or all of them; each tab carries its profile label. */
  async #collect(method, selector, timeoutMs) {
    const hosts = selector ? [await this.#hostFor(selector)] : await this.#discover();
    const results = await Promise.all(hosts.map(host => this.#call(host, method, {}, timeoutMs).then(tabs => ({ host, tabs }), error => ({ host, error }))));
    if (results.every(result => result.error)) throw results[0].error;
    const out = [];
    for (const { host, tabs } of results) {
      if (!tabs) continue;
      this.#remember(tabs, host);
      for (const tab of tabs) out.push({ ...tab, profile: host.label });
    }
    return out;
  }

  // `compact` asks for the small form of a large reply (see compactAXNodes, compactSnapshot).
  // sessionId addresses a child target of the tab (a frame of another site) that the
  // tab's debugger session is attached to.
  async #cdp(host, { tabId, sessionId, method, commandParams = {}, compact }, timeoutMs) {
    const execute = async () => {
      const result = await this.#call(host, "executeCdp", { target: sessionId ? { tabId, sessionId } : { tabId }, method, commandParams, ...(timeoutMs ? { timeoutMs } : {}) }, timeoutMs);
      if (!compact) return result;
      if (method === "Accessibility.getFullAXTree") return { nodes: compactAXNodes(result?.nodes ?? [], compact.prefix) };
      if (method === "DOMSnapshot.captureSnapshot") return compactSnapshot(result, compact.cssContentWidth);
      return result;
    };
    const attach = async () => {
      await this.#call(host, "attach", { tabId }, timeoutMs);
      host.attached.add(tabId);
    };
    try {
      if (!host.attached.has(tabId)) await attach();
      return await execute();
    } catch (error) {
      // The debugger can detach (tab crashed, DevTools opened, extension restarted), and a
      // bound tab can leave the session (finalizeTabs, the user moved it out of the group).
      // Claim the tab again when needed, reattach once, and retry.
      const left = /is not part of browser session/i.test(error.message);
      if (!left && !/not attached|detached|unattached|No tab with given id/i.test(error.message)) throw error;
      host.attached.delete(tabId);
      if (left) await this.#claim(host, tabId, {}, timeoutMs);
      await attach();
      // CDP domains (Page, Runtime, DOM) are off on a fresh attach; tell the tab to enable them again.
      this.onEvent({ method: "cua.attached", params: { tabId } });
      return execute();
    }
  }

  /** Connected profiles, plus profiles that have the extension but no connection. */
  async listProfiles() {
    const hosts = await this.#discover().catch(() => []);
    const active = activeSocket(this.socketDir);
    const connected = hosts.map(host => ({
      ...publicProfile(host.profile),
      label: host.label,
      connected: true,
      default: host.socketPath === active || (!hosts.some(entry => entry.socketPath === active) && host === hosts[0]),
      socketPath: host.socketPath,
      version: host.info?.version,
    }));
    const others = installedProfiles({ roots: this.roots })
      .filter(profile => !hosts.some(host => host.profile.directory === profile.directory && host.profile.root === profile.root))
      .map(profile => ({
        ...publicProfile(profile),
        label: profileLabel(profile),
        connected: false,
        enabled: profile.enabled,
        reason: profile.enabled ? "no Chrome window of this profile is open" : "extension turned off in this profile; the user must turn it on in chrome://extensions",
      }));
    return [...connected, ...others];
  }

  /** Entry point for calls brokered from the JavaScript kernel. */
  async request(method, params = {}, timeoutMs) {
    this.used = true;
    const { profile, ...rest } = params ?? {};
    switch (method) {
      case "listProfiles":
        return this.listProfiles();
      case "getInfo": {
        const host = await this.#hostFor(profile);
        return { ...host.info, profile: host.label };
      }
      case "getUserTabs":
      case "getTabs":
        return this.#collect(method, profile, timeoutMs);
      case "createTab": {
        const host = await this.#hostFor(profile);
        await this.#ensureNamed(host, timeoutMs);
        const tab = await this.#call(host, "createTab", rest, timeoutMs);
        this.#remember([tab], host);
        this.#record();
        void this.sweepEndedSessions().catch(() => {});
        return { ...tab, profile: host.label };
      }
      case "nameSession": {
        this.#sessionName = rest.name;
        for (const host of this.#hosts.values()) host.namedAs = null;
        const used = [...this.#hosts.values()].filter(host => host.used);
        await Promise.all(used.map(host => this.#ensureNamed(host, timeoutMs)));
        return {};
      }
      case "executeCdp":
        return this.#cdp(await this.#hostForTab(rest.tabId), rest, timeoutMs);
      case "setFileChooserFiles": {
        const host = this.#hosts.get(this.#chooserHost.get(rest.fileChooserId)) ?? await this.#hostFor();
        this.#chooserHost.delete(rest.fileChooserId);
        return this.#call(host, method, rest, timeoutMs);
      }
      case "keepTab":
        if (rest.status) this.#keep.set(rest.tabId, rest.status);
        else this.#keep.delete(rest.tabId);
        if (this.#recorded) this.#record();
        return { tabId: rest.tabId, status: rest.status ?? null };
      case "forgetTab":
        this.#keep.delete(rest.tabId);
        for (const host of this.#hosts.values()) host.attached.delete(rest.tabId);
        return {};
      case "finalizeTabs":
        return this.finalize(rest.keep);
      case "sessionInfo":
        return { sessionId: this.sessionId, keep: Object.fromEntries(this.#keep) };
      default: {
        if (TAB_METHODS.has(method) || typeof rest.tabId === "number") {
          const host = await this.#hostForTab(rest.tabId);
          if (method === "claimUserTab") {
            const claimed = await this.#claim(host, rest.tabId, { takeover: Boolean(rest.takeover) }, timeoutMs);
            this.#record();
            void this.sweepEndedSessions().catch(() => {});
            return { ...claimed, profile: host.label };
          }
          const result = await this.#call(host, method, rest, timeoutMs);
          if (method === "waitForFileChooser" && result?.fileChooserId) this.#chooserHost.set(result.fileChooserId, host.socketPath);
          return result;
        }
        return this.#call(await this.#hostFor(profile), method, rest, timeoutMs);
      }
    }
  }

  /**
   * Release this session's tabs in every profile it used. The extension closes
   * agent-created tabs that are not kept, and ungroups (never closes) tabs claimed from
   * the user. Tabs marked deliverable or handoff stay open in their groups.
   */
  async finalize(explicitKeep) {
    const used = [...this.#hosts.values()].filter(host => host.used && !host.connection.closed);
    if (!used.length) return { skipped: true };
    const keep = new Map(this.#keep);
    for (const entry of explicitKeep ?? []) keep.set(entry.tabId, entry.status ?? "deliverable");
    const results = await Promise.all(used.map(async host => {
      // The agent's answers to a page's dialogs end with the session (see dialogShim).
      await Promise.all([...host.attached].map(tabId => host.connection.request("executeCdp", { target: { tabId }, method: "Runtime.evaluate", commandParams: { expression: RELEASE_DIALOGS } }, 1_500).catch(() => {})));
      // One unknown tab id fails the whole call, so keep only tabs still in this profile's session.
      const open = new Set(((await host.connection.request("getTabs", {}, 10_000).catch(() => [])) ?? []).map(tab => tab.id));
      const entries = [...keep].filter(([tabId]) => open.has(tabId)).map(([tabId, status]) => ({ tabId, status }));
      return host.connection.request("finalizeTabs", { keep: entries }, 15_000).catch(error => ({ error: error.message }));
    }));
    this.#keep.clear();
    // Nothing is left to clean up after this session.
    if (this.#recorded) { try { rmSync(this.#stateFile(), { force: true }); } catch { /* ignore */ } this.#recorded = false; }
    for (const host of used) host.attached.clear();
    return results.length === 1 ? results[0] : results;
  }

  async turnEnded() {
    await Promise.all([...this.#hosts.values()].filter(host => host.used && !host.connection.closed)
      .map(host => host.connection.request("turnEnded", {}, 5_000).catch(() => {})));
  }

  close() {
    for (const host of this.#hosts.values()) host.connection.close();
    this.#hosts.clear();
  }
}

function publicProfile(profile) {
  return {
    browser: profile.browser,
    directory: profile.directory,
    displayName: profile.displayName,
    ...(profile.account ? { account: profile.account } : {}),
  };
}

function describeProfile(profile) {
  return `${profileLabel(profile)}${profile.account ? ` (${profile.account})` : ""}`;
}
