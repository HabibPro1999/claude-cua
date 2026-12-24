// Line diff for accessibility trees, to keep repeated observations small.
//
// Correctness rule: lines are compared whole, element index included. If an
// element keeps its text but gets a new index, it shows up as removed + added,
// so a diff never hides an index change. When the diff is not much smaller than
// the tree itself, callers send the full tree instead.

const MAX_DP_CELLS = 4_000_000;

/**
 * @param {string[]} before
 * @param {string[]} after
 * @returns {Array<[" " | "-" | "+", string]> | null} null when the input is too large to diff
 */
export function diffLines(before, after) {
  let start = 0;
  while (start < before.length && start < after.length && before[start] === after[start]) start++;
  let endBefore = before.length;
  let endAfter = after.length;
  while (endBefore > start && endAfter > start && before[endBefore - 1] === after[endAfter - 1]) { endBefore--; endAfter--; }
  const a = before.slice(start, endBefore);
  const b = after.slice(start, endAfter);
  if ((a.length + 1) * (b.length + 1) > MAX_DP_CELLS) return null;

  // LCS table, filled from the end so the walk below goes forward.
  const width = b.length + 1;
  const table = new Uint32Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      table[i * width + j] = a[i] === b[j]
        ? table[(i + 1) * width + j + 1] + 1
        : Math.max(table[(i + 1) * width + j], table[i * width + j + 1]);
    }
  }
  const ops = before.slice(0, start).map(line => [" ", line]);
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) { ops.push([" ", a[i]]); i++; j++; }
    else if (table[(i + 1) * width + j] >= table[i * width + j + 1]) ops.push(["-", a[i++]]);
    else ops.push(["+", b[j++]]);
  }
  while (i < a.length) ops.push(["-", a[i++]]);
  while (j < b.length) ops.push(["+", b[j++]]);
  for (const line of after.slice(endAfter)) ops.push([" ", line]);
  return ops;
}

/**
 * Render a compact diff of two trees, or return null when the full tree is the better answer.
 * @param {string} previous
 * @param {string} next
 * @param {{ context?: number, maxChangeRatio?: number }} [options]
 */
export function renderTreeDiff(previous, next, { context = 1, maxChangeRatio = 0.5 } = {}) {
  if (previous === next) return "(no changes since the last state)";
  const before = previous.split("\n");
  const after = next.split("\n");
  const ops = diffLines(before, after);
  if (!ops) return null;
  const removed = ops.filter(([op]) => op === "-").length;
  const added = ops.filter(([op]) => op === "+").length;
  if (removed + added > Math.max(8, after.length * maxChangeRatio)) return null;

  const show = new Uint8Array(ops.length);
  ops.forEach(([op], index) => {
    if (op === " ") return;
    for (let k = Math.max(0, index - context); k <= Math.min(ops.length - 1, index + context); k++) show[k] = 1;
  });
  const out = [`(changes since the last state: ${removed} removed, ${added} added; unchanged lines omitted, their indices stay valid)`];
  let gap = false;
  ops.forEach(([op, line], index) => {
    if (!show[index]) { gap = true; return; }
    if (gap && out.length > 1) out.push("  …");
    gap = false;
    out.push(`${op} ${line}`);
  });
  const text = out.join("\n");
  return text.length < next.length * 0.8 ? text : null;
}
