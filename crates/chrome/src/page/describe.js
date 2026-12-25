// The element in a few words, for messages.
function () {
  const el = this.nodeType === 1 ? this : this.parentElement;
  if (!el) return "#text";
  const id = el.id ? "#" + el.id : "";
  const cls = typeof el.className === "string" && el.className.trim() ? "." + el.className.trim().split(/\s+/).slice(0, 2).join(".") : "";
  const text = String(el.innerText ?? el.textContent ?? "").replace(/\s+/g, " ").trim().slice(0, 50);
  return "<" + el.tagName.toLowerCase() + id + cls + ">" + (text ? " " + JSON.stringify(text) : "");
}
