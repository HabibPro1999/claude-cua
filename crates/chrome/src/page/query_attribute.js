// Elements whose attribute matches.
function (attribute, needle, mode, flags) {
  const root = this && this.nodeType ? this : document;
  const lower = String(needle).toLowerCase();
  const regex = mode === "regex" ? new RegExp(needle, flags) : null;
  return deepAll(root, "[" + attribute + "]").filter(el => {
    const v = el.getAttribute(attribute) ?? "";
    return regex ? regex.test(v) : mode === "exact" ? v === needle : v.toLowerCase().includes(lower);
  });
}
