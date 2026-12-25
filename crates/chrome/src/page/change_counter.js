// Counts the changes of this document. `n`: DOM mutations; a page whose count stands still is
// quiet. `e`: events that change what the accessibility tree says without a mutation, such as
// typing. `id` tells one document from the next. The cursor that the extension draws does not count.
(() => {
  const root = document.documentElement;
  if (!root) return null;
  if (!window.__claudeCuaMutations) {
    const counter = { n: 0, e: 0, id: Math.random().toString(36).slice(2) };
    new MutationObserver(records => {
      const overlay = document.getElementById("open-browser-use-cursor-root");
      for (const record of records) if (!overlay || !overlay.contains(record.target)) counter.n++;
    }).observe(root, { subtree: true, childList: true, attributes: true, characterData: true });
    for (const type of ["input", "change", "focusin", "focusout", "toggle"]) addEventListener(type, () => { counter.e++; }, { capture: true, passive: true });
    Object.defineProperty(window, "__claudeCuaMutations", { value: counter });
  }
  return window.__claudeCuaMutations;
})()
