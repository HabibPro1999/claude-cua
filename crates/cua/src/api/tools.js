// What the objects of the API are made of.
host => {
  const request = (method, fields) => host.request(JSON.stringify({ method, ...fields }));
  const peek = (what, fields) => host.peek(JSON.stringify({ what, ...fields }));
  const show = (text, options) => { if (options?.emit !== false) host.write(text, true); };
  // An answer has a value for the code, and often a text for the conversation.
  const answer = ({ value, print }, options) => { if (print) show(print, options); return value; };

  // A text or a regular expression, for Rust.
  function pattern(value) {
    if (typeof value === "function") throw new Error("Expected a text or a RegExp here, not a function.");
    return value instanceof RegExp ? { regex: value.source, flags: value.flags } : String(value);
  }

  // The time limit of an option object. Playwright's name for it works too.
  function timeout(options) {
    const ms = options?.timeoutMs ?? options?.timeout;
    return ms === undefined ? undefined : Math.max(0, Math.round(ms));
  }

  // Repeat a check until it gives a value. An error of the check counts as "not yet".
  async function poll(check, options, interval, failure) {
    const limit = timeout(options) ?? 15_000;
    const deadline = Date.now() + limit;
    for (;;) {
      let problem = "";
      try {
        const value = await check();
        if (value) return value;
      } catch (error) {
        problem = ` (last error: ${error?.message ?? error})`;
      }
      const left = deadline - Date.now();
      if (left <= 0) throw new Error(`${failure} within ${limit} ms${problem}. Pass a longer { timeoutMs }, with a js timeout_ms above it.`);
      // This fails when the js call is stopped, and ends the wait.
      await host.sleep(Math.min(options?.intervalMs ?? interval, left));
    }
  }

  // A wrong method name (often a Playwright name) gets an error that names the right method,
  // so one wrong guess costs one call. The API reference is printed only once per session,
  // and the model can lose it when its context is compacted.

  // Properties that JavaScript itself reads from any object (await, JSON, inspection).
  const PASS = new Set(["then", "catch", "finally", "toJSON", "constructor", "prototype", "inspect", "nodeType", "length", "name"]);

  function editDistance(a, b) {
    let row = Array.from({ length: b.length + 1 }, (_, j) => j);
    for (let i = 1; i <= a.length; i++) {
      const next = [i];
      for (let j = 1; j <= b.length; j++) next[j] = Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
      row = next;
    }
    return row[b.length];
  }

  // The candidate closest to `name`: one contains the other, or a few edits apart.
  function nearest(name, candidates) {
    const wanted = name.toLowerCase();
    let best = null;
    let bestScore = Infinity;
    for (const candidate of candidates) {
      const lower = candidate.toLowerCase();
      const contained = wanted.length >= 3 && (lower.includes(wanted) || wanted.includes(lower));
      const score = contained ? Math.abs(lower.length - wanted.length) / 10 : editDistance(wanted, lower);
      if (score < bestScore && (contained || score <= Math.max(2, Math.floor(wanted.length / 3)))) [best, bestScore] = [candidate, score];
    }
    return best;
  }

  // `label` names the object in errors, `aliases` maps a wrong name to what to use instead,
  // and `topic` is the part of cua.help() about it.
  const withHints = (target, label, aliases, topic) => new Proxy(Object.freeze(target), {
    get(object, property, receiver) {
      if (typeof property !== "string" || property in object || PASS.has(property)) return Reflect.get(object, property, receiver);
      const methods = Object.keys(object).filter(key => typeof object[key] === "function");
      const alias = Object.hasOwn(aliases, property) ? aliases[property] : null;
      const match = nearest(property, methods);
      const advice = alias ? `Use ${alias}.` : match ? `Did you mean ${label}.${match}()?` : `Methods: ${methods.join(", ")}.`;
      throw new Error(`${label}.${property} does not exist. ${advice} cua.help(${topic ? JSON.stringify(topic) : ""}) prints the API.`);
    },
  });

  return { host, request, peek, show, answer, pattern, timeout, poll, withHints };
}
