// The smallest elements whose text matches.
function (needle, mode, flags) {
  const normalize = s => String(s ?? "").replace(/\s+/g, " ").trim();
  const lowerNeedle = mode === "regex" ? "" : normalize(needle).toLowerCase();
  const regex = mode === "regex" ? new RegExp(needle, flags) : null;
  const matches = s => {
    const t = normalize(s);
    if (regex) return regex.test(t);
    return mode === "exact" ? t === normalize(needle) : t.toLowerCase().includes(lowerNeedle);
  };
  const skip = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "HEAD"]);
  const out = [];
  // Each tree (document, shadow root, frame document) is searched by itself, so the
  // text of a tree decides what can be skipped in it.
  const visit = el => {
    if (skip.has(el.tagName)) return false;
    if (!regex && !(el.textContent ?? "").toLowerCase().includes(lowerNeedle.split(" ")[0] ?? "") && !el.value) return false;
    let childMatched = false;
    for (const child of el.children) if (visit(child)) childMatched = true;
    if (childMatched) return true;
    const own = el.innerText ?? el.textContent;
    const fieldValue = (el.tagName === "INPUT" && (el.type === "button" || el.type === "submit")) ? el.value : "";
    if (matches(own) || (fieldValue && matches(fieldValue))) {
      if (el.checkVisibility?.() !== false) out.push(el);
      return true;
    }
    return false;
  };
  for (const root of rootsOf(this && this.nodeType === 1 ? this : document)) {
    if (root.nodeType === 1) visit(root);
    else if (root.nodeType === 9) { const top = root.body ?? root.documentElement; if (top) visit(top); }
    else for (const child of root.children) visit(child);
  }
  return out;
}
