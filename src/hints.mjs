// A wrong method name (often a Playwright name) gets an error that names the right
// method, so one wrong guess costs one call. The API reference is printed only once
// per session, and the model can lose it when its context is compacted.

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

/** The candidate closest to `name`: one contains the other, or a few edits apart. */
export function nearest(name, candidates) {
  const wanted = name.toLowerCase();
  let best = null;
  let bestScore = Infinity;
  for (const candidate of candidates) {
    const lower = candidate.toLowerCase();
    const contained = wanted.length >= 3 && (lower.includes(wanted) || wanted.includes(lower));
    const score = contained ? Math.abs(lower.length - wanted.length) / 10 : editDistance(wanted, lower);
    if (score < bestScore && (contained || score <= Math.max(2, Math.floor(wanted.length / 3)))) { best = candidate; bestScore = score; }
  }
  return best;
}

/**
 * @param {object} target
 * @param {string} label  how the object is named in errors: "tab", "app", "cua", "locator"
 * @param {Record<string, string>} [aliases]  wrong name → the expression to use instead
 * @param {string} [topic]  cua.help() topic that documents this object
 */
export function withHints(target, label, aliases = {}, topic) {
  return new Proxy(target, {
    get(object, property, receiver) {
      if (typeof property !== "string" || property in object || PASS.has(property)) return Reflect.get(object, property, receiver);
      const methods = Object.keys(object).filter(key => typeof object[key] === "function");
      const match = Object.hasOwn(aliases, property) ? null : nearest(property, methods);
      const advice = Object.hasOwn(aliases, property) ? `Use ${aliases[property]}.`
        : match ? `Did you mean ${label}.${match}()?`
          : `Methods: ${methods.join(", ")}.`;
      throw new Error(`${label}.${property} does not exist. ${advice} cua.help(${topic ? JSON.stringify(topic) : ""}) prints the API.`);
    },
  });
}
