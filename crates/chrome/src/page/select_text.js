// Select a text in a field or an element, or put the cursor before or after it.
function (text, prefix, suffix, selectionType) {
  const el = this;
  const needle = prefix + text + suffix;
  const place = (start, end) => selectionType === "cursor_before" ? [start, start] : selectionType === "cursor_after" ? [end, end] : [start, end];
  if (typeof el.setSelectionRange === "function" && typeof el.value === "string") {
    const at = el.value.indexOf(needle);
    if (at < 0) throw new Error("Text not found in the field: " + JSON.stringify(needle));
    const start = at + prefix.length;
    const [a, b] = place(start, start + text.length);
    el.focus();
    el.setSelectionRange(a, b);
    return el.value.slice(a, b);
  }
  const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
  const nodes = [];
  let full = "";
  while (walker.nextNode()) { nodes.push([walker.currentNode, full.length]); full += walker.currentNode.data; }
  const at = full.indexOf(needle);
  if (at < 0) throw new Error("Text not found in the element: " + JSON.stringify(needle));
  const start = at + prefix.length;
  const [a, b] = place(start, start + text.length);
  const locate = offset => {
    for (let i = nodes.length - 1; i >= 0; i--) if (nodes[i][1] <= offset) return [nodes[i][0], offset - nodes[i][1]];
    return [nodes[0][0], 0];
  };
  const range = document.createRange();
  range.setStart(...locate(a));
  range.setEnd(...locate(b));
  el.focus?.();
  const selection = getSelection();
  selection.removeAllRanges();
  selection.addRange(range);
  return selection.toString();
}
