// Persistent REPL session that runs model-written JavaScript with top-level await.
//
// Adapted from open-computer-use (scripts/node-repl/open-computer-use-repl.mjs),
// MIT License, Copyright (c) 2026 Leo. See THIRD_PARTY_NOTICES.md.
// Changes: globals are injected through `createGlobals`, the value of the last
// expression is shown when a call writes nothing else, output is size-capped,
// top-level declarations can be repeated, and a running call can be stopped
// without losing the session.

import { AsyncLocalStorage } from "node:async_hooks";
import { createRequire } from "node:module";
import { PassThrough } from "node:stream";
import util from "node:util";
import { redeclarable } from "./rewrite.mjs";

const require = createRequire(import.meta.url);
const repl = require("node:repl");

// The js call whose code is running. Timers and promises carry it, so a callback
// scheduled by a finished call still names that call, not the one running now.
const evaluationOwner = new AsyncLocalStorage();

/** The js call that the current code belongs to (also in its timers and awaits), or undefined. */
export function currentEvaluation() {
  return evaluationOwner.getStore();
}

// Claude Code cuts MCP results above ~25k tokens. A dense accessibility tree is about
// three characters per token, so stay well under that: we truncate, not the host.
const MAX_TEXT_CHARS = 60_000;
// Text this long that an observation already printed is not printed a second time.
const REPEAT_MIN_CHARS = 200;

export function asError(error) {
  if (error instanceof Error) return error;
  // Errors thrown inside the REPL context come from another realm and fail instanceof.
  return new Error(typeof error?.message === "string" ? error.message : String(error));
}

function isPlainObject(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export function formatValue(value) {
  if (typeof value === "string") return value;
  return util.inspect(value, { depth: 6, colors: false, breakLength: 100, maxArrayLength: 200, maxStringLength: 20_000 });
}

function sniffMimeType(bytes) {
  if (bytes.length >= 8 && bytes.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]))) return "image/png";
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) return "image/jpeg";
  if (bytes.length >= 12 && bytes.toString("ascii", 0, 4) === "RIFF" && bytes.toString("ascii", 8, 12) === "WEBP") return "image/webp";
  throw new Error("nodeRepl.emitImage could not infer PNG, JPEG, or WebP MIME type");
}

export function normalizeImage(value) {
  if (typeof value === "string") {
    if (!value.startsWith("data:image/")) throw new Error("nodeRepl.emitImage accepts image data URLs or bytes");
    const match = /^data:([^;,]+);base64,(.*)$/s.exec(value);
    if (!match) throw new Error("nodeRepl.emitImage expected a base64 image data URL");
    return { mimeType: match[1], data: match[2] };
  }
  if (Buffer.isBuffer(value) || value instanceof Uint8Array || value instanceof ArrayBuffer) {
    const bytes = Buffer.from(value instanceof ArrayBuffer ? new Uint8Array(value) : value);
    return { mimeType: sniffMimeType(bytes), data: bytes.toString("base64") };
  }
  if (isPlainObject(value) && value.bytes !== undefined) {
    const bytes = Buffer.from(value.bytes instanceof ArrayBuffer ? new Uint8Array(value.bytes) : value.bytes);
    const mimeType = typeof value.mimeType === "string" ? value.mimeType : sniffMimeType(bytes);
    if (!mimeType.startsWith("image/")) throw new Error("nodeRepl.emitImage expected an image MIME type");
    return { mimeType, data: bytes.toString("base64") };
  }
  throw new Error("nodeRepl.emitImage received an unsupported value");
}

function capText(content) {
  let total = 0;
  for (const item of content) {
    if (item.type !== "text") continue;
    if (total + item.text.length > MAX_TEXT_CHARS) {
      const keep = Math.max(0, MAX_TEXT_CHARS - total);
      item.text = `${item.text.slice(0, keep)}\n… output truncated (${item.text.length - keep} more characters). Write less per call: read one part (a locator, { viewport: true }, tab.find(text), { offset }), or slice the value yourself.`;
    }
    total += item.text.length;
  }
  return content;
}

export class PersistentJavaScriptSession {
  /**
   * @param {object} options
   * @param {(io: object) => Record<string, unknown>} options.createGlobals
   * @param {(item: object) => void} [options.onOutput]  sees each output item as it is written
   */
  constructor({ createGlobals, onOutput }) {
    this.createGlobals = createGlobals;
    this.onOutput = onOutput;
    this.active = null;
    this.reset();
  }

  #currentOutput() {
    const owner = evaluationOwner.getStore();
    if (!owner || owner !== this.active) throw new Error("nodeRepl output is only available while js is executing");
    return owner;
  }

  #settleOwner(owner, error) {
    if (owner && owner === this.active) owner.reject(error);
  }

  #ownedAsyncCallback(callback) {
    if (typeof callback !== "function") return callback;
    const owner = evaluationOwner.getStore();
    const session = this;
    return function (...args) {
      try {
        const value = evaluationOwner.run(owner, () => Reflect.apply(callback, this, args));
        if (value && typeof value.then === "function") {
          void value.catch(error => session.#settleOwner(owner, error));
        }
        return value;
      } catch (error) {
        session.#settleOwner(owner, error);
        return undefined;
      }
    };
  }

  /**
   * Stop the running call: it returns `message` as its error now, and its code fails
   * at the next abortable step (a backend call or cua.sleep). Bindings stay.
   * @returns {object | null} the stopped call, or null when nothing was running
   */
  abort(message) {
    const active = this.active;
    if (!active || active.aborted) return null;
    active.aborted = true;
    const error = new Error(message);
    active.reject(error);
    for (const listener of active.abortListeners) {
      try { listener(error); } catch { /* one listener must not block the others */ }
    }
    active.abortListeners.clear();
    return active;
  }

  reset() {
    this.repl?.close();
    const input = new PassThrough();
    const output = new PassThrough();
    output.resume();
    // A throw inside evaluated code (sync, or after an await) never reaches the eval
    // callback: the REPL prints it and moves on. Settle the evaluation from the REPL's
    // error path instead (`handleError` on newer Node, a domain on older Node), but only
    // the call that threw: a late throw from a finished call is dropped.
    const settle = error => {
      this.#settleOwner(evaluationOwner.getStore(), error);
      return "ignore";
    };
    this.repl = repl.start({ prompt: "", input, output, terminal: false, useGlobal: false, ignoreUndefined: true, breakEvalOnSigint: true, handleError: settle });
    this.repl.on("error", () => {});
    this.repl._domain?.on("error", settle);
    // Wrap timer callbacks so their errors settle only their own still-active evaluation.
    const context = this.repl.context;
    context.setTimeout = (callback, delay, ...args) => setTimeout(this.#ownedAsyncCallback(callback), delay, ...args);
    context.setInterval = (callback, delay, ...args) => setInterval(this.#ownedAsyncCallback(callback), delay, ...args);
    context.setImmediate = (callback, ...args) => setImmediate(this.#ownedAsyncCallback(callback), ...args);
    context.queueMicrotask = callback => queueMicrotask(this.#ownedAsyncCallback(callback));
    const io = {
      write: (value, itemId) => this.#currentOutput().write(value, itemId),
      emitImage: async value => this.#currentOutput().emitImage(value),
    };
    const nodeRepl = Object.freeze({
      cwd: process.cwd(),
      homeDir: process.env.HOME ?? "",
      tmpDir: process.env.TMPDIR ?? "/tmp",
      write: io.write,
      emitImage: io.emitImage,
    });
    Object.defineProperty(context, "nodeRepl", { value: nodeRepl, configurable: false, writable: false });
    for (const [name, value] of Object.entries(this.createGlobals(io))) {
      Object.defineProperty(context, name, { value, configurable: false, writable: false });
    }
  }

  async run(code, timeoutMs = 0, requestMeta = {}) {
    if (typeof code !== "string" || !code.trim()) throw new Error("js expects non-empty JavaScript source");
    const content = [];
    const push = item => { content.push(item); this.onOutput?.(item); };
    const active = {
      aborted: false,
      abortListeners: new Set(),
      write(value, itemId) {
        const text = formatValue(value);
        // nodeRepl.write(await tab.getText()) would show the text twice: the method printed it already.
        if (!itemId && text.length >= REPEAT_MIN_CHARS && content.some(item => item.type === "text" && item._meta?.id && item.text.includes(text))) return;
        push({ type: "text", text, ...(itemId ? { _meta: { id: itemId } } : {}) });
      },
      async emitImage(value) { const image = normalizeImage(await value); push({ type: "image", mimeType: image.mimeType, data: image.data }); },
    };
    this.active = active;
    this.requestMeta = requestMeta;
    let timer;
    let timedOut = false;
    const enforceTimeout = Number.isFinite(timeoutMs) && timeoutMs > 0;
    try {
      const evaluation = new Promise((resolve, reject) => {
        active.reject = reject;
        evaluationOwner.run(active, () => this.repl.eval(redeclarable(code), this.repl.context, "cua", (error, result) => error ? reject(error) : resolve(result)));
      });
      const value = enforceTimeout
        ? await Promise.race([evaluation, new Promise((_, reject) => { timer = setTimeout(() => { timedOut = true; reject(new Error(`js execution timed out after ${timeoutMs} ms; session reset`)); }, timeoutMs); })])
        : await evaluation;
      if (content.length === 0) content.push({ type: "text", text: value === undefined ? "(no output)" : formatValue(value) });
      return { content: capText(content), isError: false };
    } catch (error) {
      const message = asError(error).message;
      // Only this session's own timeout resets it; a backend timeout must not drop bindings.
      if (timedOut) this.reset();
      content.push({ type: "text", text: `Error: ${message}` });
      return { content: capText(content), isError: true };
    } finally {
      clearTimeout(timer);
      this.active = null;
    }
  }
}
