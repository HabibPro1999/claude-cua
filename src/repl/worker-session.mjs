// Runs the REPL in a worker thread so a CPU-bound loop can be terminated without
// hanging the MCP transport. Backend calls (native apps, browser) are brokered back
// to this parent process, which owns the long-lived connections.
//
// Adapted from open-computer-use (WorkerJavaScriptSession), MIT License,
// Copyright (c) 2026 Leo. See THIRD_PARTY_NOTICES.md.
// Changes: generic multi-backend broker, parent-to-worker event forwarding, and a
// soft stop (timeout or cancel) that keeps the session when the code yields.

import { Worker } from "node:worker_threads";
import { asError } from "./session.mjs";

const DEBUG = Boolean(process.env.CLAUDE_CUA_DEBUG);
// How long a stopped call may take to return before its worker is replaced.
const STOP_GRACE_MS = 2_000;

function debugCall(message, started, error) {
  if (!DEBUG) return;
  const detail = message.method === "executeCdp" ? `${message.params?.method} tab=${message.params?.tabId}` : message.params?.name ?? "";
  process.stderr.write(`[claude-cua] ${message.target}.${message.method} ${detail} ${Date.now() - started} ms${error ? ` ERROR ${asError(error).message}` : ""}\n`);
}

export class WorkerJavaScriptSession {
  /**
   * @param {object} options
   * @param {(target: string, method: string, params: any, timeoutMs?: number) => Promise<any>} options.handleRequest
   * @param {object} [options.workerData]
   */
  constructor({ handleRequest, workerData = {} }) {
    this.handleRequest = handleRequest;
    this.workerData = workerData;
    this.nextId = 1;
    this.pending = new Map();
    this.current = null; // id of the call that is executing
    this.runQueue = Promise.resolve();
    this.#start();
  }

  #start() {
    const worker = new Worker(new URL("../kernel.mjs", import.meta.url), { workerData: this.workerData });
    this.worker = worker;
    worker.on("message", message => void this.#onMessage(worker, message));
    worker.on("error", error => this.#failWorker(worker, error));
    worker.on("exit", code => { if (code !== 0) this.#failWorker(worker, new Error(`JavaScript kernel exited with code ${code}`)); });
  }

  async #onMessage(worker, message) {
    if (message.type === "output") {
      const pending = this.pending.get(message.id);
      if (pending && pending.worker === worker) pending.partial.push(message.item);
      return;
    }
    if (message.type === "result") {
      const pending = this.pending.get(message.id);
      if (!pending || pending.worker !== worker) return;
      this.#forget(message.id, pending);
      pending.resolve(message.result);
      return;
    }
    if (message.type === "rpc") {
      const started = Date.now();
      if (DEBUG) process.stderr.write(`[claude-cua] → ${message.target}.${message.method} ${message.params?.method ?? message.params?.name ?? ""}\n`);
      try {
        const result = await this.handleRequest(message.target, message.method, message.params, message.timeoutMs);
        debugCall(message, started);
        if (this.worker === worker) worker.postMessage({ type: "rpc_response", id: message.id, result });
      } catch (error) {
        debugCall(message, started, error);
        if (this.worker === worker) worker.postMessage({ type: "rpc_response", id: message.id, error: asError(error).message });
      }
    }
  }

  /** Forward a backend event (for example a CDP event) to the running kernel. */
  postEvent(event) {
    this.worker?.postMessage({ type: "event", event });
  }

  #forget(id, pending) {
    this.pending.delete(id);
    clearTimeout(pending.timer);
    clearTimeout(pending.killTimer);
    if (this.current === id) this.current = null;
  }

  #failWorker(worker, error) {
    for (const [id, pending] of this.pending) {
      if (pending.worker !== worker) continue;
      this.#forget(id, pending);
      pending.resolve({ content: [{ type: "text", text: `Error: ${asError(error).message}` }], isError: true });
    }
  }

  // Stop a running call. The kernel fails the call at its next backend call or sleep and
  // keeps the session. Code that never yields (a CPU-bound loop) cannot be stopped from
  // inside, so after a short grace the worker is replaced and the bindings are lost.
  #stop(id, reason) {
    const pending = this.pending.get(id);
    if (!pending || pending.killTimer) return;
    const { worker } = pending;
    worker.postMessage({ type: "abort", id, message: `${reason}. The running code was stopped; bindings are kept.` });
    pending.killTimer = setTimeout(async () => {
      if (this.pending.get(id) !== pending) return;
      this.#forget(id, pending);
      await worker.terminate();
      if (this.worker === worker) this.#start();
      const message = `Error: ${reason}; session reset (bindings are gone, browser tabs stay open: use cua.listTabs() and cua.getTab()).`;
      pending.resolve({ content: [...pending.partial, { type: "text", text: message }], isError: true });
    }, STOP_GRACE_MS);
  }

  /** Stop the call that is executing now (the user interrupted it). */
  cancel() {
    if (this.current !== null) this.#stop(this.current, "js call cancelled");
  }

  async reset() {
    const old = this.worker;
    this.#failWorker(old, new Error("JavaScript session reset"));
    await old.terminate();
    if (this.worker === old) this.#start();
  }

  async close() {
    const old = this.worker;
    this.#failWorker(old, new Error("JavaScript session closed"));
    await old.terminate();
  }

  run(code, timeoutMs, requestMeta = {}) {
    const queued = this.runQueue.then(() => this.#run(code, timeoutMs, requestMeta));
    this.runQueue = queued.catch(() => {});
    return queued;
  }

  #run(code, timeoutMs, requestMeta) {
    const id = this.nextId++;
    return new Promise(resolve => {
      const worker = this.worker;
      const timer = setTimeout(() => this.#stop(id, `js execution timed out after ${timeoutMs} ms`), timeoutMs);
      this.pending.set(id, { resolve, timer, killTimer: null, worker, partial: [] });
      this.current = id;
      worker.postMessage({ type: "exec", id, code, timeoutMs, requestMeta });
    });
  }
}
