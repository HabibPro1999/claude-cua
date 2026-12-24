// Worker entry: owns the REPL and the `cua` API. Every backend call goes to the
// parent process through `bridge.request`, and backend events arrive as messages.

import { parentPort, workerData } from "node:worker_threads";
import { PersistentJavaScriptSession, asError, currentEvaluation } from "./repl/session.mjs";
import { createCua } from "./cua.mjs";

let nextId = 1;
let activeExecId = null;
const pending = new Map();
const listeners = new Set();

const STOPPED = "This js call was stopped (timeout or cancel); its remaining steps did not run.";

const bridge = {
  // Without a timeout, the backend applies its own per-call default.
  request(target, method, params = {}, timeoutMs) {
    // Code of a stopped call can still be running (after an await): it must not act.
    const owner = currentEvaluation();
    if (owner?.aborted) return Promise.reject(new Error(STOPPED));
    const id = nextId++;
    return new Promise((resolve, reject) => {
      pending.set(id, { resolve, reject, owner });
      parentPort.postMessage({ type: "rpc", id, target, method, params, timeoutMs });
    });
  },
  /** A sleep that ends early, with an error, when its js call is stopped. */
  sleep(ms) {
    const owner = currentEvaluation();
    if (owner?.aborted) return Promise.reject(new Error(STOPPED));
    return new Promise((resolve, reject) => {
      const onAbort = () => { clearTimeout(timer); reject(new Error(STOPPED)); };
      const timer = setTimeout(() => { owner?.abortListeners.delete(onAbort); resolve(); }, Number(ms) || 0);
      owner?.abortListeners.add(onAbort);
    });
  },
  onEvent(listener) {
    listeners.add(listener);
    return () => listeners.delete(listener);
  },
};

const session = new PersistentJavaScriptSession({
  createGlobals: io => ({ cua: createCua({ bridge, io, options: workerData }) }),
  // Mirror output to the parent so a timed-out call still returns what it wrote.
  onOutput: item => { if (activeExecId !== null) parentPort.postMessage({ type: "output", id: activeExecId, item }); },
});

parentPort.on("message", async message => {
  if (message.type === "rpc_response") {
    const entry = pending.get(message.id);
    if (!entry) return;
    pending.delete(message.id);
    if (message.error) entry.reject(new Error(message.error));
    else entry.resolve(message.result);
    return;
  }
  if (message.type === "event") {
    for (const listener of listeners) {
      try { listener(message.event); } catch { /* a listener bug must not break event delivery */ }
    }
    return;
  }
  if (message.type === "abort") {
    if (message.id !== activeExecId) return;
    const stopped = session.abort(message.message);
    if (!stopped) return;
    for (const [id, entry] of pending) {
      if (entry.owner !== stopped) continue;
      pending.delete(id);
      entry.reject(new Error(STOPPED));
    }
    return;
  }
  if (message.type === "exec") {
    let result;
    try {
      activeExecId = message.id;
      result = await session.run(message.code, 0, message.requestMeta);
    } catch (error) {
      result = { content: [{ type: "text", text: `Error: ${asError(error).message}` }], isError: true };
    }
    activeExecId = null;
    parentPort.postMessage({ type: "result", id: message.id, result });
  }
});
