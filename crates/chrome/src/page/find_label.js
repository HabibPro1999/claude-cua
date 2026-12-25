// Form controls whose label matches: <label>, aria-label or aria-labelledby.
function (needle, mode, flags) {
  const norm = s => String(s ?? "").replace(/\s+/g, " ").trim();
  const regex = mode === "regex" ? new RegExp(needle, flags) : null;
  const lower = String(needle).toLowerCase();
  const hit = s => regex ? regex.test(norm(s)) : mode === "exact" ? norm(s) === needle : norm(s).toLowerCase().includes(lower);

  const root = this && this.nodeType ? this : document;
  const out = new Set();
  for (const label of deepAll(root, "label")) if (hit(label.innerText ?? label.textContent) && label.control) out.add(label.control);
  for (const el of deepAll(root, "[aria-label]")) if (hit(el.getAttribute("aria-label"))) out.add(el);
  for (const el of deepAll(root, "[aria-labelledby]")) {
    const scope = el.getRootNode();
    const text = el.getAttribute("aria-labelledby").split(/\s+/).map(id => (scope.getElementById?.(id) ?? document.getElementById(id))?.textContent ?? "").join(" ");
    if (hit(text)) out.add(el);
  }
  return [...out];
}
