// Native app backend: a stdio MCP connection to the notarized Open Computer Use
// runtime. It starts on the first app call, so a session that only uses the
// browser never launches it (and never triggers its permission onboarding).
//
// JsonLinePeer is adapted from open-computer-use, MIT License,
// Copyright (c) 2026 Leo. See THIRD_PARTY_NOTICES.md.

import { spawn } from "node:child_process";
import { EventEmitter } from "node:events";
import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";

const MAX_FRAME_BYTES = 32 * 1024 * 1024;
const DEFAULT_TIMEOUT_MS = 30_000;

export class JsonLinePeer extends EventEmitter {
  constructor({ command, args = [], env = process.env }) {
    super();
    this.child = spawn(command, args, { env, stdio: ["pipe", "pipe", "pipe"] });
    this.nextId = 1;
    this.pending = new Map();
    this.buffer = "";
    this.stderr = "";
    this.closed = false;
    this.child.stdout.setEncoding("utf8");
    this.child.stderr.setEncoding("utf8");
    this.child.stdout.on("data", chunk => this.#onData(chunk));
    this.child.stderr.on("data", chunk => { this.stderr = (this.stderr + chunk).slice(-8192); });
    this.child.on("error", error => this.#close(error));
    this.child.on("exit", (code, signal) => this.#close(new Error(`native runtime exited (code=${code ?? "null"}, signal=${signal ?? "null"})${this.stderr ? `: ${this.stderr.trim()}` : ""}`)));
  }

  #onData(chunk) {
    this.buffer += chunk;
    if (Buffer.byteLength(this.buffer, "utf8") > MAX_FRAME_BYTES) return this.#close(new Error("native runtime response exceeded the size limit"));
    for (;;) {
      const newline = this.buffer.indexOf("\n");
      if (newline < 0) break;
      const line = this.buffer.slice(0, newline).trim();
      this.buffer = this.buffer.slice(newline + 1);
      if (!line) continue;
      let message;
      try { message = JSON.parse(line); } catch { continue; }
      if (message.id !== undefined && this.pending.has(String(message.id))) {
        const entry = this.pending.get(String(message.id));
        this.pending.delete(String(message.id));
        clearTimeout(entry.timer);
        if (message.error) entry.reject(new Error(message.error.message ?? JSON.stringify(message.error)));
        else entry.resolve(message.result);
      }
    }
  }

  #close(error) {
    if (this.closed) return;
    this.closed = true;
    for (const entry of this.pending.values()) { clearTimeout(entry.timer); entry.reject(error); }
    this.pending.clear();
    this.emit("close", error);
  }

  request(method, params = {}, timeoutMs = DEFAULT_TIMEOUT_MS) {
    if (this.closed) return Promise.reject(new Error("native runtime is closed"));
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = timeoutMs > 0
        ? setTimeout(() => { this.pending.delete(String(id)); reject(new Error(`native ${method} timed out after ${timeoutMs} ms`)); }, timeoutMs)
        : undefined;
      this.pending.set(String(id), { resolve, reject, timer });
      this.child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
    });
  }

  notify(method, params = {}) {
    if (!this.closed) this.child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", method, params })}\n`);
  }

  async initialize() {
    const result = await this.request("initialize", {
      protocolVersion: "2025-06-18",
      capabilities: {},
      clientInfo: { name: "claude-cua", version: "1" },
    });
    this.notify("notifications/initialized", {});
    return result;
  }

  close() {
    if (this.closed) return;
    this.child.stdin.end();
    const timer = setTimeout(() => this.child.kill("SIGKILL"), 1_000);
    timer.unref();
    this.child.kill("SIGTERM");
  }
}

/** Path of the native runtime that ships inside the open-computer-use npm package. */
export function resolveNativeRuntime() {
  if (process.env.CLAUDE_CUA_NATIVE_COMMAND) return process.env.CLAUDE_CUA_NATIVE_COMMAND;
  const require = createRequire(import.meta.url);
  // The dependency of this package, else a global install next to this Node.js.
  const globalModules = path.join(path.dirname(process.execPath), "..", "lib", "node_modules");
  let manifest;
  try {
    manifest = require.resolve("open-computer-use/package.json");
  } catch {
    try {
      manifest = require.resolve("open-computer-use/package.json", { paths: [globalModules] });
    } catch {
      throw new Error("Open Computer Use runtime is not installed. Run `npm install` in the claude-cua directory.");
    }
  }
  const root = path.dirname(manifest);
  const candidates = process.platform === "darwin"
    ? [path.join(root, "dist/Open Computer Use.app/Contents/MacOS/OpenComputerUse")]
    : process.platform === "win32"
      ? [path.join(root, `dist/windows/${process.arch === "arm64" ? "arm64" : "amd64"}/open-computer-use.exe`)]
      : [path.join(root, `dist/linux/${process.arch === "arm64" ? "arm64" : "amd64"}/open-computer-use`)];
  const found = candidates.find(existsSync);
  if (!found) throw new Error(`Open Computer Use runtime not found (looked in ${candidates.join(", ")}). Reinstall claude-cua.`);
  return found;
}

export class NativeBackend {
  #peer = null;
  #starting = null;

  async #ready() {
    if (this.#peer && !this.#peer.closed) return this.#peer;
    this.#starting ??= (async () => {
      // Actions return a short status instead of a full snapshot; state is read
      // explicitly by getAXState(). The gliding visual cursor costs about 1.6 s per
      // click, so it is off unless CLAUDE_CUA_VISUAL_CURSOR=1.
      const peer = new JsonLinePeer({
        command: resolveNativeRuntime(),
        args: ["mcp"],
        env: {
          ...process.env,
          OPEN_COMPUTER_USE_ACTION_READ_BACK: "0",
          OPEN_COMPUTER_USE_VISUAL_CURSOR: process.env.CLAUDE_CUA_VISUAL_CURSOR === "1" ? "1" : "0",
        },
      });
      await peer.initialize();
      this.#peer = peer;
      return peer;
    })().finally(() => { this.#starting = null; });
    return this.#starting;
  }

  async request(method, params, timeoutMs) {
    const peer = await this.#ready();
    return peer.request(method, params, timeoutMs ?? DEFAULT_TIMEOUT_MS);
  }

  /** Tell the runtime the host turn ended: it restores windows parked on the agent display. */
  turnEnded() {
    this.#peer?.notify("notifications/turn-ended", {});
  }

  close() {
    this.#peer?.close();
  }
}
