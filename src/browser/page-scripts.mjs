// Functions that run inside the page through Runtime.callFunctionOn / Runtime.evaluate.
// Each is a self-contained function source; `this` is the target element when bound.

export const SET_VALUE = `function (value) {
  let el = this;
  const editable = node => node && (node.tagName === "INPUT" || node.tagName === "TEXTAREA" || node.tagName === "SELECT" || node.isContentEditable);
  if (!editable(el)) el = el.querySelector?.("input, textarea, select, [contenteditable=''], [contenteditable='true']") ?? el;
  const fire = () => {
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  };
  const tag = el.tagName;
  if (tag === "SELECT") {
    const options = [...el.options];
    const wanted = String(value);
    const option = options.find(o => o.value === wanted) ?? options.find(o => o.text.trim() === wanted)
      ?? options.find(o => o.text.trim().toLowerCase().includes(wanted.toLowerCase()));
    if (!option) throw new Error("No option matches " + JSON.stringify(wanted) + ". Options: " + options.map(o => o.text.trim()).slice(0, 30).join(" | "));
    el.value = option.value;
    fire();
    return option.text.trim();
  }
  if (tag === "INPUT" && (el.type === "checkbox" || el.type === "radio")) {
    const want = /^(true|1|on|yes|checked)$/i.test(String(value));
    if (el.checked !== want) el.click();
    return el.checked;
  }
  if (tag === "INPUT" || tag === "TEXTAREA") {
    el.focus();
    const proto = tag === "INPUT" ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
    Object.getOwnPropertyDescriptor(proto, "value").set.call(el, String(value));
    fire();
    return el.value;
  }
  if (el.isContentEditable) {
    el.focus();
    document.execCommand("selectAll");
    document.execCommand("insertText", false, String(value));
    return el.textContent;
  }
  throw new Error("setValue works on input, textarea, select, and contenteditable elements; this element is <" + tag.toLowerCase() + ">");
}`;

export const SELECT_TEXT = `function (text, prefix, suffix, selectionType) {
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
}`;

// The element that has the focus, through open shadow roots and the frames this page may
// read. When the focus is in a frame of another site, this is the frame's element.
const FOCUSED = `
  const focused = () => {
    let el = document.activeElement;
    for (;;) {
      let inner = el?.shadowRoot?.activeElement ?? null;
      if (!inner && (el?.tagName === "IFRAME" || el?.tagName === "FRAME")) { try { inner = el.contentDocument?.activeElement ?? null; } catch { /* another site */ } }
      if (!inner) return el ?? document.body;
      el = inner;
    }
  };`;

export const FOCUSED_ELEMENT = `(() => { ${FOCUSED} return focused(); })()`;

// Paste into the focused element. "handled": the page took the event; "inserted": the
// browser inserted the content; "ignored": nothing there takes text.
export const PASTE = `function (text, html) {
  ${FOCUSED}
  const target = focused();
  const doc = target.ownerDocument;
  const view = doc.defaultView;
  const data = new view.DataTransfer();
  data.setData("text/plain", text);
  if (html) data.setData("text/html", html);
  const event = new view.ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true, composed: true });
  if (!target.dispatchEvent(event)) return "handled";
  const inserted = html && target.isContentEditable ? doc.execCommand("insertHTML", false, html) : doc.execCommand("insertText", false, text);
  return inserted || text === "" ? "inserted" : "ignored";
}`;

// Non-blocking alert/confirm/prompt. Chrome does not show a dialog for a background tab,
// so a real one would freeze the page until the user opens the tab. Each dialog is logged
// and answered by the next queued decision, or dismissed by default (like Playwright).
//
// The answers are the agent's, so they hold only until `until` (ms since the epoch). The
// tab moves that on while the agent works in the page. After it, and after release(), the
// browser's own dialogs are back: the user must never click Delete in a tab the agent
// used and have a silent "no" for an answer.
export const dialogShim = until => `(() => {
  const known = window.__claudeCuaDialogs;
  if (known) { known.hold(${until}); return; }
  const native = { alert: window.alert, confirm: window.confirm, prompt: window.prompt };
  const state = { log: [], next: [], until: 0 };
  // A frame that this page may read follows the page's own time limit.
  const limit = () => { try { return Math.max(state.until, window.top.__claudeCuaDialogs?.until ?? 0); } catch { return state.until; } };
  const decide = (type, args) => {
    if (Date.now() > limit()) return native[type].apply(window, args);
    const [message, defaultValue] = args;
    const rule = state.next.shift() ?? { accept: false };
    const accept = type === "alert" || Boolean(rule.accept);
    const result = type === "prompt" ? (accept ? String(rule.promptText ?? defaultValue ?? "") : null) : type === "confirm" ? accept : undefined;
    state.log.push({ type, message: String(message ?? ""), accepted: accept, ...(type === "prompt" ? { result } : {}), time: Date.now() });
    if (state.log.length > 50) state.log.shift();
    return result;
  };
  const ours = {
    alert: function alert(...args) { decide("alert", args); },
    confirm: function confirm(...args) { return decide("confirm", args); },
    prompt: function prompt(...args) { return decide("prompt", args); },
  };
  state.hold = time => {
    state.until = time;
    for (const type of Object.keys(ours)) if (window[type] === native[type]) window[type] = ours[type];
  };
  state.release = () => {
    state.until = 0;
    state.log.length = 0;
    state.next.length = 0;
    for (const type of Object.keys(ours)) if (window[type] === ours[type]) window[type] = native[type];
    for (let i = 0; i < window.frames.length; i++) { try { window.frames[i].__claudeCuaDialogs?.release(); } catch { /* another origin: its time limit ends it */ } }
  };
  Object.defineProperty(window, "__claudeCuaDialogs", { value: state });
  state.hold(${until});
})()`;

export const RELEASE_DIALOGS = "window.__claudeCuaDialogs?.release()";

// Change counters of this document. `n` counts DOM mutations: the caller polls it to
// detect a quiet DOM (page timers are throttled in background tabs, so no page timer is
// used). `e` counts events that change what the accessibility tree says without a DOM
// mutation (typing, focus, a popover). `id` tells one document from the next.
// The extension animates its cursor overlay in a visible tab after each click; those
// mutations are not page activity and are not counted.
const CHANGE_COUNTER = `(() => {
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
})()`;

export const MUTATION_COUNT = `(${CHANGE_COUNTER}?.n ?? -1)`;

// A string that is the same only while the document's accessibility tree is the same.
export const CHANGE_STAMP = `(c => c ? c.id + ":" + c.n + ":" + c.e : null)(${CHANGE_COUNTER})`;

// Mouse input as DOM events, for background tabs where CDP mouse events are not
// delivered (a hidden tab renders no frames). this = target element.
export const DOM_POINTER = `function (kind, x, y, button, clickCount, modifiers) {
  const el = this.nodeType === 1 ? this : this.parentElement;
  const code = { left: 0, middle: 1, right: 2 }[button] ?? 0;
  const mask = { left: 1, middle: 4, right: 2 }[button] ?? 1;
  const base = { bubbles: true, cancelable: true, composed: true, view: window, clientX: x, clientY: y, screenX: x, screenY: y,
    altKey: Boolean(modifiers & 1), ctrlKey: Boolean(modifiers & 2), metaKey: Boolean(modifiers & 4), shiftKey: Boolean(modifiers & 8) };
  const pointer = (type, extra = {}) => el.dispatchEvent(new PointerEvent(type, { ...base, pointerId: 1, pointerType: "mouse", isPrimary: true, ...extra }));
  const mouse = (type, extra = {}) => el.dispatchEvent(new MouseEvent(type, { ...base, ...extra }));
  pointer("pointerover"); mouse("mouseover");
  pointer("pointerenter", { bubbles: false }); mouse("mouseenter", { bubbles: false });
  pointer("pointermove"); mouse("mousemove");
  if (kind === "hover") return true;
  for (let i = 1; i <= clickCount; i++) {
    const pointerDown = pointer("pointerdown", { button: code, buttons: mask });
    const mouseDown = pointerDown && mouse("mousedown", { button: code, buttons: mask, detail: i });
    if (mouseDown && i === 1) {
      const focusable = el.closest("input, textarea, select, button, a[href], [tabindex], [contenteditable=''], [contenteditable='true']");
      if (focusable) focusable.focus({ preventScroll: true });
      else if (document.activeElement && document.activeElement !== document.body) document.activeElement.blur();
    }
    pointer("pointerup", { button: code, buttons: 0 });
    mouse("mouseup", { button: code, buttons: 0, detail: i });
    if (code === 0) mouse("click", { button: 0, buttons: 0, detail: i });
    else if (code === 2) mouse("contextmenu", { button: 2, buttons: 0, detail: i });
    else mouse("auxclick", { button: 1, buttons: 0, detail: i });
  }
  if (code === 0 && clickCount >= 2) mouse("dblclick", { button: 0, buttons: 0, detail: 2 });
  return true;
}`;

// Scroll offsets of the element that would scroll at a point (or the page).
export const SCROLL_POSITION = `function (x, y) {
  let el = document.elementFromPoint(x, y);
  const canScroll = node => {
    if (!node || node === document.body || node === document.documentElement) return false;
    const style = getComputedStyle(node);
    return (/(auto|scroll|overlay)/.test(style.overflowY) && node.scrollHeight > node.clientHeight + 1)
      || (/(auto|scroll|overlay)/.test(style.overflowX) && node.scrollWidth > node.clientWidth + 1);
  };
  while (el && !canScroll(el)) el = el.parentElement;
  const target = el ?? document.scrollingElement ?? document.documentElement;
  return [Math.round(target.scrollLeft), Math.round(target.scrollTop), Math.round(scrollX), Math.round(scrollY)].join(",");
}`;

// Scroll as DOM operations for background tabs: a wheel event first (for pages that
// handle it themselves), then scrollBy on the nearest scrollable ancestor.
export const DOM_SCROLL = `function (dx, dy, x, y) {
  let el = this && this.nodeType === 1 ? this : document.elementFromPoint(x, y);
  const canScroll = node => {
    if (!node || node === document.body || node === document.documentElement) return false;
    const style = getComputedStyle(node);
    return (/(auto|scroll|overlay)/.test(style.overflowY) && node.scrollHeight > node.clientHeight + 1)
      || (/(auto|scroll|overlay)/.test(style.overflowX) && node.scrollWidth > node.clientWidth + 1);
  };
  const wheel = new WheelEvent("wheel", { deltaX: dx, deltaY: dy, deltaMode: 0, clientX: x, clientY: y, bubbles: true, cancelable: true, composed: true });
  const notHandled = (el ?? document.documentElement).dispatchEvent(wheel);
  if (!notHandled) return "handled by page";
  while (el && !canScroll(el)) el = el.parentElement;
  const target = el ?? document.scrollingElement ?? document.documentElement;
  const before = [target.scrollLeft, target.scrollTop];
  target.scrollBy({ left: dx, top: dy, behavior: "instant" });
  return [Math.round(target.scrollLeft - before[0]), Math.round(target.scrollTop - before[1])];
}`;

// Every tree a query must look in: the start node, the open shadow roots under it, and
// the documents of the frames under it that this page may read (same origin). Frames of
// another site are separate processes; the tab runs the query there by itself.
const DEEP = `
  const frameDocument = el => { try { return el.contentDocument ?? null; } catch { return null; } };
  const rootsOf = start => {
    const roots = [start];
    for (let i = 0; i < roots.length && roots.length < 300; i++) {
      const root = roots[i];
      const walker = (root.ownerDocument ?? root).createTreeWalker(root, 1);
      for (let el = root.nodeType === 1 ? root : walker.nextNode(); el; el = walker.nextNode()) {
        if (el.shadowRoot) roots.push(el.shadowRoot);
        else if (el.tagName === "IFRAME" || el.tagName === "FRAME") { const doc = frameDocument(el); if (doc) roots.push(doc); }
      }
    }
    return roots;
  };
  const deepAll = (start, selector) => rootsOf(start).flatMap(root => [...root.querySelectorAll(selector)]);`;

// Smallest elements whose text matches. Called with this = scope element or document.
export const FIND_TEXT = `function (needle, mode, flags, includeHidden) {
  ${DEEP}
  const normalize = s => String(s ?? "").replace(/\\s+/g, " ").trim();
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
      if (includeHidden || el.checkVisibility?.() !== false) out.push(el);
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
}`;

export const QUERY_CSS = `function (selector) {
  ${DEEP}
  return deepAll(this && this.nodeType ? this : document, selector);
}`;

export const QUERY_ATTRIBUTE = `function (attribute, needle, mode, flags) {
  ${DEEP}
  const root = this && this.nodeType ? this : document;
  const lower = String(needle).toLowerCase();
  const regex = mode === "regex" ? new RegExp(needle, flags) : null;
  return deepAll(root, "[" + attribute + "]").filter(el => {
    const v = el.getAttribute(attribute) ?? "";
    return regex ? regex.test(v) : mode === "exact" ? v === needle : v.toLowerCase().includes(lower);
  });
}`;

// Form controls whose label matches: <label>, aria-label, aria-labelledby.
export const FIND_LABEL = `function (needle, mode, flags) {
  const norm = s => String(s ?? "").replace(/\\s+/g, " ").trim();
  const regex = mode === "regex" ? new RegExp(needle, flags) : null;
  const lower = String(needle).toLowerCase();
  const hit = s => regex ? regex.test(norm(s)) : mode === "exact" ? norm(s) === needle : norm(s).toLowerCase().includes(lower);
  ${DEEP}
  const root = this && this.nodeType ? this : document;
  const out = new Set();
  for (const label of deepAll(root, "label")) if (hit(label.innerText ?? label.textContent) && label.control) out.add(label.control);
  for (const el of deepAll(root, "[aria-label]")) if (hit(el.getAttribute("aria-label"))) out.add(el);
  for (const el of deepAll(root, "[aria-labelledby]")) {
    const scope = el.getRootNode();
    const text = el.getAttribute("aria-labelledby").split(/\\s+/).map(id => (scope.getElementById?.(id) ?? document.getElementById(id))?.textContent ?? "").join(" ");
    if (hit(text)) out.add(el);
  }
  return [...out];
}`;

// True when the focused element takes several lines (textarea, contenteditable).
export const FOCUS_IS_MULTILINE = `(() => { ${FOCUSED} const el = focused(); return el.tagName === "TEXTAREA" || Boolean(el.isContentEditable); })()`;

// Choose an <option>. Options of a closed select have no box, so they cannot be
// clicked; choosing one is what a click on it means. this = the element.
export const CHOOSE_OPTION = `function () {
  const select = this.tagName === "OPTION" ? this.closest("select") : null;
  if (!select || this.disabled || select.disabled) return false;
  if (select.multiple) this.selected = !this.selected;
  else if (!this.selected) this.selected = true;
  else return true;
  select.dispatchEvent(new Event("input", { bubbles: true }));
  select.dispatchEvent(new Event("change", { bubbles: true }));
  return true;
}`;

export const FILTER_TEXT = `function (needle, mode, flags, keep) {
  const normalize = s => String(s ?? "").replace(/\\s+/g, " ").trim();
  const text = normalize(this.innerText ?? this.textContent);
  const hit = mode === "regex" ? new RegExp(needle, flags).test(text) : text.toLowerCase().includes(normalize(needle).toLowerCase());
  return hit === keep;
}`;

export const DESCRIBE = `function () {
  const el = this.nodeType === 1 ? this : this.parentElement;
  if (!el) return "#text";
  const id = el.id ? "#" + el.id : "";
  const cls = typeof el.className === "string" && el.className.trim() ? "." + el.className.trim().split(/\\s+/).slice(0, 2).join(".") : "";
  const text = String(el.innerText ?? el.textContent ?? "").replace(/\\s+/g, " ").trim().slice(0, 50);
  return "<" + el.tagName.toLowerCase() + id + cls + ">" + (text ? " " + JSON.stringify(text) : "");
}`;

export const ELEMENT_INFO = `function () {
  const el = this.nodeType === 1 ? this : this.parentElement;
  const rect = el.getBoundingClientRect();
  return {
    tag: el.tagName.toLowerCase(),
    visible: el.checkVisibility ? el.checkVisibility() && rect.width > 0 && rect.height > 0 : rect.width > 0 && rect.height > 0,
    enabled: !el.disabled && el.getAttribute("aria-disabled") !== "true",
    checked: el.checked ?? (el.getAttribute("aria-checked") === "true"),
    value: typeof el.value === "string" ? el.value : null,
    text: String(el.innerText ?? el.textContent ?? ""),
    box: { x: rect.x, y: rect.y, width: rect.width, height: rect.height },
    isFileInput: el.tagName === "INPUT" && el.type === "file",
  };
}`;

// The line that stands for a frame of another site in the text of a page. this = the frame element.
export const FRAME_MARK = `function () {
  return "[frame: " + (this.getAttribute("title") || this.getAttribute("name") || this.src || "no name").slice(0, 120) + "]";
}`;

// Rows of a <table> or an ARIA table/grid as text. Shared by READ_TEXT and READ_TABLE.
const TABLE_ROWS = `
  const cellText = el => String(el.innerText ?? el.textContent ?? "").replace(/\\s+/g, " ").trim();
  const tableRows = table => {
    const native = table.tagName === "TABLE";
    const rows = native ? [...table.rows] : [...table.querySelectorAll("[role=row]")];
    return rows.filter(row => row.checkVisibility?.() !== false).map(row => {
      const cells = native ? [...row.cells] : [...row.querySelectorAll("[role=columnheader], [role=rowheader], [role=gridcell], [role=cell]")];
      return { header: cells.length > 0 && cells.every(cell => cell.tagName === "TH" || cell.getAttribute("role") === "columnheader"), cells };
    }).filter(row => row.cells.length);
  };`;

// The visible text of an element or the page, as plain text or Markdown, one slice at
// a time. this = the element, or anything else for the whole page.
export const READ_TEXT = `function (format, offset, maxChars, withLinks) {
  const isFrame = el => el.tagName === "IFRAME" || el.tagName === "FRAME";
  const frameBody = el => { try { return el.contentDocument?.body ?? null; } catch { return null; } };
  // A frame element as the target means its content.
  const start = this && this.nodeType === 1 ? this : document.body ?? document.documentElement;
  const root = isFrame(start) ? frameBody(start) ?? start : start;
  ${TABLE_ROWS}
  const SKIP = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "HEAD", "SVG", "CANVAS", "VIDEO", "AUDIO", "OBJECT", "TEXTAREA"]);
  // A frame of another site cannot be read from here; the tab adds its text.
  const frameMark = el => "\\n\\n" + (${FRAME_MARK}).call(el) + "\\n\\n";
  // Plain text of an element, with the text of the frames in it.
  const plain = el => {
    let text = String(el.innerText ?? el.textContent ?? "");
    for (const frame of el.querySelectorAll("iframe, frame")) {
      if (frame.checkVisibility?.() === false) continue;
      const body = frameBody(frame);
      text += body ? "\\n\\n" + plain(body) : frameMark(frame);
    }
    return text;
  };
  const PARAGRAPH = new Set(["P", "UL", "OL", "DL", "TABLE", "PRE", "BLOCKQUOTE", "FIGURE", "ARTICLE", "SECTION", "DETAILS"]);
  // Spaces that must survive the clean-up at the end (code blocks, list indentation).
  const KEEP = "\\u0001";
  const flat = text => text.replace(/\\s+/g, " ").trim();
  const tidy = text => text.replace(/[ \\t]+\\n/g, "\\n").replace(/\\n[ \\t]+\\n/g, "\\n\\n").replace(/\\n{3,}/g, "\\n\\n").trim();
  const absolute = (href, node) => { try { return new URL(href, node.baseURI).href; } catch { return href; } };
  const childrenOf = el => el.shadowRoot ? el.shadowRoot.childNodes : el.tagName === "SLOT" && el.assignedNodes().length ? el.assignedNodes({ flatten: true }) : el.childNodes;
  const isDataTable = table => !table.querySelector("table") && table.getAttribute("role") !== "presentation" && Boolean(table.querySelector("th") || table.tHead);

  function render(node, pre) {
    if (node.nodeType === 3) return pre ? node.data : node.data.replace(/\\s+/g, " ");
    if (node.nodeType !== 1) return "";
    const tag = node.tagName.toUpperCase();
    if (SKIP.has(tag) || node.getAttribute("aria-hidden") === "true") return "";
    const style = (node.ownerDocument.defaultView ?? window).getComputedStyle(node);
    if (style.display === "none" || style.visibility === "hidden") return "";
    const inner = () => { let out = ""; for (const child of childrenOf(node)) out += render(child, pre); return out; };
    switch (tag) {
      case "IFRAME": case "FRAME": {
        const body = frameBody(node);
        return body ? "\\n\\n" + render(body, false) + "\\n\\n" : frameMark(node);
      }
      case "BR": return "\\n";
      case "HR": return "\\n\\n---\\n\\n";
      case "H1": case "H2": case "H3": case "H4": case "H5": case "H6": {
        const text = flat(inner());
        return text ? "\\n\\n" + "#".repeat(Number(tag[1])) + " " + text + "\\n\\n" : "";
      }
      case "A": {
        const text = flat(inner());
        const href = node.getAttribute("href");
        if (!text) return "";
        return withLinks && href && !/^(javascript:|#)/i.test(href) ? "[" + text + "](" + absolute(href, node) + ")" : text;
      }
      case "IMG": { const alt = flat(node.getAttribute("alt") ?? ""); return alt ? "![" + alt + "]" : ""; }
      case "STRONG": case "B": { const text = inner(); return text.trim() ? "**" + text.trim() + "**" : text; }
      case "EM": case "I": { const text = inner(); return text.trim() ? "*" + text.trim() + "*" : text; }
      case "CODE": { if (pre) return inner(); const text = inner(); return text.trim() ? "\`" + text.trim() + "\`" : text; }
      case "PRE": return "\\n\\n\`\`\`\\n" + String(node.innerText ?? node.textContent).replace(/\\n+$/, "").replace(/ /g, KEEP) + "\\n\`\`\`\\n\\n";
      case "BLOCKQUOTE": return "\\n\\n" + tidy(inner()).split("\\n").map(line => "> " + line).join("\\n") + "\\n\\n";
      case "UL": case "OL": {
        let out = "";
        let number = Number(node.getAttribute("start")) || 1;
        for (const child of childrenOf(node)) {
          if (child.nodeType !== 1 || child.tagName !== "LI") { out += render(child, pre); continue; }
          const lines = tidy(render(child, pre)).split("\\n").filter(Boolean);
          if (!lines.length) continue;
          const marker = tag === "OL" ? number++ + ". " : "- ";
          out += "\\n" + marker + lines.join("\\n" + KEEP.repeat(marker.length));
        }
        return "\\n\\n" + out + "\\n\\n";
      }
      // A checkbox that is styled away (a CSS-only toggle) is not content.
      case "INPUT": return (node.type === "checkbox" || node.type === "radio") && style.opacity !== "0" ? (node.checked ? "[x] " : "[ ] ") : "";
      case "SELECT": return flat(node.selectedOptions?.[0]?.text ?? "");
      case "TABLE": {
        if (!isDataTable(node)) break;
        const rows = tableRows(node).map(row => row.cells.map(cell => flat(render(cell, false)).replace(/\\|/g, "\\\\|")));
        if (!rows.length) return "";
        const width = Math.max(...rows.map(row => row.length));
        const line = row => "| " + Array.from({ length: width }, (_, i) => row[i] ?? "").join(" | ") + " |";
        return "\\n\\n" + [line(rows[0]), line(Array(width).fill("---")), ...rows.slice(1).map(line)].join("\\n") + "\\n\\n";
      }
      default:
    }
    const text = inner();
    if (style.display.startsWith("inline") || style.display === "contents") return text;
    if (style.display === "table-cell") return text + " ";
    return PARAGRAPH.has(tag) ? "\\n\\n" + text + "\\n\\n" : "\\n" + text + "\\n";
  }

  let text;
  if (root.tagName === "INPUT" || root.tagName === "TEXTAREA") text = root.type === "password" ? "" : String(root.value ?? "");
  else if (format === "markdown") text = tidy(render(root, false).replace(/ {2,}/g, " ").replace(/\\n /g, "\\n")).replaceAll(KEEP, " ");
  else text = tidy(isFrame(root) ? frameMark(root) : plain(root));
  return { text: text.slice(offset, offset + maxChars), total: text.length };
}`;

// The largest visible data table in an element or the page (or the element itself, or
// the table it is in). this = the element, or anything else for the whole page.
export const READ_TABLE = `function (maxRows) {
  ${TABLE_ROWS}
  const SELECTOR = "table, [role=table], [role=grid], [role=treegrid]";
  const scope = this && this.nodeType === 1 ? this : null;
  ${DEEP}
  const found = scope ? (scope.closest(SELECTOR) ? [scope.closest(SELECTOR)] : deepAll(scope, SELECTOR)) : deepAll(document, SELECTOR);
  const tables = found.filter(table => table.getAttribute("role") !== "presentation" && !table.querySelector("table") && table.checkVisibility?.() !== false)
    .map(table => ({ table, rows: tableRows(table) })).filter(entry => entry.rows.length);
  if (!tables.length) throw new Error("No table here. Use getText() or getMarkdown() for content that is not a <table> or an ARIA grid.");
  const size = entry => entry.rows.length * Math.max(...entry.rows.map(row => row.cells.length));
  const best = tables.reduce((a, b) => (size(b) > size(a) ? b : a));
  const headerAt = best.rows.findIndex(row => row.header);
  const body = best.rows.filter((row, i) => i !== headerAt);
  return {
    tables: tables.length,
    caption: String(best.table.caption?.innerText ?? best.table.getAttribute("aria-label") ?? "").replace(/\\s+/g, " ").trim(),
    headers: headerAt >= 0 ? best.rows[headerAt].cells.map(cellText) : [],
    rows: body.slice(0, maxRows).map(row => row.cells.map(cellText)),
    totalRows: body.length,
  };
}`;

// Where a text is in the visible text of the page: the matched text for a RegExp, the
// line that contains it for a string, or null.
export const FIND_IN_TEXT = `function (needle, mode, flags) {
  const frameBody = el => { try { return el.contentDocument?.body ?? null; } catch { return null; } };
  const plain = el => {
    let all = String(el?.innerText ?? "");
    for (const frame of el?.querySelectorAll("iframe, frame") ?? []) { const body = frameBody(frame); if (body) all += "\\n" + plain(body); }
    return all;
  };
  const text = plain(document.body ?? document.documentElement);
  if (mode === "regex") return new RegExp(needle, flags).exec(text)?.[0] ?? null;
  const at = text.toLowerCase().indexOf(String(needle).toLowerCase());
  if (at < 0) return null;
  const start = text.lastIndexOf("\\n", at) + 1;
  const end = text.indexOf("\\n", at + needle.length);
  return text.slice(start, end < 0 ? text.length : end).trim().slice(0, 300) || needle;
}`;

// Number of elements a query function finds, without sending them back.
export const countOf = query => `function (...args) { return (${query}).apply(this, args).length; }`;
